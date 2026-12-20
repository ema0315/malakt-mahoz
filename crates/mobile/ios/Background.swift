import BackgroundTasks
import UIKit

@MainActor
enum BackgroundWork {
    static let identifier = "app.malakt.mobile.maintenance"
    private(set) static var registered = false
    private static var active:Task<Void,Never>?
    private static var running:BGTask?

    static func complete(_ task:BGTask,success:Bool) {
        guard running === task else {return}
        running = nil
        task.expirationHandler = nil
        task.setTaskCompleted(success:success)
    }

    static func register() {
        registered = BGTaskScheduler.shared.register(forTaskWithIdentifier:identifier,using:.main) { task in
            Task { @MainActor in
                schedule()
                guard active == nil else { task.setTaskCompleted(success:false); return }
                running = task
                let work = Task { @MainActor in
                    let success = await perform()
                    active = nil
                    complete(task,success:success && !Task.isCancelled)
                }
                active = work
                task.expirationHandler = {
                    work.cancel()
                    Task { @MainActor in complete(task,success:false) }
                }
            }
        }
    }

    static func allowed(_ target:String) -> Bool {
        let prefs = UserDefaults.standard
        return !Task.isCancelled && (prefs.string(forKey:"current") ?? "data") == target
            && prefs.bool(forKey:"background."+target) && !prefs.bool(forKey:"lock."+target)
            && UIApplication.shared.isProtectedDataAvailable
    }

    @discardableResult static func schedule() -> String {
        let prefs = UserDefaults.standard
        let target = prefs.string(forKey:"current") ?? "data"
        guard registered else { return "バックグラウンド処理を登録できませんでした" }
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier:identifier)
        guard prefs.bool(forKey:"background."+target) else { return "" }
        guard !prefs.bool(forKey:"lock."+target) else { return "画面ロック設定中は休止します" }
        let request = BGProcessingTaskRequest(identifier:identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow:900)
        request.requiresExternalPower = false
        request.requiresNetworkConnectivity = false
        do {
            try BGTaskScheduler.shared.submit(request)
            return "次回の処理を予約しました"
        } catch { return "予約できません。端末のバックグラウンド更新設定を確認してください。" }
    }

    static func perform() async -> Bool {
        let target = UserDefaults.standard.string(forKey:"current") ?? "data"
        guard allowed(target) else { return false }
        let model = Mobile(worker:true)
        do {
            let jobs = try await model.send("native",["action":"job","command":"settings"],target:target)
            guard allowed(target) else { return false }
            model.home = ["jobs":jobs]
            let success = await model.pulse(scheduled:true)
            guard allowed(target) else { return false }
            if model.prefs.bool(forKey:"alerts."+target) { _ = try await model.rescheduleAlerts(target) }
            guard allowed(target) else { return false }
            model.prefs.set(Date(),forKey:"backgroundDate."+target)
            model.prefs.set(success,forKey:"backgroundOK."+target)
            return success
        } catch { return false }
    }

    static func cancel() { active?.cancel() }
}

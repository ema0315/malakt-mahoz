import BackgroundTasks
import UIKit

@MainActor
enum BackgroundWork {
    static let identifier = "app.malakt.mobile.maintenance"
    static let refreshIdentifier = "app.malakt.mobile.refresh"
    private(set) static var registered = false
    private(set) static var refreshRegistered = false
    private static var active:Task<Void,Never>?
    private static var running:BGTask?
    private static var working=false
    private static var processing=Set<String>()
    static let labels = [("tick","定時・繰り返し"),("daily","毎日の声かけ"),("routine","ルーティン"),("watch","GitHub の通知"),("release","更新の確認"),("alerts","期限通知"),("settings","設定の読み込み")]

    static func begin(_ target:String)->Bool { processing.insert(target).inserted }
    static func finish(_ target:String) {processing.remove(target)}
    static func record(_ target:String,_ job:String,_ ok:Bool) {
        let prefs=UserDefaults.standard
        prefs.set(Date(),forKey:"checked."+target+"."+job)
        prefs.set(ok,forKey:"ok."+target+"."+job)
    }

    static func history(_ target:String)->[String] {
        let prefs=UserDefaults.standard
        return labels.compactMap { job,label in
            guard let at=prefs.object(forKey:"checked."+target+"."+job) as? Date else {return nil}
            let result=prefs.bool(forKey:"ok."+target+"."+job) ? "確認済み" : "失敗"
            return label+"　"+result+"　"+at.formatted(date:.abbreviated,time:.shortened)
        }
    }

    static func complete(_ task:BGTask,success:Bool) {
        guard running === task else {return}
        running = nil
        task.expirationHandler = nil
        task.setTaskCompleted(success:success)
    }

    static func register() {
        registered = registerTask(identifier)
        refreshRegistered = registerTask(refreshIdentifier)
    }

    private static func registerTask(_ id:String) -> Bool {
        BGTaskScheduler.shared.register(forTaskWithIdentifier:id,using:.main) { task in
            Task { @MainActor in
                schedule(only:id)
                guard active == nil else { task.setTaskCompleted(success:false); return }
                running = task
                let work = Task { @MainActor in
                    let success = await perform(localOnly:id==refreshIdentifier)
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

    @discardableResult static func schedule(only:String? = nil) -> String {
        let prefs = UserDefaults.standard
        let target = prefs.string(forKey:"current") ?? "data"
        let ids=[identifier,refreshIdentifier].filter {only == nil || only == $0}
        for id in ids {BGTaskScheduler.shared.cancel(taskRequestWithIdentifier:id)}
        guard prefs.bool(forKey:"background."+target) else { return "" }
        guard !prefs.bool(forKey:"lock."+target) else { return "画面ロック設定中は休止します" }
        var accepted=[String]()
        if registered && ids.contains(identifier) {
            let request = BGProcessingTaskRequest(identifier:identifier)
            request.earliestBeginDate = Date(timeIntervalSinceNow:900)
            request.requiresExternalPower = false
            request.requiresNetworkConnectivity = false
            do {
                try BGTaskScheduler.shared.submit(request)
                accepted.append("通常処理")
            } catch {}
        }
        if refreshRegistered && ids.contains(refreshIdentifier) {
            let request=BGAppRefreshTaskRequest(identifier:refreshIdentifier)
            request.earliestBeginDate = Date(timeIntervalSinceNow:900)
            do {
                try BGTaskScheduler.shared.submit(request)
                accepted.append("短時間の端末内更新")
            } catch {}
        }
        if accepted.isEmpty {return "予約できません。端末のバックグラウンド更新設定を確認してください。"}
        let text=accepted.joined(separator:"・")+"を予約しました"
        return accepted.count==ids.count ? text : text+"。一部の処理は予約できませんでした"
    }

    static func perform(manual:Bool=false,localOnly:Bool=false) async -> Bool {
        let target = UserDefaults.standard.string(forKey:"current") ?? "data"
        guard !working,allowed(target),!processing.contains(target) else { return false }
        working=true
        let prefs=UserDefaults.standard
        var success=false
        defer {
            working=false
            if allowed(target) {
                prefs.set(Date(),forKey:"backgroundDate."+target)
                prefs.set(success,forKey:"backgroundOK."+target)
            }
        }
        let model = Mobile(worker:true)
        var step="settings"
        do {
            let jobs=try await model.send("native",["action":"job","command":"settings"],target:target)
            guard allowed(target) else {return false}
            record(target,step,true)
            model.home=["jobs":jobs]
            let ok=await model.pulse(scheduled:true,manual:manual,localOnly:localOnly)
            guard allowed(target) else {return false}
            if prefs.bool(forKey:"alerts."+target) {
                step="alerts"
                _=try await model.rescheduleAlerts(target)
                record(target,step,true)
            }
            success=ok && allowed(target)
            return success
        } catch {
            if allowed(target) {record(target,step,false)}
            return false
        }
    }

    static func cancel() { active?.cancel() }
}

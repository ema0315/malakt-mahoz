import BackgroundTasks
import UIKit

@MainActor enum BackgroundWork {
    static let identifier = "app.malakt.mobile.maintenance"
    static let refreshIdentifier = "app.malakt.mobile.refresh"
    private(set) static var registered: Set<String> = []
    private static var active: Task<Void, Never>?
    private static var running: BGTask?
    private static var working = false
    private static var processing = Set<String>()
    static let labels: [(String, String)] = [
        ("tick", "定時・繰り返し"), ("daily", "毎日の声かけ"), ("routine", "ルーティン"), ("watch", "GitHub の通知"), ("release", "更新の確認"),
        ("alerts", "期限通知"), ("settings", "設定の読み込み"),
    ]

    static func begin(_ target: String) -> Bool { processing.insert(target).inserted }
    static func finish(_ target: String) { processing.remove(target) }

    static func record(_ target: String, _ job: String, _ ok: Bool, _ why: String = "") {
        let prefs = UserDefaults.standard
        prefs.set(Date(), forKey: "checked.\(target).\(job)")
        prefs.set(ok, forKey: "ok.\(target).\(job)")
        if ok || why.isEmpty { dismiss(target, job) } else { prefs.set(why, forKey: "why.\(target).\(job)") }
    }

    static func fault(_ target: String, _ job: String) -> String { UserDefaults.standard.string(forKey: "why.\(target).\(job)") ?? "" }
    static func dismiss(_ target: String, _ job: String) { UserDefaults.standard.removeObject(forKey: "why.\(target).\(job)") }

    static func history(_ target: String) -> [(name: String, ok: Bool, at: Date)] {
        let prefs = UserDefaults.standard
        return labels.compactMap { job, name in
            guard let at = prefs.object(forKey: "checked.\(target).\(job)") as? Date else { return nil }
            return (name, prefs.bool(forKey: "ok.\(target).\(job)"), at)
        }
    }

    static func complete(_ task: BGTask, success: Bool) {
        guard running === task else { return }
        running = nil
        task.expirationHandler = nil
        task.setTaskCompleted(success: success)
    }

    static func register() {
        for id in [identifier, refreshIdentifier] where register(id) { registered.insert(id) }
    }

    private static func register(_ id: String) -> Bool {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: id, using: .main) { task in
            Task { @MainActor in
                schedule(only: id)
                guard active == nil else {
                    task.setTaskCompleted(success: false)
                    return
                }
                running = task
                let work = Task { @MainActor in
                    let success = await perform(localOnly: id == refreshIdentifier)
                    active = nil
                    complete(task, success: success && !Task.isCancelled)
                }
                active = work
                task.expirationHandler = {
                    work.cancel()
                    Task { @MainActor in complete(task, success: false) }
                }
            }
        }
    }

    static func enabled(_ target: String) -> Bool { UserDefaults.standard.bool(forKey: "background.\(target)") }

    static func allowed(_ target: String) -> Bool {
        let prefs = UserDefaults.standard
        return !Task.isCancelled && (prefs.string(forKey: "current") ?? "data") == target && enabled(target)
            && !prefs.bool(forKey: "lock.\(target)") && UIApplication.shared.isProtectedDataAvailable
    }

    @discardableResult
    static func schedule(only: String? = nil) -> Bool {
        let prefs = UserDefaults.standard
        let target = prefs.string(forKey: "current") ?? "data"
        let ids = only.map { [$0] } ?? [identifier, refreshIdentifier]
        for id in ids { BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: id) }
        guard enabled(target), !prefs.bool(forKey: "lock.\(target)") else { return true }
        var accepted = false
        for id in ids where registered.contains(id) {
            let request: BGTaskRequest
            if id == identifier {
                let long = BGProcessingTaskRequest(identifier: id)
                long.requiresExternalPower = false
                long.requiresNetworkConnectivity = false
                request = long
            } else { request = BGAppRefreshTaskRequest(identifier: id) }
            request.earliestBeginDate = Date(timeIntervalSinceNow: 900)
            if (try? BGTaskScheduler.shared.submit(request)) != nil { accepted = true }
        }
        return accepted
    }

    static func perform(manual: Bool = false, localOnly: Bool = false) async -> Bool {
        let target = UserDefaults.standard.string(forKey: "current") ?? "data"
        guard !working, allowed(target), !processing.contains(target) else { return false }
        working = true
        let prefs = UserDefaults.standard
        var success = false
        defer {
            working = false
            if allowed(target) {
                prefs.set(Date(), forKey: "backgroundDate.\(target)")
                prefs.set(success, forKey: "backgroundOK.\(target)")
            }
        }
        let m = Mobile(worker: true)
        var step = "settings"
        do {
            try await m.loadJobs()
            guard allowed(target) else { return false }
            record(target, step, true)
            let ok = await m.pulse(manual: manual, localOnly: localOnly)
            guard allowed(target) else { return false }
            if m.hasAlerts {
                step = "alerts"
                try await m.updateAlarms(true)
                record(target, step, true)
            }
            success = ok && allowed(target)
            return success
        } catch {
            if allowed(target) { record(target, step, false) }
            return false
        }
    }

    static func cancel() { active?.cancel() }
}

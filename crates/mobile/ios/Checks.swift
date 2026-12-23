import Foundation

@MainActor enum Checks {
    private static var running = Set<String>()

    static func begin(_ target: String) -> Bool { running.insert(target).inserted }
    static func finish(_ target: String) { running.remove(target) }

    static func record(_ target: String, _ job: String, _ ok: Bool, _ why: String = "") {
        if ok || why.isEmpty { dismiss(target, job) } else { UserDefaults.standard.set(why, forKey: "why.\(target).\(job)") }
    }

    static func fault(_ target: String, _ job: String) -> String { UserDefaults.standard.string(forKey: "why.\(target).\(job)") ?? "" }
    static func dismiss(_ target: String, _ job: String) { UserDefaults.standard.removeObject(forKey: "why.\(target).\(job)") }
}

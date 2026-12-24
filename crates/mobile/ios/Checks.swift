import Foundation

@MainActor enum Checks {
    private static var running = Set<String>()

    static func begin(_ target: String) -> Bool { running.insert(target).inserted }
    static func finish(_ target: String) { running.remove(target) }
}

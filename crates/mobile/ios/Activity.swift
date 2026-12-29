import ActivityKit
import Foundation

@available(iOS 17.0, *)
struct BotActivity: ActivityAttributes {
    enum Phase: String, Codable {
        case running, asking, done, failed

        var working: Bool { self == .running || self == .asking }
    }

    struct ContentState: Codable, Hashable {
        var phase: Phase
        var label: String
        var line: String
        var since: Date
        var took: String
    }

    var name: String
    var face: Data
    var stopped: String
    var reopen: String
}

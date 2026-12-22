import SwiftUI

@MainActor final class Drafts: ObservableObject {
    @Published private var kept: [String: String] = [:]
    private var profile = ""
    private var written: [String: String] = [:]

    subscript(_ key: String) -> String {
        get { kept[key] ?? "" }
        set {
            let next = newValue.isEmpty ? nil : newValue
            if kept[key] != next { kept[key] = next }
        }
    }

    static func folder() throws -> URL {
        var folder = Folder.support.appendingPathComponent("Drafts", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var flags = URLResourceValues()
        flags.isExcludedFromBackup = true
        try folder.setResourceValues(flags)
        return folder
    }

    private static func file(_ profile: String) throws -> URL { try folder().appendingPathComponent("texts-\(profile).json") }

    func load(_ profile: String) throws {
        self.profile = ""
        kept = [:]
        written = [:]
        let file = try Drafts.file(profile)
        if FileManager.default.fileExists(atPath: file.path) {
            let saved = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: String] ?? [:]
            kept = saved
            written = saved
        } else {
            kept = try Drafts.earlier(profile)
        }
        self.profile = profile
    }

    private static func earlier(_ profile: String) throws -> [String: String] {
        let file = try folder().appendingPathComponent("\(profile).json")
        guard FileManager.default.fileExists(atPath: file.path) else { return [:] }
        let entries = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [Record] ?? []
        var made: [String: String] = [:]
        for entry in entries.reversed() {
            let source = entry.obj("source")
            let values = entry.map("values")
            switch source.text("kind") {
            case "chat": made[Talk.draftKey(source.text("bot"), source.selfID)] = values["message"]
            case "task" where !source.selfID.isEmpty: made["comment:\(source.selfID)"] = values["comment"]
            default: break
            }
        }
        return made.filter { !$0.value.isEmpty }
    }

    static func restore(_ profile: String, _ key: String, _ text: String) throws {
        let drafts = Drafts()
        try drafts.load(profile)
        guard drafts[key].isEmpty else { return }
        drafts[key] = text
        try drafts.save()
    }

    func save() throws {
        guard !profile.isEmpty, kept != written else { return }
        let next = kept
        let data = try JSONSerialization.data(withJSONObject: next, options: [.sortedKeys])
        try data.write(to: Drafts.file(profile), options: [.atomic, .completeFileProtection])
        written = next
    }
}

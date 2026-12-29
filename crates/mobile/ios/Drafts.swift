import Combine
import SwiftUI

@MainActor final class Drafts: ObservableObject {
    @Published private var kept: [String: String] = [:]
    @Published private(set) var left: [Record] = []
    private var profile = ""
    private var written: [String: String] = [:]

    subscript(_ key: String) -> String {
        get { kept[key] ?? "" }
        set {
            let next = newValue.isEmpty ? nil : newValue
            if kept[key] != next { kept[key] = next }
        }
    }

    func filled(_ key: String) -> AnyPublisher<Bool, Never> {
        $kept.map { !($0[key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || $0["about:" + key] != nil }.eraseToAnyPublisher()
    }

    func about(_ key: String) -> [Record] {
        let kept = self["about:" + key]
        return kept.isEmpty ? [] : (try? parsed(kept))?.rows("about") ?? []
    }

    func hold(_ key: String, _ about: [Record]) { self["about:" + key] = about.isEmpty ? "" : line(["about": about]) }

    func move(_ from: String, _ to: String) {
        let text = self[from]
        let links = about(from)
        guard from != to, !text.isEmpty || !links.isEmpty else { return }
        self[from] = ""
        hold(from, [])
        hold(to, links + about(to).filter { one in !links.contains { $0.text("url") == one.text("url") } })
        self[to] = [text, self[to]].filter { !$0.isEmpty }.joined(separator: "\n")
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
        let old = try Drafts.old(profile)
        left = old.compactMap(Drafts.unfinished)
        let file = try Drafts.file(profile)
        if FileManager.default.fileExists(atPath: file.path) {
            let saved = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: String] ?? [:]
            kept = saved
            written = saved
        } else {
            kept = Drafts.earlier(old)
        }
        self.profile = profile
    }

    private static func oldFile(_ profile: String) throws -> URL { try folder().appendingPathComponent("\(profile).json") }

    private static func old(_ profile: String) throws -> [Record] {
        let file = try oldFile(profile)
        guard FileManager.default.fileExists(atPath: file.path) else { return [] }
        return try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [Record] ?? []
    }

    private static func unfinished(_ entry: Record) -> Record? {
        let source = entry.obj("source")
        let before = source.map("values")
        let values = entry.map("values").filter { source.selfID.isEmpty || $0.key != "comment" }
        if source.text("kind") == "chat" || values.allSatisfy({ before[$0.key] == $0.value }) { return nil }
        return entry.with(["values": values])
    }

    func drop(_ entry: Record) throws {
        try save()
        var next = left
        guard let index = next.firstIndex(where: { line($0) == line(entry) }) else { return }
        next.remove(at: index)
        let data = try JSONSerialization.data(withJSONObject: next, options: [.sortedKeys])
        try data.write(to: Drafts.oldFile(profile), options: [.atomic, .completeFileProtection])
        left = next
    }

    private static func earlier(_ entries: [Record]) -> [String: String] {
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

    static func put(_ profile: String, _ key: String, _ text: String) throws {
        let drafts = Drafts()
        try drafts.load(profile)
        drafts[key] = text
        try drafts.save()
    }

    static func copy(_ from: String, _ to: String) throws {
        for kind in [file, oldFile] {
            let kept = try kind(from)
            guard FileManager.default.fileExists(atPath: kept.path) else { continue }
            try Data(contentsOf: kept).write(to: kind(to), options: [.atomic, .completeFileProtection])
        }
    }

    func save() throws {
        guard !profile.isEmpty, kept != written else { return }
        let next = kept
        let data = try JSONSerialization.data(withJSONObject: next, options: [.sortedKeys])
        try data.write(to: Drafts.file(profile), options: [.atomic, .completeFileProtection])
        written = next
    }
}

extension Mobile {
    func keepDraft(_ target: String, _ key: String, _ text: String) throws {
        if target == profile { drafts[key] = text } else { try Drafts.put(target, key, text) }
    }
}

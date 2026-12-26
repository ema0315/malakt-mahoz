import Foundation

enum Words {
    private static let key = "language"
    private static var english: [String: String] = [:]
    private(set) static var lang = "ja"
    private(set) static var languages: [Record] = []
    static var chosen: String { UserDefaults.standard.string(forKey: key) ?? "" }

    static func load() {
        let current = UserDefaults.standard.string(forKey: "current") ?? "data"
        let profile = Folder.documents.appendingPathComponent("\(current).sqlite3").path
        var asked: Record = ["speak": Locale.preferredLanguages.first ?? "", "profile": profile]
        if !chosen.isEmpty { asked["chosen"] = chosen }
        let said = (try? Rust.call("", asked)) ?? [:]
        english = said.map("words")
        lang = said.text("lang")
        languages = said.rows("languages")
    }

    static func choose(_ code: String) {
        if code.isEmpty { UserDefaults.standard.removeObject(forKey: key) } else { UserDefaults.standard.set(code, forKey: key) }
        load()
    }

    static func told(_ ja: String, _ of: String) -> String {
        if english.isEmpty { return ja }
        return (of.isEmpty ? nil : english["\(ja)@\(of)"]) ?? english[ja] ?? ja
    }

    static func fill(_ template: String, _ values: KeyValuePairs<String, Any>) -> String {
        var made = ""
        var rest = template[...]
        while let open = rest.firstIndex(of: "{"), let close = rest[open...].firstIndex(of: "}") {
            made += rest[..<open]
            let parts = rest[rest.index(after: open)..<close].split(separator: "|", omittingEmptySubsequences: false)
            if let value = values.first(where: { $0.key == parts[0] }).map({ "\($0.value)" }) {
                made += parts.count == 3 ? String(value == "1" ? parts[1] : parts[2]) : value
            } else {
                made += rest[open...close]
            }
            rest = rest[rest.index(after: close)...]
        }
        return made + rest
    }
}

func tr(_ ja: String, of: String = "", _ values: KeyValuePairs<String, Any> = [:]) -> String {
    let told = Words.told(ja, of)
    return values.isEmpty ? told : Words.fill(told, values)
}

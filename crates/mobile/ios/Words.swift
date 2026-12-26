import Foundation

enum Words {
    private static var english: [String: String] = [:]

    static func load() {
        let asked: Record = ["speak": Locale.preferredLanguages.first ?? ""]
        english = (try? Rust.call("", asked))?.map("words") ?? [:]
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

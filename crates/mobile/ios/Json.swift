import Foundation

typealias Record = [String: Any]

struct Failure: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

struct Away: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

func plain(_ value: Any?) -> String {
    guard let value, !(value is NSNull) else { return "" }
    if let text = value as? String { return text }
    guard let number = value as? NSNumber else { return "" }
    if CFGetTypeID(number) == CFBooleanGetTypeID() { return number.boolValue ? "true" : "false" }
    return number.stringValue
}

func settled(_ value: Any) -> Any {
    if let row = value as? Record { return row.mapValues(settled) }
    guard let list = value as? [Any] else { return value }
    let items = list.map(settled)
    if let rows = items as? [Record] { return rows }
    if let words = items as? [String] { return words }
    return items
}

func parsed(_ text: String) throws -> Record {
    guard let row = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? Record else {
        throw Failure(tr("データを読み込めませんでした"))
    }
    return settled(row) as? Record ?? [:]
}

func line(_ value: Any) -> String {
    guard JSONSerialization.isValidJSONObject(value),
          let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return "" }
    return String(decoding: data, as: UTF8.self)
}

func wrap(_ value: Any?) -> Any {
    guard let value else { return NSNull() }
    if let list = value as? [Any?] { return list.map(wrap) }
    return value
}

func json(_ entries: [String: Any?]) -> Record { entries.mapValues(wrap) }

extension Dictionary where Key == String, Value == Any {
    var selfID: String { text("id") }
    func has(_ key: String) -> Bool { self[key] != nil }
    func isNull(_ key: String) -> Bool { self[key] == nil || self[key] is NSNull }
    func text(_ key: String) -> String { plain(self[key]) }
    func maybe(_ key: String) -> Record? { self[key] as? Record }
    func obj(_ key: String) -> Record { self[key] as? Record ?? [:] }
    func rows(_ key: String) -> [Record] { self[key] as? [Record] ?? [] }
    func strings(_ key: String) -> [String] { self[key] as? [String] ?? [] }
    func grid(_ key: String) -> [[Record]] { self[key] as? [[Record]] ?? [] }
    func words(_ key: String) -> [[String]] { self[key] as? [[String]] ?? [] }
    func flag(_ key: String) -> Bool { text(key) == "true" }
    func int(_ key: String, _ fallback: Int = 0) -> Int { (self[key] as? NSNumber)?.intValue ?? Int(text(key)) ?? fallback }
    func num(_ key: String, _ fallback: Double = 0) -> Double { (self[key] as? NSNumber)?.doubleValue ?? Double(text(key)) ?? fallback }
    func map(_ key: String) -> [String: String] { obj(key).mapValues { plain($0) } }
    func with(_ entries: [String: Any?]) -> Record { merged(json(entries)) }
    func merged(_ other: Record) -> Record { merging(other) { _, next in next } }
}

func native(_ action: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["op": "native", "action": action]) }
func screen(_ view: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["op": "screen", "view": view]) }
func edit(_ act: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["op": "act", "act": act]) }
func pair(_ op: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["op": op]) }

func today(_ date: Date = Date()) -> String {
    let parts = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: date)
    return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
}

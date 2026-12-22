import Foundation
import Security

let localAgent = "acp://local/"
let planEndpoint = "https://api.openai.com/v1/responses"

struct Connection: Equatable {
    var endpoint: String
    var model: String
    var token = ""
    var cwd: String? = nil
    var provider: String? = nil
    var nickname: String? = nil

    var plan: Bool { provider == "chatgpt" || (provider == nil && endpoint == planEndpoint && token.isEmpty) }
    var local: Bool { endpoint.hasPrefix(localAgent) }
    var called: String? { nickname?.isEmpty == false ? nickname : nil }

    init(_ endpoint: String, _ model: String, token: String = "", cwd: String? = nil, provider: String? = nil, nickname: String? = nil) {
        self.endpoint = endpoint
        self.model = model
        self.token = token
        self.cwd = cwd
        self.provider = provider
        self.nickname = nickname
    }

    init(_ row: Record) {
        func part(_ key: String) -> String? { row.text(key).isEmpty ? nil : row.text(key) }
        self.init(row.text("endpoint"), row.text("model"), token: row.text("token"), cwd: part("cwd"), provider: part("provider"), nickname: part("nickname"))
        if provider == nil, ["session", "custom"].contains(row.text("service")) { provider = row.text("service") }
    }

    var json: Record {
        var row: Record = ["endpoint": endpoint, "model": model, "token": token]
        if let cwd { row["cwd"] = cwd }
        if let provider = plan ? "chatgpt" : provider { row["provider"] = provider }
        return row
    }

    func selection(_ options: [Record]) -> String {
        if let provider { return provider }
        if plan { return "chatgpt" }
        if cwd != nil { return "wss" }
        if local { return "acp" }
        return options.first { !endpoint.isEmpty && $0.text("url") == endpoint }?.selfID ?? "custom"
    }

    func validate() throws {
        guard !model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw Failure("モデルを選んでください") }
        if plan {
            guard endpoint == planEndpoint, token.isEmpty else { throw Failure("ChatGPT アカウントでサインインしてください") }
            return
        }
        if local {
            let whole = endpoint.range(of: "^acp://local/[a-zA-Z0-9_-]{1,48}/[a-f0-9]{64}$", options: .regularExpression) != nil
            guard whole, token.isEmpty, cwd == nil else { throw Failure("端末内のエージェントを選んでください") }
            return
        }
        let scheme = cwd == nil ? "https" : "wss"
        if let cwd, !cwd.hasPrefix("/") { throw Failure("作業フォルダは / から始めてください") }
        guard let url = URLComponents(string: endpoint), url.scheme == scheme, url.host?.isEmpty == false,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else {
            throw Failure("\(scheme.uppercased()) の URL を入力してください")
        }
    }

    static func make(_ row: Record, remote: Bool = false) -> Connection {
        let wss = row.text("kind") == "wss" || (row.text("kind") == "agent" && remote)
        return Connection(wss ? "wss://" : row.text("url"), row.text("model"), cwd: wss ? "/" : nil, provider: row.selfID)
    }
}

@MainActor final class Connections {
    private var opened: [String: Connection] = [:]
    private var absent = Set<String>()
    var changed: () -> Void = {}

    private func query(_ name: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "app.malakt.mobile.ai", kSecAttrAccount as String: name]
    }

    private func fetch(_ name: String, _ failure: Failure) throws -> String? {
        var request = query(name)
        request[kSecReturnData as String] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = found as? Data else { throw failure }
        return String(decoding: data, as: UTF8.self)
    }

    private func store(_ name: String, _ text: String) throws {
        let values: [String: Any] = [
            kSecValueData as String: Data(text.utf8), kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        var status = SecItemUpdate(query(name) as CFDictionary, values as CFDictionary)
        if status == errSecItemNotFound { status = SecItemAdd(query(name).merging(values) { _, next in next } as CFDictionary, nil) }
        guard status == errSecSuccess else { throw Failure("保存できませんでした") }
    }

    func linkKey() throws -> String { try fetch("link", Failure("保存した PC の鍵を開けません。PC を追加し直してください")) ?? "" }

    func keepLinkKey(_ secret: String) throws { try store("link", secret) }

    func read(_ name: String) throws -> Connection? {
        if let kept = opened[name] { return kept }
        if absent.contains(name) { return nil }
        let failure = Failure("保存した接続を開けません。AI の設定で選び直してください")
        guard let text = try fetch(name, failure) else {
            absent.insert(name)
            return nil
        }
        guard let row = try? parsed(text) else { throw failure }
        let made = Connection(row)
        opened[name] = made
        return made
    }

    func option(_ profile: String, _ id: String, _ options: [Record]) throws -> Connection? {
        if let current = try read(profile), current.selection(options) == id { return current }
        guard let kept = try read("option.\(id).\(profile)"), kept.selection(options) == id else { return nil }
        return kept
    }

    func choose(_ profile: String, _ options: [Record], _ next: Connection?) throws {
        try next?.validate()
        if next?.plan == true, try read("plan.\(profile)") == nil { throw Failure("ChatGPT アカウントでサインインしてください") }
        if let next, let old = try read(profile), old.selection(options) != next.selection(options) {
            try write("option.\(old.selection(options)).\(profile)", old)
        }
        try write(profile, next)
    }

    func write(_ name: String, _ config: Connection?) throws {
        if let config {
            try config.validate()
            var row = config.json.with(["service": config.selection([]), "nickname": config.nickname])
            if config.nickname == nil { row["nickname"] = nil }
            try store(name, line(row))
        } else {
            let status = SecItemDelete(query(name) as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure("保存できませんでした") }
        }
        opened = [:]
        absent = []
        changed()
    }
}

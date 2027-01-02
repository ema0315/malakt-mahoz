import Foundation
import Security

let pcAgent = "acp://pc"
// https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference
let planEndpoint = "https://api.openai.com/v1/responses"

struct Connection: Equatable {
    var endpoint: String
    var model: String
    var token = ""
    var provider: String? = nil
    var nickname: String? = nil

    var plan: Bool { provider == "chatgpt" || (provider == nil && endpoint == planEndpoint && token.isEmpty) }
    var agent: Bool { endpoint == pcAgent }
    var called: String? { nickname?.isEmpty == false ? nickname : nil }

    init(_ endpoint: String, _ model: String, token: String = "", provider: String? = nil, nickname: String? = nil) {
        self.endpoint = endpoint
        self.model = model
        self.token = token
        self.provider = provider
        self.nickname = nickname
    }

    init(_ row: Record) {
        func part(_ key: String) -> String? { row.text(key).isEmpty ? nil : row.text(key) }
        let url = row.text("endpoint")
        if url != pcAgent, url.hasPrefix("acp:") || url.hasPrefix("wss:") { self.init(pcAgent, "default", provider: part("provider")) } else {
            self.init(url, row.text("model"), token: row.text("token"), provider: part("provider"), nickname: part("nickname"))
        }
        if provider == nil, ["session", "custom"].contains(row.text("service")) { provider = row.text("service") }
    }

    var json: Record {
        var row: Record = ["endpoint": endpoint, "model": model, "token": token]
        if let provider = plan ? "chatgpt" : provider { row["provider"] = provider }
        return row
    }

    func selection(_ options: [Record]) -> String {
        if let provider { return provider }
        if plan { return "chatgpt" }
        return options.first { !endpoint.isEmpty && $0.text("url") == endpoint }?.selfID ?? "custom"
    }

    func link(_ kind: String) -> Record {
        var row: Record = ["kind": kind, "endpoint": endpoint, "model": model, "key": !token.isEmpty]
        if let provider { row["provider"] = provider }
        return row
    }

    func validate() throws {
        let fault = try Rust.call("", ["judge": "link", "link": link("")]).text("fault")
        guard fault.isEmpty else { throw Failure(fault) }
    }

    static func make(_ row: Record) -> Connection { Connection(row.text("url"), row.text("model"), provider: row.selfID) }
}

@MainActor final class Connections {
    private var opened: [String: Connection] = [:]
    private var absent = Set<String>()
    private var link: String?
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
        guard status == errSecSuccess else { throw Failure(tr("保存できませんでした")) }
    }

    func linkKey() throws -> String {
        if let link { return link }
        let secret = try fetch("link", Failure(tr("保存した PC の鍵を開けません。PC を追加し直してください"))) ?? ""
        link = secret
        return secret
    }

    func keepLinkKey(_ secret: String) throws {
        try store("link", secret)
        link = secret
    }

    func read(_ name: String) throws -> Connection? {
        if let kept = opened[name] { return kept }
        if absent.contains(name) { return nil }
        let failure = Failure(tr("保存した接続を開けません。AI の設定で選び直してください"))
        guard let text = try fetch(name, failure) else {
            absent.insert(name)
            return nil
        }
        guard let row = try? parsed(text) else { throw failure }
        let made = Connection(row)
        opened[name] = made
        return made
    }

    private func accounts() throws -> [String] {
        let request: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "app.malakt.mobile.ai",
            kSecMatchLimit as String: kSecMatchLimitAll, kSecReturnAttributes as String: true,
        ]
        var found: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &found)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let rows = found as? [[String: Any]] else { throw Failure(tr("保存した接続を開けません。AI の設定で選び直してください")) }
        return rows.compactMap { $0[kSecAttrAccount as String] as? String }
    }

    func handed(_ profile: String, _ options: [Record]) throws -> Record {
        let names = try accounts()
        func under(_ head: String) -> [String] { names.filter { $0.hasPrefix(head) }.map { String($0.dropFirst(head.count)) } }
        let chosen = try read(profile)?.selection(options) ?? ""
        let tail = ".\(profile)"
        let kept = under("option.").filter { $0.hasSuffix(tail) }.map { String($0.dropLast(tail.count)) }
        let logins: [Record] = try Set(kept + [chosen]).filter { !$0.isEmpty }.sorted().compactMap { id in
            guard let one = try option(profile, id, options) else { return nil }
            return ["service": id, "url": one.endpoint, "model": one.model, "name": one.called ?? "", "key": one.token, "chosen": id == chosen]
        }
        var caldav: [String: String] = [:]
        for id in under("caldav.\(profile).") { caldav[id] = try read("caldav.\(profile).\(id)")?.token ?? "" }
        var certs: [String: String] = [:]
        for id in under("cert.\(profile).") { certs[id] = try secret("cert.\(profile).\(id)") ?? "" }
        return ["logins": logins, "plan": try plan(profile)?.token ?? "", "caldav": caldav, "certs": certs]
    }

    func secret(_ name: String) throws -> String? { try fetch(name, Failure(tr("保存したパスワードを開けません。証明書を追加し直してください"))) }

    func keepSecret(_ name: String, _ text: String?) throws {
        if let text { return try store(name, text) }
        let status = SecItemDelete(query(name) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure(tr("保存できませんでした")) }
    }

    func option(_ profile: String, _ id: String, _ options: [Record]) throws -> Connection? {
        if let current = try read(profile), current.selection(options) == id { return current }
        guard let kept = try read("option.\(id).\(profile)"), kept.selection(options) == id else { return nil }
        return kept
    }

    func choose(_ profile: String, _ options: [Record], _ next: Connection?) throws {
        try next?.validate()
        if next?.plan == true, try plan(profile) == nil { throw Failure(tr("ChatGPT アカウントでサインインしてください")) }
        if let next, let old = try read(profile), old.selection(options) != next.selection(options) {
            try write("option.\(old.selection(options)).\(profile)", old)
        }
        try write(profile, next)
    }

    func hold(_ profile: String, _ id: String, _ options: [Record], _ next: Connection) throws {
        let chosen = try read(profile)?.selection(options) == id
        try write(chosen ? profile : "option.\(id).\(profile)", next, unfinished: true)
    }

    func write(_ name: String, _ config: Connection?, unfinished: Bool = false) throws {
        if let config {
            if !unfinished { try config.validate() }
            var row = config.json.with(["service": config.selection([]), "nickname": config.nickname])
            if config.nickname == nil { row["nickname"] = nil }
            try store(name, line(row))
        } else {
            let status = SecItemDelete(query(name) as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure(tr("保存できませんでした")) }
        }
        opened = [:]
        absent = []
        changed()
    }
}

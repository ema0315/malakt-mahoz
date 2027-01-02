import SafariServices
import SwiftUI
import UIKit

@MainActor final class Github: ObservableObject {
    private unowned let m: Mobile
    @Published private(set) var waiting = false
    @Published private(set) var code = ""
    private var page = ""
    private var id = ""
    private var follower: Task<Void, Never>?
    private weak var browser: UIViewController?

    init(_ m: Mobile) { self.m = m }

    var saved: Connection? { (try? m.connections.read("github.\(m.profile)")) ?? nil }

    func values(_ profile: String? = nil) throws -> [String: String] {
        guard let account = try m.connections.read("github.\(profile ?? m.profile)") else { return ["pcSecret": m.pcSecret()] }
        return ["account": account.model, "github": account.token, "pcSecret": m.pcSecret()]
    }

    func keep(_ account: Record, _ profile: String) throws {
        let secret = account.text("secret")
        // https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api
        try m.connections.write("github.\(profile)", secret.isEmpty ? nil : Connection("https://api.github.com", account.text("account"), token: secret))
        objectWillChange.send()
    }

    func forget() throws {
        try m.connections.write("github.\(m.profile)", nil)
        objectWillChange.send()
    }

    func copy() { m.copy(code) }

    func open() {
        guard let url = URL(string: page), url.scheme == "https" else { return }
        copy()
        let shown = SFSafariViewController(url: url)
        browser = shown
        m.present(shown)
    }

    func follow(_ id: String, _ show: @escaping @MainActor (String) -> Void = { _ in }) -> Task<Void, Never> {
        Task {
            do {
                while true {
                    try await Task.sleep(nanoseconds: 500_000_000)
                    let now = try await m.send(native("gh", ["command": "output", "values": ["id": id] as Record]))
                    try Task.checkCancellation()
                    show(now.text("output"))
                    if now.text("code").isEmpty || now.text("code") == code { continue }
                    code = now.text("code")
                    page = now.text("link")
                    open()
                }
            } catch { if !(error is CancellationError) { m.fail(error.localizedDescription) } }
        }
    }

    func signIn() {
        guard !waiting else { return }
        waiting = true
        let target = m.profile
        let own = UUID().uuidString
        id = own
        follower = follow(own)
        Task {
            defer {
                if id == own { end() }
            }
            do {
                let account = try await m.send(native("gh", ["command": "sign_in", "values": ["id": own] as Record]), target)
                if id == own { try keep(account, target) }
            } catch { if id == own, !(error is CancellationError) { m.fail(error.localizedDescription) } }
        }
    }

    func leave() {
        m.dismiss(browser)
        browser = nil
    }

    private func end() {
        follower?.cancel()
        follower = nil
        id = ""
        code = ""
        page = ""
        waiting = false
        leave()
    }

    func cancel() {
        let own = id
        end()
        if !own.isEmpty { stop(own) }
    }

    func stop(_ id: String) {
        m.run { [self] in _ = try await m.send(native("gh", ["command": "stop", "values": ["id": id] as Record])) }
    }
}

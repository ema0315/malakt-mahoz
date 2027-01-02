import SafariServices
import SwiftUI
import UIKit

extension Connections {
    func plan(_ profile: String) throws -> Connection? {
        guard let kept = try read("plan.\(profile)") else { return nil }
        guard let secret = try? parsed(kept.token) else { return kept }
        return secret.text("refresh_token").isEmpty ? nil : kept
    }

    func savePlan(_ profile: String, _ result: Record) throws {
        guard !result.text("secret").isEmpty else { throw Failure(tr("認証情報を取得できません")) }
        try write("plan.\(profile)", Connection(planEndpoint, "ChatGPT", token: result.text("secret"), provider: "session"))
    }
}

@MainActor final class Plan: ObservableObject {
    private unowned let m: Mobile
    @Published private(set) var waiting = false
    private var clock: Task<Void, Never>?
    private weak var browser: UIViewController?

    init(_ m: Mobile) { self.m = m }

    private func saved() -> Connection? { (try? m.connections.read("plan.\(m.profile)")) ?? nil }

    var account: String? {
        guard let plan = (try? m.connections.plan(m.profile)) ?? nil else { return nil }
        let email = (try? parsed(plan.token))?.text("email") ?? ""
        return email.isEmpty ? "ChatGPT" : email
    }

    private func ask(_ command: String) async throws -> Record {
        try await m.send(native("account", ["command": command, "secret": saved()?.token ?? ""]))
    }

    private var row: Record? { m.services().first { $0.text("kind") == "plan" } }

    func signIn() {
        m.run { [self] in
            guard let url = URL(string: try await ask("begin").text("url")), url.scheme == "https", url.host == "auth.openai.com" else {
                throw Failure(tr("サインインのページを開けませんでした"))
            }
            let page = SFSafariViewController(url: url)
            browser = page
            m.present(page)
            wait()
        }
    }

    private func wait() {
        clock?.cancel()
        waiting = true
        let target = m.profile
        clock = Task {
            defer { if !Task.isCancelled { finish() } }
            do {
                while waiting {
                    try await Task.sleep(nanoseconds: 1_000_000_000)
                    if m.locked { continue }
                    let reply = try await ask("poll")
                    try Task.checkCancellation()
                    guard target == m.profile else { return }
                    if !reply.text("secret").isEmpty {
                        if m.mirrored { hand(reply.text("secret")) } else {
                            try m.connections.savePlan(target, reply)
                            if let row { m.keep(row, m.connection(row)) }
                        }
                    }
                    waiting = reply.flag("pending")
                }
            } catch { if !(error is CancellationError) { m.fail(error.localizedDescription) } }
        }
    }

    private func finish() {
        waiting = false
        m.dismiss(browser)
        browser = nil
    }

    func stop() {
        clock?.cancel()
        finish()
    }

    func cancel() {
        m.run { [self] in
            stop()
            _ = try await ask("cancel")
        }
    }

    // https://developers.openai.com/siwc/ui-ux-guidelines
    func usage() { m.browse("https://chatgpt.com/settings/usage") }

    private func hand(_ secret: String) { m.put(["id": "AiChatGpt", "put": ["kind": "settings", "id": ""] as Record], secret) }

    func signOut() {
        if m.mirrored { return hand("") }
        m.run { [self] in
            let done = try await ask("logout")
            try m.connections.write("plan.\(m.profile)", nil)
            if let row {
                let lead = "\(m.profile).\(row.selfID)."
                m.lists = m.lists.filter { !$0.key.hasPrefix(lead) }
            }
            if !done.flag("revoked") { m.fail(tr("端末から削除しました。ChatGPT 側でも接続を解除してください。")) }
        }
    }
}

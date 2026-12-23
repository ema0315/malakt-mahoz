import SwiftUI
import UIKit

struct OnlineSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        if row.text("look") == "github" { GithubSetting(m: m, github: m.github).id(m.profile) } else { WatchSetting(m: m, row: row) }
    }
}

struct AccountSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Txt(row.text("text"), lines: 1).accessibilityIdentifier("github-account")
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "gh から読み直す", tag: "github-read") { m.put(row, "") }
        }
    }
}

private struct GithubSetting: View {
    @ObservedObject var m: Mobile
    @ObservedObject var github: Github
    @State private var token = ""
    @State private var rows: [Record] = []
    @State private var busy = false
    @Environment(\.look) private var look

    private var typed: String { token.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let _ = look
        VStack(alignment: .trailing, spacing: s(2)) {
            if let account = github.saved { joined(account) } else if github.waiting { waiting } else {
                Btn("GitHub で続ける", size: .s, tag: "github-in") { github.signIn() }
                entry
            }
            ForEach(rows, id: \.selfID) { row in
                VStack(alignment: .leading, spacing: 0) {
                    Quiet(row.text("repo"), lines: 1)
                    Txt(row.text("name"))
                }
                .wide()
            }
        }
    }

    private var waiting: some View {
        HStack(spacing: s(1)) {
            if github.code.isEmpty { Btn("サインイン中", size: .s, tag: "github-waiting", busy: true) {} } else {
                Txt(github.code, mono: true, lines: 1).padding(.trailing, s(1)).accessibilityIdentifier("github-code")
                Btn(icon: "copy", fill: .ghost, size: .s, tip: "コードをコピー", tag: "github-copy") { github.copy() }
                Btn(icon: "external-link", fill: .ghost, size: .s, tip: "ページを開く", tag: "github-open") { github.open() }
            }
            Btn(icon: "x", fill: .ghost, size: .s, tip: "キャンセル", tag: "github-cancel") { github.cancel() }
        }
    }

    private var entry: some View {
        HStack(spacing: s(1)) {
            Entry(token, hint: "アクセストークン", tag: "github-token", small: true, secret: true, done: save) { token = $0 }
            Btn(icon: "check", fill: .primary, size: .s, tip: "確認して保存", tag: "github-save", enabled: !typed.isEmpty, busy: busy, run: save)
        }
        .frame(maxWidth: CONTROL)
    }

    private func joined(_ account: Connection) -> some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Limit(max: CONTROL) { Txt("@\(account.model)", lines: 1).accessibilityIdentifier("github-account") }
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "今すぐ確認", tag: "github-check", busy: busy) { m.attempt { check(try github.values(), false) } }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "接続を削除", tag: "github-remove", run: remove)
        }
    }

    private func save() { if !typed.isEmpty { check(["github": typed], true) } }

    private func check(_ given: [String: String], _ fresh: Bool) {
        guard !busy else { return }
        busy = true
        let target = m.profile
        m.run {
            defer { busy = false }
            let done = try await m.send(native("job", ["command": "github", "values": given]), target)
            guard !m.locked, m.profile == target else { return }
            if fresh {
                try github.keep(["account": done.text("account"), "secret": given["github"] ?? ""], target)
                token = ""
                dismissKeyboard()
            }
            rows = done.rows("rows")
            m.say(done.text("message"))
        }
    }

    private func remove() {
        m.layers.confirm("GitHub の接続を削除", "保存したアクセストークンを消します。元に戻せません。", "削除") {
            m.attempt { try github.forget() }
            rows = []
        }
    }
}

private struct WatchSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let on = row.text("value") == "true"
        HStack(spacing: s(1)) {
            if on { Btn(icon: "play", fill: .ghost, size: .s, tip: "今すぐチェック", tag: "watch-now", busy: m.checking) { m.check(loud: true) } }
            OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.put(row, $0) }
        }
    }
}

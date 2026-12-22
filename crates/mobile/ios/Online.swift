import SwiftUI
import UIKit

struct OnlineSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        if row.text("look") == "github" { GithubSetting(m: m).id(m.profile) } else { WatchSetting(m: m, row: row) }
    }
}

private struct GithubSetting: View {
    @ObservedObject var m: Mobile
    @State private var token = ""
    @State private var rows: [Record] = []
    @State private var busy = false
    @Environment(\.look) private var look

    private var key: String { "github.\(m.profile)" }
    private var typed: String { token.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let _ = look
        let account = (try? m.connections.read(key)) ?? nil
        VStack(alignment: .trailing, spacing: s(2)) {
            if let account { joined(account) } else { entry }
            ForEach(rows, id: \.selfID) { row in
                VStack(alignment: .leading, spacing: 0) {
                    Quiet(row.text("repo"), lines: 1)
                    Txt(row.text("name"))
                }
                .wide()
            }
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
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "今すぐ確認", tag: "github-check", busy: busy) { check(account.token, false) }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "接続を削除", tag: "github-remove", run: remove)
        }
    }

    private func save() { if !typed.isEmpty { check(typed, true) } }

    private func check(_ secret: String, _ fresh: Bool) {
        guard !busy else { return }
        busy = true
        let target = m.profile
        m.run {
            defer { busy = false }
            let done = try await m.send(native("job", ["command": "github", "values": ["github": secret] as Record]), target)
            guard !m.locked, m.profile == target else { return }
            if fresh {
                try m.connections.write("github.\(target)", Connection("https://api.github.com", done.text("account"), token: secret))
                token = ""
                dismissKeyboard()
            }
            rows = done.rows("rows")
            m.say(done.text("message"))
            m.objectWillChange.send()
        }
    }

    private func remove() {
        m.layers.confirm("GitHub の接続を削除", "保存したアクセストークンを消します。元に戻せません。", "削除") {
            m.attempt { try m.connections.write(key, nil) }
            rows = []
            m.objectWillChange.send()
        }
    }
}

private struct WatchSetting: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var busy = false

    var body: some View {
        let on = row.text("value") == "true"
        HStack(spacing: s(1)) {
            if on { Btn(icon: "play", fill: .ghost, size: .s, tip: "今すぐチェック", tag: "watch-now", busy: busy, run: check) }
            OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.put(row, $0) }
        }
    }

    private func check() {
        busy = true
        m.run {
            defer { busy = false }
            if await m.job("watch", m.profile) { BackgroundWork.record(m.profile, "watch", true) }
        }
    }
}

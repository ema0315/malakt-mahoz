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
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .trailing, spacing: s(2)) {
            if let account = github.saved { joined(account) } else if github.waiting { waiting } else {
                Btn("GitHub で続ける", size: .s, tag: "github-in") { github.signIn() }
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

    private func joined(_ account: Connection) -> some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Limit(max: CONTROL) { Txt("@\(account.model)", lines: 1).accessibilityIdentifier("github-account") }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "接続を削除", tag: "github-remove", run: remove)
        }
    }

    private func remove() {
        m.layers.confirm("GitHub の接続を削除", "この端末からサインアウトします。", "削除") {
            m.attempt { try github.forget() }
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

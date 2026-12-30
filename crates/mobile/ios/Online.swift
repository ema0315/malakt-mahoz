import SwiftUI
import UIKit

struct OnlineSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        if row.text("look") == "github" { GithubSetting(m: m, github: m.github, row: row).id(m.profile) } else { WatchSetting(m: m, row: row) }
    }
}

struct AccountSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Txt(row.text("text"), lines: 1).accessibilityIdentifier("github-account")
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("gh から読み直す"), tag: "github-read", busy: row.flag("busy")) { m.put(row, "") }
        }
    }
}

private struct GithubSetting: View {
    @ObservedObject var m: Mobile
    @ObservedObject var github: Github
    let row: Record
    @Environment(\.look) private var look

    private var place: String {
        let chosen = row.text("value")
        if !chosen.isEmpty { return chosen }
        return github.saved == nil && !row.text("usual").isEmpty ? row.text("usual") : "phone"
    }

    var body: some View {
        let _ = look
        let choices = row.rows("choices")
        VStack(alignment: .trailing, spacing: s(2)) {
            if !choices.isEmpty {
                Limit(max: CONTROL) {
                    Central(choices.first { $0.selfID == place }?.text("name") ?? "", tag: "menu:\(row.selfID)", tip: row.text("name"), wide: true) { rect in
                        m.layers.menu(rect, choices.map { one in Choice(one.text("name"), "", one.selfID == place) { m.put(row, one.selfID) } })
                    }
                }
            }
            if place != "phone" { PcAccount(m: m).id(place) } else if let account = github.saved { joined(account) } else if github.waiting { waiting } else {
                Btn(tr("GitHub で続ける"), size: .s, tag: "github-in", whole: true) { github.signIn() }
            }
        }
    }

    private var waiting: some View {
        HStack(spacing: s(1)) {
            if github.code.isEmpty { Btn(tr("サインイン中"), size: .s, tag: "github-waiting", busy: true) {} } else {
                Txt(github.code, mono: true, lines: 1).padding(.trailing, s(1)).accessibilityIdentifier("github-code")
                Btn(icon: "copy", fill: .ghost, size: .s, tip: tr("コードをコピー"), tag: "github-copy") { github.copy() }
                Btn(icon: "external-link", fill: .ghost, size: .s, tip: tr("ページを開く"), tag: "github-open") { github.open() }
            }
            Btn(icon: "x", fill: .ghost, size: .s, tip: tr("キャンセル"), tag: "github-cancel") { github.cancel() }
        }
    }

    private func joined(_ account: Connection) -> some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Limit(max: CONTROL) { Txt("@\(account.model)", lines: 1).accessibilityIdentifier("github-account") }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("接続を削除"), tag: "github-remove", run: remove)
        }
    }

    private func remove() {
        m.layers.confirm(tr("GitHub の接続を削除"), tr("この端末からサインアウトします。"), tr("削除")) {
            m.attempt { try github.forget() }
        }
    }
}

private struct PcAccount: View {
    @ObservedObject var m: Mobile
    @State private var text = ""
    @State private var busy = true
    @State private var turn = 0

    var body: some View {
        HStack(spacing: s(1)) {
            Icon("github", size: s(4), tint: C.mutedText).padding(.trailing, s(1))
            Limit(max: CONTROL) { Txt(text, lines: 2).accessibilityIdentifier("github-account") }
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("gh から読み直す"), tag: "github-read", busy: busy) { turn += 1 }
        }
        .task(id: turn) { await read() }
    }

    private func read() async {
        busy = true
        defer { if !Task.isCancelled { busy = false } }
        do {
            let next = try await m.send(native("gh", ["command": "account", "values": ["pcSecret": m.pcSecret()] as Record])).text("text")
            if !Task.isCancelled { text = next }
        } catch { if !(error is CancellationError), !Task.isCancelled { text = error.localizedDescription } }
    }
}

private struct WatchSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let on = row.text("value") == "true"
        HStack(spacing: s(1)) {
            if on { Btn(icon: "play", fill: .ghost, size: .s, tip: tr("今すぐチェック"), tag: "watch-now", busy: m.checking) { m.check(loud: true) } }
            OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.put(row, $0) }
        }
    }
}

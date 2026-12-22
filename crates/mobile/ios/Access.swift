import SwiftUI
import UIKit

private func ability(_ readOnly: Bool) -> String { readOnly ? "読み取りのみ" : "読み書き" }

private func clientText(_ url: String, _ key: String) -> String {
    let server: Record = ["type": "http", "url": url, "headers": ["Authorization": "Bearer \(key)"]]
    let config: Record = ["mcpServers": ["malakt-mahoz": server]]
    let data = try? JSONSerialization.data(withJSONObject: config, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    return data.map { String(decoding: $0, as: UTF8.self) } ?? ""
}

private extension Mobile {
    func access(_ command: String, _ entries: [String: Any?] = [:], then: @escaping (Record) -> Void = { _ in }) {
        run { [self] in
            then(try await send(native("access", entries).with(["command": command])))
            try await load()
        }
    }
}

struct AccessKeys: View {
    @ObservedObject var m: Mobile
    @State private var open = ""
    @State private var issued: (id: String, secret: String)?
    @State private var adding = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, native("access", ["command": "list"])) { told in
            let keys = told.rows("keys")
            VStack(alignment: .leading, spacing: s(3)) {
                if let key = keys.first(where: { $0.selfID == open }) { detail(key, keys) } else { list(keys) }
            }
        }
    }

    @ViewBuilder private func list(_ keys: [Record]) -> some View {
        if keys.isEmpty && !adding { Quiet("アクセスキーなし", size: Size.SM).padding(.horizontal, s(3)).padding(.vertical, s(2)) }
        if !keys.isEmpty {
            VStack(alignment: .leading, spacing: s(2)) {
                ForEach(keys, id: \.selfID) { key in
                    KeyRow(icon: "key-round", title: key.text("name"), facts: [ability(key.flag("read_only")), key.text("masked")], tag: "key:\(key.selfID)") {
                        open = key.selfID
                    }
                }
            }
        }
        if adding { NewKey(close: { adding = false }) { issue(keys, $0, $1) } }
        else { Btn("アクセスキーを発行", "plus", tag: "key-add") { adding = true } }
    }

    private func detail(_ key: Record, _ keys: [Record]) -> some View {
        let id = key.selfID
        let name = key.text("name")
        return KeyDetail("アクセスキー", tag: "key-back", back: { open = "" }) {
            if let issued, issued.id == id { Issued(m: m, secret: issued.secret) { self.issued = nil } }
        } lines: {
            KeyLine("名前", first: true) { Txt(name).padding(.top, s(1)) }
            KeyLine("キー") { Txt(key.text("masked"), mono: true, lines: 1).padding(.top, s(1)) }
            KeyLine("権限") { Txt(ability(key.flag("read_only"))).padding(.top, s(1)) }
        } foot: {
            Plain("ローテート", "refresh-cw", tag: "key-rotate") { _ in
                m.layers.confirm("「\(name)」のローテート", "新しいキーを発行します。今のキーは使えなくなります。", "発行") {
                    m.access("rotate", ["id": id]) { issued = (id, $0.text("secret")) }
                }
            }
            Btn("失効させる", "trash", fill: .dangerFramed, size: .s, tag: "key-revoke") {
                m.layers.confirm("「\(name)」の失効", "このキーは使えなくなります。元に戻せません。", "失効させる") {
                    m.access("revoke", ["id": id]) { _ in open = "" }
                }
            }
        }
    }

    private func issue(_ keys: [Record], _ name: String, _ readOnly: Bool) {
        let known = Set(keys.map(\.selfID))
        m.access("issue", ["name": name, "read_only": readOnly]) { done in
            guard let made = done.rows("keys").first(where: { !known.contains($0.selfID) }) else { return }
            issued = (made.selfID, done.text("secret"))
            adding = false
            open = made.selfID
        }
    }
}

private struct NewKey: View {
    let close: () -> Void
    let done: (String, Bool) -> Void
    @State private var name = ""
    @State private var readOnly = true
    @State private var focus = Focus()

    private var given: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func issue() { if !given.isEmpty { done(given, readOnly) } }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Entry(name, hint: "名前", tag: "key-name", focus: focus, done: issue) { name = $0 }
            Wrap(gap: s(1.5)) {
                Pill("読み書き", !readOnly) { readOnly = false }
                Pill("読み取りのみ", readOnly) { readOnly = true }
            }
            Foot {
                Btn("キャンセル", fill: .ghost, size: .s, tag: "key-cancel", run: close)
                Btn("発行", fill: .primary, size: .s, tag: "key-issue", enabled: !given.isEmpty, run: issue)
            }
        }
        .padding(s(3) + 1)
        .overlay(Frame(color: C.border, corner: Round.md))
        .onAppear { focus.request() }
    }
}

struct Keyless: View {
    @ObservedObject var m: Mobile
    @State private var open = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, native("access", ["command": "list"])) { told in
            let rules = told.rows("rules")
            VStack(alignment: .leading, spacing: s(3)) {
                if let rule = rules.first(where: { $0.selfID == open }) { detail(rule, rules) } else { list(rules) }
            }
        }
    }

    @ViewBuilder private func list(_ rules: [Record]) -> some View {
        if rules.isEmpty { Quiet("なし（アクセスキー必須）", size: Size.SM).padding(.horizontal, s(3)).padding(.vertical, s(2)) } else {
            VStack(alignment: .leading, spacing: s(2)) {
                ForEach(rules, id: \.selfID) { rule in
                    KeyRow(icon: "plug-zap", title: rule.text("name"), facts: [ability(rule.flag("read_only"))], tag: "keyless:\(rule.selfID)") {
                        open = rule.selfID
                    }
                }
            }
        }
        Btn("キーなしの接続を追加", "plus", tag: "keyless-add") { add(rules, true) }
    }

    private func detail(_ rule: Record, _ rules: [Record]) -> some View {
        let id = rule.selfID
        let readOnly = rule.flag("read_only")
        return KeyDetail("キーなしの接続", tag: "keyless-back", back: { open = "" }) { EmptyView() } lines: {
            KeyLine("権限", first: true) {
                Wrap(gap: s(1.5)) {
                    Pill("読み書き", !readOnly) { if readOnly { turn(rules, id, false) } }
                    Pill("読み取りのみ", readOnly) { if !readOnly { turn(rules, id, true) } }
                }
            }
        } foot: {
            Btn("この決まりを外す", "trash", fill: .dangerFramed, size: .s, tag: "keyless-remove") {
                m.access("remove_rule", ["id": id]) { _ in open = "" }
            }
        }
    }

    private func add(_ rules: [Record], _ readOnly: Bool, then: @escaping () -> Void = {}) {
        let known = Set(rules.map(\.selfID))
        m.access("add_rule", ["read_only": readOnly]) { done in
            open = done.rows("rules").first { !known.contains($0.selfID) }?.selfID ?? ""
            then()
        }
    }

    private func turn(_ rules: [Record], _ id: String, _ readOnly: Bool) {
        add(rules, readOnly) { m.access("remove_rule", ["id": id]) }
    }
}

private struct KeyRow: View {
    let icon: String
    let title: String
    let facts: [String]
    let tag: String
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(3)) {
            Icon(icon, size: s(4), tint: C.mutedText)
            VStack(alignment: .leading, spacing: s(0.5)) {
                Txt(title, lines: 1)
                ForEach(facts, id: \.self) { Quiet($0, lines: 1) }
            }
            .wide()
            Icon("chevron-right", size: s(4), tint: C.mutedText)
        }
        .padding(.horizontal, s(3) + 1).padding(.vertical, s(2) + 1)
        .frame(minHeight: u(52))
        .press(tag, label: ([title] + facts).joined(separator: " "), active: C.muted, corner: Round.md, run: run)
        .overlay(Frame(color: C.border, corner: Round.md))
    }
}

private struct KeyDetail<Top: View, Lines: View, Bottom: View>: View {
    private let name: String
    private let tag: String
    private let back: () -> Void
    private let top: Top
    private let lines: Lines
    private let foot: Bottom

    init(
        _ name: String, tag: String, back: @escaping () -> Void, @ViewBuilder top: () -> Top, @ViewBuilder lines: () -> Lines, @ViewBuilder foot: () -> Bottom
    ) {
        self.name = name
        self.tag = tag
        self.back = back
        self.top = top()
        self.lines = lines()
        self.foot = foot()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Btn(name, "chevron-left", fill: .ghost, size: .s, tip: "一覧に戻る", tag: tag, run: back)
            top
            VStack(alignment: .leading, spacing: 0) { lines }
                .padding(.horizontal, s(3)).padding(1)
                .overlay(Frame(color: C.border, corner: Round.md))
            Wrap(gap: s(1.5)) { foot }
        }
    }
}

private struct KeyLine<Content: View>: View {
    private let name: String
    private let first: Bool
    private let content: Content
    @Environment(\.look) private var look

    init(_ name: String, first: Bool = false, @ViewBuilder content: () -> Content) {
        self.name = name
        self.first = first
        self.content = content()
    }

    var body: some View {
        let _ = look
        Beside(lead: u(96), gap: s(3), least: u(100)) {
            Quiet(name, size: Size.SM).padding(.top, s(1))
            ZStack(alignment: .topLeading) { content }
        }
        .padding(.vertical, s(2.5))
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule(color: C.border.opacity(0.6)) } }
    }
}

private struct Issued: View {
    @ObservedObject var m: Mobile
    let secret: String
    let hide: () -> Void
    @State private var url = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(alignment: .top, spacing: s(2)) {
                Txt("発行したキー（表示は今回のみ）").wide()
                Btn("隠す", "x", fill: .ghost, size: .s, tag: "key-hide", run: hide)
            }
            Txt(secret, mono: true).textSelection(.enabled).accessibilityIdentifier("key-secret")
            Wrap(gap: s(1.5)) {
                Plain("キーをコピー", "copy", tag: "key-copy") { _ in m.copy(secret, "アクセスキーをコピーしました。") }
                if !url.isEmpty {
                    Plain("MCP の設定（JSON）", "braces", tag: "key-config") { _ in m.copy(clientText(url, secret), "MCP の設定をコピーしました。") }
                }
            }
        }
        .padding(s(3))
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.secondary))
        .task { url = ((try? await m.send(native("mcp", ["command": "status"]))) ?? [:]).text("url") }
    }
}

struct HttpSetting<Label: View>: View {
    @ObservedObject var m: Mobile
    @ViewBuilder let label: () -> Label
    @State private var state: Record?
    @State private var fixed = false
    @State private var port = ""
    @State private var busy = false
    @State private var fault = ""
    @Environment(\.look) private var look

    private var url: String { state?.text("url") ?? "" }
    private var running: Bool { !url.isEmpty }
    private var ready: Bool { state != nil && (UInt16(port) ?? 0) > 0 }

    private func call(_ command: String) {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        Task {
            defer { busy = false }
            do {
                let entries: [String: Any?] = ["command": command, "port": Int(UInt16(port) ?? 0), "fixed": fixed, "epoch": state?.int("epoch") ?? 0]
                let next = try await m.send(native("mcp", entries))
                state = next
                fixed = next.flag("fixed")
                port = next.text("port")
            } catch { fault = error.localizedDescription }
        }
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: s(4)) {
                label().wide()
                if running { Plain("停止する", "square", tag: "http-stop", enabled: !busy) { _ in call("stop") } }
                else { Plain("起動する", "play", tag: "http-start", enabled: ready && !busy) { _ in call("start") } }
            }
            HStack(spacing: s(2)) {
                Circle().fill(running ? C.success : C.mutedText).frame(width: s(2), height: s(2))
                Txt(running ? "受付中" : "停止中", color: running ? nil : C.mutedText, lines: 1).accessibilityIdentifier("http-state")
            }
            if running { address }
            place
            if !fault.isEmpty { broken }
        }
        .task(id: m.profile) { call("status") }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in call("status") }
    }

    private var address: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Txt(url, mono: true).textSelection(.enabled).accessibilityIdentifier("http-url")
            Wrap(gap: s(1)) {
                Btn("URL をコピー", "copy", fill: .ghost, size: .s, tag: "http-copy") { m.copy(url, "URL をコピーしました。") }
                Btn("MCP の設定（JSON）", "braces", fill: .ghost, size: .s, tag: "http-config") {
                    m.copy(clientText(url, "<ACCESS_KEY>"), "MCP の設定をコピーしました。")
                }
            }
        }
    }

    private var place: some View {
        Wrap(gap: s(3)) {
            Quiet("ポート", size: Size.SM).frame(width: u(96), alignment: .leading)
            HStack(spacing: s(1.5)) {
                Pill("自動", !fixed, enabled: !running) { fixed = false }
                Pill("固定", fixed, enabled: !running) { fixed = true }
            }
            if fixed && !running {
                Entry(port, tip: "ポート", tag: "http-port", small: true, mono: true, kind: .numberPad) { port = String($0.filter(\.isNumber).prefix(5)) }
                    .frame(width: u(120))
            } else { Quiet(fixed ? port : "\(port)（空きポートを自動で選択）", size: Size.SM) }
        }
    }

    private var broken: some View {
        HStack(alignment: .top, spacing: s(1.5)) {
            Icon("circle-alert", size: s(4), tint: C.danger).padding(.top, s(0.5))
            Txt(fault, color: C.danger)
        }
    }
}

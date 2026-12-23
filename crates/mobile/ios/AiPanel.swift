import SwiftUI
import UIKit

struct AiSetting: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record

    var body: some View {
        let served = seat.served()
        switch row.text("look") {
        case "service":
            Plain(served.name, tag: "service", tip: row.text("name"), wide: true, more: true) { rect in
                m.layers.popup(rect) { layer in
                    ServicePick(m: m, on: served.id) { id in
                        m.layers.close(layer)
                        seat.service(id)
                    }
                }
            }
        case "model":
            Plain(m.modelName(served.own, served.model), tag: "model", tip: row.text("name"), wide: true, more: true) { rect in
                m.layers.popup(rect) { layer in
                    ModelPick(m: m, config: served.own, on: served.model) { id in
                        m.layers.close(layer)
                        seat.model(id)
                    }
                }
            }
        case "effort": Depths(m: m, seat: seat, served: served)
        case "coordinator": Coordinator(m: m, row: row, served: served)
        case "custom" where m.mirrored: CustomOnPc(m: m, row: row).id("\(row.text("name")).\(row.text("url")).\(served.id)")
        case "custom": CustomSetting(m: m, served: served).id("\(served.id).\(m.profile)")
        case "server": ServerSetting(m: m, served: served, tip: row.text("name")).id("\(served.id).\(m.profile)")
        case "plan": PlanSetting(m: m, plan: m.plan, kept: m.mirrored ? row.text("text") : nil)
        case "key" where m.mirrored:
            KeySetting(kept: row.text("text"), optional: !row.flag("needed"), own: row.flag("own"), tip: row.text("name"), drop: { m.put(row, "") }, keep: { m.put(row, $0) }).id("\(served.id).\(m.profile)")
        case "key":
            KeySetting(kept: served.own.token.isEmpty ? "" : masked(served.own.token), optional: served.kind != "api", own: true, tip: row.text("name"), drop: { m.dropKey(served) }, keep: { token in
                var next = served.own
                next.token = token
                m.keep(served.row, next)
            }).id("\(served.id).\(m.profile)")
        default: AgentSetting(m: m, served: served).id("\(served.id).\(m.profile)")
        }
    }
}

extension Mobile {
    func steps(_ served: Served) -> [(String, String)] {
        if let told = told(served.own) { return told }
        let told = listed(served.own)?.efforts ?? []
        if !told.isEmpty { return efforts.filter { $0.0 == "default" || told.contains($0.0) } }
        return served.row.flag("effort") ? efforts : []
    }
}

private struct Depths: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let served: Served

    var body: some View {
        let rows = m.steps(served)
        Wrap(gap: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                Ticked(rows[index].1, rows[index].0 == served.effort, "effort:\(rows[index].0)") { seat.effort(rows[index].0) }
            }
        }
    }
}

struct Ticked: View {
    private let label: String
    private let on: Bool
    private let tag: String
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ label: String, _ on: Bool, _ tag: String, run: @escaping () -> Void) {
        self.label = label
        self.on = on
        self.tag = tag
        self.run = run
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(1)) {
            if on { Icon("check", size: s(3), tint: C.primaryText) }
            Txt(label, size: Size.XS, color: on ? C.primaryText : C.foreground, lines: 1)
        }
        .padding(.horizontal, s(2.5) + 1)
        .frame(minHeight: s(7))
        .press(tag, base: on ? C.primaryFill : C.raised, active: on ? C.primaryPressed : C.pressed, corner: Round.md, on: on, run: run)
        .overlay(Frame(color: on ? C.primary : C.input, corner: Round.md))
    }
}

private struct Coordinator: View {
    @ObservedObject var m: Mobile
    let row: Record
    let served: Served

    var body: some View {
        let now = row.text("value")
        Limit(max: CONTROL) {
            Plain(now.isEmpty ? "今のモデル" : m.modelName(served.own, now), tag: "coordinator", tip: row.text("name"), more: true) { rect in
                m.layers.menu(rect, choices(now))
            }
        }
    }

    private func choices(_ now: String) -> [Choice] {
        let all = m.models(served.own)
        let known = all.filter { $0.flag("listed") || $0.selfID == now }
        let shown = known.isEmpty ? all : known
        return [Choice("今のモデル", "", now.isEmpty) { m.put(row, "") }]
            + shown.map { model in Choice(model.text("name"), "", model.selfID == now) { m.put(row, model.selfID) } }
    }
}

private struct CustomSetting: View {
    @ObservedObject var m: Mobile
    let served: Served
    @State private var name: String
    @State private var url: String
    @State private var removing = false
    @Environment(\.look) private var look

    init(m: Mobile, served: Served) {
        self.m = m
        self.served = served
        _name = State(initialValue: served.own.nickname ?? "")
        _url = State(initialValue: served.own.endpoint)
    }

    var body: some View {
        let _ = look
        if removing { asked } else {
            VStack(alignment: .leading, spacing: s(2)) {
                HStack(spacing: s(1)) {
                    Entry(name, hint: "名前", tag: "custom-name", small: true, leave: save, done: save) { name = $0 }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: "サービスを削除", tag: "custom-remove") { removing = true }
                }
                Entry(url, hint: "https://", tip: "接続先", tag: "custom-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
            }
        }
    }

    private var asked: some View {
        Wrap(gap: s(2), end: true) {
            Txt("「\(served.name)」を本当に削除していいですか？")
            Btn("いいえ", fill: .ghost, size: .s) { removing = false }
            Btn("はい", fill: .danger, size: .s, tag: "custom-remove-yes") {
                m.forget(served.row)
                name = ""
                url = Connection.make(served.row).endpoint
                removing = false
            }
        }
    }

    private func save() {
        let given = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let place = url.trimmingCharacters(in: .whitespacesAndNewlines)
        var next = served.own
        next.nickname = given.isEmpty ? nil : given
        if next.endpoint != place {
            next.endpoint = place
            next.token = ""
        }
        if next != served.own { m.keep(served.row, next) }
    }
}

private struct CustomOnPc: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var name: String
    @State private var url: String
    @State private var removing = false
    @Environment(\.look) private var look

    init(m: Mobile, row: Record) {
        self.m = m
        self.row = row
        _name = State(initialValue: row.text("name"))
        _url = State(initialValue: row.text("url"))
    }

    var body: some View {
        let _ = look
        if removing { asked } else {
            VStack(alignment: .leading, spacing: s(2)) {
                Wrap(gap: s(1)) {
                    ForEach(row.rows("shapes"), id: \.selfID) { shape in
                        Ticked(shape.text("name"), shape.selfID == row.text("shape"), "custom-shape:\(shape.selfID)") { save(shape.selfID) }
                    }
                }
                HStack(spacing: s(1)) {
                    Entry(name, hint: "名前", tag: "custom-name", small: true, leave: leave, done: leave) { name = $0 }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: "サービスを削除", tag: "custom-remove") { removing = true }
                }
                Entry(url, hint: row.text("hint"), tip: "接続先", tag: "custom-url", small: true, kind: .URL, leave: leave, done: leave) { url = $0 }
            }
        }
    }

    private var asked: some View {
        Wrap(gap: s(2), end: true) {
            Txt("「\(row.text("name"))」を本当に削除していいですか？")
            Btn("いいえ", fill: .ghost, size: .s) { removing = false }
            Btn("はい", fill: .danger, size: .s, tag: "custom-remove-yes") { m.put(row, "") }
        }
    }

    private func tidy(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func leave() {
        if tidy(name) != row.text("name") || tidy(url) != row.text("url") { save(row.text("shape")) }
    }

    private func save(_ shape: String) {
        m.put(row, line(["name": tidy(name), "url": tidy(url), "shape": shape] as Record))
    }
}

private struct ServerSetting: View {
    @ObservedObject var m: Mobile
    let served: Served
    let tip: String
    @State private var url: String

    init(m: Mobile, served: Served, tip: String) {
        self.m = m
        self.served = served
        self.tip = tip
        _url = State(initialValue: served.own.endpoint)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            place
            if let fault = m.listed(served.own)?.fault, !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).accessibilityIdentifier("server-fault") }
        }
    }

    private var place: some View {
        HStack(spacing: s(1)) {
            Entry(url, hint: "https://", tip: tip, tag: "server-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "モデル一覧を更新", tag: "server-models", enabled: m.lists(served.own), busy: m.listed(served.own)?.busy == true) { m.listModels(served.own, again: true) }
        }
    }

    private func save() {
        let place = url.trimmingCharacters(in: .whitespacesAndNewlines)
        guard place != served.own.endpoint else { return }
        var next = served.own
        next.endpoint = place
        next.token = ""
        m.keep(served.row, next)
    }
}

private struct PlanSetting: View {
    @ObservedObject var m: Mobile
    @ObservedObject var plan: Plan
    let kept: String?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if plan.waiting {
            HStack(spacing: s(1)) {
                Btn("ブラウザでサインイン中", size: .s, tag: "plan-waiting", busy: true) {}
                Btn(icon: "x", fill: .ghost, size: .s, tip: "キャンセル", tag: "plan-cancel") { plan.cancel() }
            }
        } else if let account = kept ?? plan.account, !account.isEmpty {
            HStack(spacing: s(1)) {
                Icon("circle-user-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(account, lines: 1).accessibilityIdentifier("plan-account")
                Btn(icon: "chart-column", fill: .ghost, size: .s, tip: "使用量", tag: "plan-usage") { plan.usage() }
                Btn(icon: "log-out", fill: .ghost, size: .s, tip: "サインアウト", tag: "plan-out") { plan.signOut() }
            }
        } else {
            Plain("ChatGPT で続ける", tag: "plan-in") { _ in plan.signIn() }
        }
    }
}

func masked(_ key: String) -> String { key.count > 8 ? "••••" + key.suffix(4) : "••••" }

private struct KeySetting: View {
    let kept: String
    let optional: Bool
    let own: Bool
    let tip: String
    let drop: () -> Void
    let keep: (String) -> Void
    @State private var text = ""
    @State private var editing = false
    @State private var focus = Focus()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if !kept.isEmpty && !editing {
            HStack(spacing: s(1)) {
                Icon("key-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(kept, lines: 1).accessibilityIdentifier("key-state")
                Btn(icon: "pen", fill: .ghost, size: .s, tip: "API キーを変更", tag: "key-edit") {
                    editing = true
                    focus.request()
                }
                if own { Btn(icon: "trash", fill: .ghost, size: .s, tip: "API キーを削除", tag: "key-delete", run: drop) }
            }
        } else {
            HStack(spacing: s(1)) {
                Entry(text, hint: optional ? "任意" : "", tip: tip, tag: "key", small: true, secret: true, focus: focus, done: save) { text = $0 }
                Btn(icon: "check", fill: .primary, size: .s, tip: "API キーを保存", tag: "key-save") { if typed.isEmpty { focus.request() } else { save() } }
                if editing {
                    Btn(icon: "x", fill: .ghost, size: .s, tip: "キャンセル", tag: "key-cancel") {
                        text = ""
                        editing = false
                    }
                }
            }
            .frame(maxWidth: CONTROL)
        }
    }

    private var typed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func save() {
        guard !typed.isEmpty else { return }
        keep(typed)
        text = ""
        editing = false
        dismissKeyboard()
    }
}

private struct AgentSetting: View {
    @ObservedObject var m: Mobile
    let served: Served

    private var remote: Bool { served.own.cwd != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            if served.kind == "agent" {
                Wrap(gap: s(1)) {
                    Ticked("端末内", !remote, "agent-local") { turn(false) }
                    Ticked("WebSocket", remote, "agent-remote") { turn(true) }
                }
            }
            if remote { AgentServer(m: m, served: served) } else { program }
        }
    }

    private var program: some View {
        let name = served.own.endpoint.dropFirst(localAgent.count).split(separator: "/").first.map(String.init) ?? ""
        return Plain(name.isEmpty ? "未選択" : name, "square-terminal", tag: "agent-program", tip: "プログラム", wide: true, more: true) { rect in
            m.run {
                let rows = try await m.programRows()
                if rows.isEmpty { m.programs(pick) } else { m.layers.menu(rect, choices(rows, name)) }
            }
        }
    }

    private func choices(_ rows: [Record], _ name: String) -> [Choice] {
        rows.map { row in Choice(row.selfID, "", row.selfID == name) { pick(row) } } + [Choice.line, Choice("追加と削除", "settings") { m.programs(pick) }]
    }

    private func pick(_ row: Record) {
        m.keep(served.row, Connection("\(localAgent)\(row.selfID)/\(row.text("hash"))", "default", provider: served.id))
    }

    private func turn(_ next: Bool) {
        guard next != remote else { return }
        let saved = (try? m.connections.option(m.profile, served.id, m.services())) ?? nil
        if let saved, (saved.cwd != nil) == next { m.unsaved["\(served.id).\(m.profile)"] = nil } else { m.keep(served.row, Connection.make(served.row, remote: next)) }
    }
}

private struct AgentServer: View {
    @ObservedObject var m: Mobile
    let served: Served
    @State private var url: String
    @State private var folder: String
    @State private var token: String

    init(m: Mobile, served: Served) {
        self.m = m
        self.served = served
        _url = State(initialValue: served.own.endpoint)
        _folder = State(initialValue: served.own.cwd ?? "/")
        _token = State(initialValue: served.own.token)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Lined("URL") {
                Entry(url, hint: "wss://", tip: "サーバーの URL", tag: "agent-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
            }
            Lined("作業フォルダ") {
                Entry(folder, hint: "/", tip: "作業フォルダ", tag: "agent-folder", small: true, mono: true, leave: save, done: save) { folder = $0 }
            }
            Lined("トークン") {
                Entry(token, hint: "任意", tip: "トークン", tag: "agent-token", small: true, secret: true, leave: save, done: save) { token = $0 }
            }
        }
    }

    private func save() {
        let place = url.trimmingCharacters(in: .whitespacesAndNewlines)
        let key = token.trimmingCharacters(in: .whitespacesAndNewlines)
        var next = served.own
        if next.endpoint != place && next.token == key {
            token = ""
            next.token = ""
        } else { next.token = key }
        next.endpoint = place
        next.cwd = folder.trimmingCharacters(in: .whitespacesAndNewlines)
        next.model = next.model.isEmpty ? "default" : next.model
        if next != served.own { m.keep(served.row, next) }
    }
}

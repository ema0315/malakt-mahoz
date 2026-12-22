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
            Select(served.name, tag: "service", tip: row.text("name"), small: true, wide: true) { rect in
                m.layers.popup(rect) { layer in
                    ServicePick(m: m, on: served.id) { id in
                        m.layers.close(layer)
                        seat.service(id)
                    }
                }
            }
        case "model":
            Select(m.modelName(served.own, served.model), tag: "model", tip: row.text("name"), small: true, wide: true) { rect in
                m.layers.popup(rect) { layer in
                    ModelPick(m: m, config: served.own, on: served.model) { id in
                        m.layers.close(layer)
                        seat.model(id)
                    }
                }
            }
        case "effort": Depths(m: m, seat: seat, served: served)
        case "coordinator": Coordinator(m: m, row: row, served: served)
        case "custom": CustomSetting(m: m, served: served).id("\(served.id).\(m.profile)")
        case "server": ServerSetting(m: m, served: served, tip: row.text("name")).id("\(served.id).\(m.profile)")
        case "plan": PlanSetting(m: m, plan: m.plan)
        case "key": KeySetting(m: m, served: served, tip: row.text("name")).id("\(served.id).\(m.profile)")
        default: AgentSetting(m: m, served: served).id("\(served.id).\(m.profile)")
        }
    }
}

private struct Depths: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let served: Served

    var body: some View {
        let told = m.listed(served.own)?.efforts ?? []
        let rows = told.isEmpty ? efforts : efforts.filter { $0.0 == "default" || told.contains($0.0) }
        Wrap(gap: s(1), end: true) {
            ForEach(Array(rows.indices), id: \.self) { index in
                Chip(rows[index].1, rows[index].0 == served.effort, tag: "effort:\(rows[index].0)") { seat.effort(rows[index].0) }
            }
        }
    }
}

private struct Coordinator: View {
    @ObservedObject var m: Mobile
    let row: Record
    let served: Served

    var body: some View {
        let now = row.text("value")
        Limit(max: CONTROL) {
            Select(now.isEmpty ? "今のモデル" : m.modelName(served.own, now), tag: "coordinator", tip: row.text("name"), small: true) { rect in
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
            VStack(alignment: .leading, spacing: s(1)) {
                Entry(name, hint: "名前", tag: "custom-name", small: true, leave: save, done: save) { name = $0 }
                HStack(spacing: s(1)) {
                    Entry(url, hint: "https://", tip: "接続先", tag: "custom-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: "サービスを削除", tag: "custom-remove") { removing = true }
                }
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
        Entry(url, hint: "https://", tip: tip, tag: "server-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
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
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if plan.waiting {
            HStack(spacing: s(1)) {
                Btn("ブラウザでサインイン中", size: .s, tag: "plan-waiting", busy: true) {}
                Btn(icon: "x", fill: .ghost, size: .s, tip: "キャンセル", tag: "plan-cancel") { plan.cancel() }
            }
        } else if let account = plan.account {
            HStack(spacing: s(1)) {
                Icon("circle-user-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(account, lines: 1).accessibilityIdentifier("plan-account")
                Btn(icon: "chart-column", fill: .ghost, size: .s, tip: "使用量", tag: "plan-usage") { plan.usage() }
                Btn(icon: "log-out", fill: .ghost, size: .s, tip: "サインアウト", tag: "plan-out") { plan.signOut() }
            }
        } else {
            Btn("ChatGPT で続ける", size: .s, tag: "plan-in") { plan.signIn() }
        }
    }
}

func masked(_ key: String) -> String { key.count > 8 ? "••••" + key.suffix(4) : "••••" }

private struct KeySetting: View {
    @ObservedObject var m: Mobile
    let served: Served
    let tip: String
    @State private var text = ""
    @State private var editing = false
    @State private var focus = Focus()
    @Environment(\.look) private var look

    private var kept: String { served.own.token }

    var body: some View {
        let _ = look
        if !kept.isEmpty && !editing {
            HStack(spacing: s(1)) {
                Icon("key-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(masked(kept), lines: 1).accessibilityIdentifier("key-state")
                Btn(icon: "pen", fill: .ghost, size: .s, tip: "API キーを変更", tag: "key-edit") {
                    editing = true
                    focus.request()
                }
                Btn(icon: "trash", fill: .ghost, size: .s, tip: "API キーを削除", tag: "key-delete", run: remove)
            }
        } else {
            HStack(spacing: s(1)) {
                Entry(text, hint: served.kind == "api" ? "" : "任意", tip: tip, tag: "key", small: true, secret: true, focus: focus, done: save) { text = $0 }
                Btn(icon: "check", fill: .primary, size: .s, tip: "API キーを保存", tag: "key-save", enabled: !typed.isEmpty, run: save)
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
        var next = served.own
        next.token = typed
        m.keep(served.row, next)
        text = ""
        editing = false
        dismissKeyboard()
    }

    private func remove() {
        if served.kind == "api" {
            let id = served.id
            m.forget(served.row)
            m.wanted = id
            return
        }
        var next = served.own
        next.token = ""
        m.keep(served.row, next)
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
                    Chip("端末内", !remote, tag: "agent-local") { turn(false) }
                    Chip("WebSocket", remote, tag: "agent-remote") { turn(true) }
                }
            }
            if remote { AgentServer(m: m, served: served) } else { program }
        }
    }

    private var program: some View {
        let name = served.own.endpoint.dropFirst(localAgent.count).split(separator: "/").first.map(String.init) ?? ""
        return Select(name.isEmpty ? "未選択" : name, tag: "agent-program", tip: "プログラム", icon: "square-terminal", small: true, wide: true) { rect in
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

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
            Plain(served.name, mark: served.mark, tag: "service", tip: row.text("name"), spoken: served.spoken, wide: true, more: true) { rect in
                m.layers.popup(rect) { layer in
                    ServicePick(m: m, on: served.id) { id in
                        m.layers.close(layer)
                        m.choose(id, seat)
                    }
                }
            }
        case "model":
            Plain(m.modelName(served.own, served.model), tag: "model", tip: row.text("name"), wide: true, more: true, busy: m.listed(served.own)?.busy == true) { rect in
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
        case "server" where m.mirrored: ServerOnPc(m: m, row: row).id("\(served.id).\(m.profile)")
        case "server": ServerSetting(m: m, served: served, tip: row.text("name")).id("\(served.id).\(m.profile)")
        case "plan": PlanSetting(m: m, plan: m.plan, kept: m.mirrored ? row.text("text") : nil)
        case "key" where m.mirrored:
            KeySetting(kept: row.text("text"), optional: !row.flag("needed"), own: row.flag("own"), tip: row.text("name"), slot: "\(served.id).\(m.profile)", drop: { m.put(row, "") }, keep: { m.put(row, $0) }).id("\(served.id).\(m.profile)")
        case "key":
            KeySetting(kept: served.own.token.isEmpty ? "" : masked(served.own.token), optional: served.kind != "api", own: true, tip: row.text("name"), slot: "\(served.id).\(m.profile)", drop: { m.dropKey(served) }, keep: { token in
                var next = served.own
                next.token = token
                m.keep(served.row, next)
            }).id("\(served.id).\(m.profile)")
        default: EmptyView()
        }
    }
}

private struct Depths: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let served: Served

    var body: some View {
        let rows = m.depths(served)
        VStack(alignment: .leading, spacing: s(1.5)) {
            if !rows.isEmpty {
                Wrap(gap: s(1)) {
                    ForEach(Array(rows.indices), id: \.self) { index in
                        Ticked(rows[index].1, rows[index].0 == served.effort, "effort:\(rows[index].0)") { seat.effort(rows[index].0) }
                    }
                }
            }
            ForEach(m.knobs(served), id: \.selfID) { knob in
                Wrap(gap: s(1)) {
                    ForEach(knob.rows("choices"), id: \.selfID) { row in
                        Ticked(row.text("name"), row.selfID == knob.text("value"), "\(knob.selfID):\(row.selfID)") { seat.param(knob.selfID, row.selfID) }
                    }
                }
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
            Plain(now.isEmpty ? tr("今のモデル") : m.modelName(served.own, now), tag: "coordinator", tip: row.text("name"), more: true) { rect in
                m.layers.menu(rect, choices(now))
            }
        }
    }

    private func choices(_ now: String) -> [Choice] {
        let all = m.models(served.own)
        let known = all.filter { $0.flag("listed") || $0.selfID == now }
        let shown = known.isEmpty ? all : known
        return [Choice(tr("今のモデル"), "", now.isEmpty) { m.put(row, "") }]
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
                    Entry(name, hint: tr("名前"), tag: "custom-name", small: true, leave: save, done: save) { name = $0 }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("サービスを削除"), tag: "custom-remove") { withAnimation(quint(0.2)) { removing = true } }
                }
                Entry(url, hint: "https://", tip: tr("接続先"), tag: "custom-url", small: true, kind: .URL, leave: save, done: save) { url = $0 }
            }
        }
    }

    private var asked: some View {
        Wrap(gap: s(2), end: true) {
            Txt(tr("「{name}」を本当に削除していいですか？", ["name": served.name]))
            Btn(tr("キャンセル"), fill: .ghost, size: .s) { withAnimation(quint(0.2)) { removing = false } }
            Btn(tr("削除"), fill: .danger, size: .s, tag: "custom-remove-yes") {
                m.forget(served.row)
                m.fitting = ""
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
                    Entry(name, hint: tr("名前"), tag: "custom-name", small: true, leave: leave, done: leave) { name = $0 }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("サービスを削除"), tag: "custom-remove") { withAnimation(quint(0.2)) { removing = true } }
                }
                Entry(url, hint: row.text("hint"), tip: tr("接続先"), tag: "custom-url", small: true, kind: .URL, leave: leave, done: leave) { url = $0 }
            }
        }
    }

    private var asked: some View {
        Wrap(gap: s(2), end: true) {
            Txt(tr("「{name}」を本当に削除していいですか？", ["name": row.text("name")]))
            Btn(tr("キャンセル"), fill: .ghost, size: .s) { withAnimation(quint(0.2)) { removing = false } }
            Btn(tr("削除"), fill: .danger, size: .s, tag: "custom-remove-yes") {
                m.put(row, "")
                m.fitting = ""
            }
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
    @State private var found: Record = [:]
    @State private var busy = false

    var body: some View {
        let own = served.own
        let listed = m.listed(own)
        ServerPick(
            value: own.endpoint, tip: tip, tag: "server-url", servers: found.rows("servers"), busy: busy || listed?.busy == true,
            fault: own.endpoint.isEmpty ? found.text("fault") : listed?.fault ?? "", put: use, search: { search(served.own) }
        )
        .onAppear { if own.endpoint.isEmpty && found.isEmpty { search(own) } }
    }

    private func use(_ place: String) {
        var next = served.own
        if place != next.endpoint {
            next.endpoint = place
            next.token = ""
            m.keep(served.row, next)
        }
        search(next)
    }

    private func search(_ first: Connection) {
        guard !busy else { return }
        busy = true
        let row = served.row
        let target = m.profile
        m.run {
            defer { busy = false }
            var asked = first
            var now = first
            repeat {
                asked = now
                let next = try await m.send(native("local_servers", ["values": asked.json.with(["provider": row.selfID])]), target)
                withAnimation(quint(0.2)) { found = next }
                guard target == m.profile else { return }
                now = m.connection(row)
            } while now.endpoint != asked.endpoint
            if now.endpoint.isEmpty && !found.text("url").isEmpty {
                now.endpoint = found.text("url")
                if found.flag("away") { now.token = "" }
                m.keep(row, now)
            } else { m.listModels(now, again: true) }
        }
    }
}

private struct ServerOnPc: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        ServerPick(
            value: row.text("value"), tip: row.text("name"), tag: "text:AiServer", servers: row.rows("servers"), busy: row.flag("busy"),
            fault: row.text("fault"), put: { m.put(row, $0) }, search: { m.put(row, row.text("value")) }
        )
    }
}

private struct ServerPick: View {
    let value: String
    let tip: String
    let tag: String
    let servers: [Record]
    let busy: Bool
    let fault: String
    let put: (String) -> Void
    let search: () -> Void
    @State private var url: String

    init(value: String, tip: String, tag: String, servers: [Record], busy: Bool, fault: String, put: @escaping (String) -> Void, search: @escaping () -> Void) {
        self.value = value
        self.tip = tip
        self.tag = tag
        self.servers = servers
        self.busy = busy
        self.fault = fault
        self.put = put
        self.search = search
        _url = State(initialValue: value)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: s(1)) {
                Entry(url, hint: tr("自動で探す"), tip: tip, tag: tag, small: true, kind: .URL, leave: save, done: save) { url = $0 }
                Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("探し直す"), tag: "server-search", busy: busy, run: search)
            }
            if !servers.isEmpty {
                Wrap(gap: s(1)) {
                    ForEach(servers, id: \.selfID) { server in
                        Ticked(server.text("name"), server.selfID == value || value.isEmpty && server.flag("on"), "server:\(server.selfID)") { put(server.selfID) }
                    }
                }
            }
            if !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).accessibilityIdentifier("server-fault") }
        }
        .onChange(of: value) { url = $0 }
    }

    private func save() {
        let place = url.trimmingCharacters(in: .whitespacesAndNewlines)
        if place != value { put(place) }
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
                Btn(tr("ブラウザでサインイン中"), size: .s, tag: "plan-waiting", busy: true) {}
                Btn(icon: "x", fill: .ghost, size: .s, tip: tr("キャンセル"), tag: "plan-cancel") { plan.cancel() }
            }
        } else if let account = kept ?? plan.account, !account.isEmpty {
            HStack(spacing: s(1)) {
                Icon("circle-user-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(account, lines: 1).accessibilityIdentifier("plan-account")
                Btn(icon: "chart-column", fill: .ghost, size: .s, tip: tr("使用量"), tag: "plan-usage") { plan.usage() }
                Btn(icon: "log-out", fill: .ghost, size: .s, tip: tr("サインアウト"), tag: "plan-out") { plan.signOut() }
            }
        } else {
            Plain(tr("ChatGPT で続ける"), tag: "plan-in") { _ in plan.signIn() }
        }
    }
}

func masked(_ key: String) -> String { key.count > 8 ? "••••" + key.suffix(4) : "••••" }

final class Unsent: ObservableObject {
    @Published var keys: [String: String] = [:]
}

private struct KeySetting: View {
    let kept: String
    let optional: Bool
    let own: Bool
    let tip: String
    let slot: String
    let drop: () -> Void
    let keep: (String) -> Void
    @EnvironmentObject private var unsent: Unsent
    @State private var editing = false
    @State private var focus = Focus()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let changing = editing || !text.isEmpty
        if !kept.isEmpty && !changing {
            HStack(spacing: s(1)) {
                Icon("key-round", size: rem(1), tint: C.mutedText).padding(.trailing, s(1))
                Txt(kept, lines: 1).accessibilityIdentifier("key-state")
                Btn(icon: "pen", fill: .ghost, size: .s, tip: tr("API キーを変更"), tag: "key-edit") {
                    editing = true
                    focus.request()
                }
                if own { Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("API キーを削除"), tag: "key-delete", run: drop) }
            }
        } else {
            HStack(spacing: s(1)) {
                Entry(text, hint: optional ? tr("任意") : "", tip: tip, tag: "key", small: true, secret: true, focus: focus, done: save) { unsent.keys[slot] = $0 }
                Btn(icon: "check", fill: .primary, size: .s, tip: tr("API キーを保存"), tag: "key-save") { if typed.isEmpty { focus.request() } else { save() } }
                if !kept.isEmpty {
                    Btn(icon: "x", fill: .ghost, size: .s, tip: tr("キャンセル"), tag: "key-cancel") {
                        unsent.keys[slot] = nil
                        editing = false
                    }
                }
            }
            .frame(maxWidth: CONTROL)
        }
    }

    private var text: String { unsent.keys[slot] ?? "" }

    private var typed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func save() {
        guard !typed.isEmpty else { return }
        withAnimation(quint(0.2)) {
            keep(typed)
            unsent.keys[slot] = nil
            editing = false
        }
        dismissKeyboard()
    }
}

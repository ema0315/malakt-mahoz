import SwiftUI
import UIKit

private func clientText(_ url: String, _ key: String) -> String {
    let server: Record = ["type": "http", "url": url, "headers": ["Authorization": "Bearer \(key)"]]
    let config: Record = ["mcpServers": ["malakt-mahoz": server]]
    let data = try? JSONSerialization.data(withJSONObject: config, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    return data.map { String(decoding: $0, as: UTF8.self) } ?? ""
}

struct Fresh {
    let id: String
    let secret: String
}

@MainActor final class Access: ObservableObject {
    @Published private(set) var open = ""
    @Published var naming = false
    @Published var wording: String?
    @Published var daily = false
    @Published var issued: Fresh?
    var issuing = false

    func show(_ id: String) {
        withAnimation(quint(0.2)) {
            open = id
            naming = false
            daily = false
        }
    }
}

private extension Mobile {
    @discardableResult
    func access(_ command: String, _ id: String = "", then: @escaping (Record) -> Void = { _ in }) -> Task<Void, Never> { access(command, id, [:], lost: {}, then: then) }

    @discardableResult
    func access(
        _ command: String, _ id: String, _ values: [String: String], lost: @escaping () -> Void, then: @escaping (Record) -> Void = { _ in }
    ) -> Task<Void, Never> {
        run { [self] in
            do { then(try await send(native("access", ["command": command, "id": id, "values": values]))) } catch {
                lost()
                throw error
            }
            try await load()
        }
    }
}

struct AccessKeys: View {
    @ObservedObject var m: Mobile
    @EnvironmentObject private var access: Access
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, native("access", ["command": "list"])) { told in
            let keys = told.rows("keys")
            if let key = keys.first(where: { $0.selfID == access.open }) {
                KeyDetail(m: m, access: access, told: told, kept: key, rule: false).id(key.selfID).transition(.appears)
            } else {
                KeyList(keys: keys, icon: "key-round", tag: "key", none: tr("アクセスキーなし"), open: access.show) {
                    Btn(tr("アクセスキーを発行"), "plus", tag: "key-add", run: issue)
                }
                .transition(.appears)
            }
        }
    }

    private func issue() {
        guard !access.issuing else { return }
        access.issuing = true
        let work = m.access("issue") { told in
            let made = told.text("made")
            withAnimation(quint(0.2)) {
                access.show(made)
                access.issued = Fresh(id: made, secret: told.text("secret"))
                access.wording = nil
                access.naming = true
            }
        }
        Task {
            await work.value
            access.issuing = false
        }
    }
}

struct Keyless: View {
    @ObservedObject var m: Mobile
    @EnvironmentObject private var access: Access
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, native("access", ["command": "list"])) { told in
            let rules = told.rows("rules")
            if let rule = rules.first(where: { $0.selfID == access.open }) {
                KeyDetail(m: m, access: access, told: told, kept: rule, rule: true).id(rule.selfID).transition(.appears)
            } else {
                KeyList(keys: rules, icon: "plug-zap", tag: "keyless", none: tr("なし（アクセスキー必須）"), open: access.show) {
                    Btn(tr("キーなしで使える時間を追加"), "plus", tag: "keyless-add", whole: true) { m.access("add_rule") { access.show($0.text("made")) } }
                }
                .transition(.appears)
            }
        }
    }
}

private struct KeyList<Add: View>: View {
    let keys: [Record]
    let icon: String
    let tag: String
    let none: String
    let open: (String) -> Void
    @ViewBuilder let add: () -> Add

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            if keys.isEmpty { Quiet(none, size: Size.SM).padding(.horizontal, s(3)).padding(.vertical, s(2)) } else {
                VStack(alignment: .leading, spacing: s(2)) {
                    ForEach(keys, id: \.selfID) { key in KeyRow(key: key, icon: icon, tag: "\(tag):\(key.selfID)") { open(key.selfID) } }
                }
            }
            add()
        }
    }
}

private struct KeyRow: View {
    let key: Record
    let icon: String
    let tag: String
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let (title, state, facts) = (key.text("title"), key.text("state"), key.strings("facts"))
        HStack(spacing: s(3)) {
            Icon(icon, size: s(4), tint: C.mutedText)
            VStack(alignment: .leading, spacing: s(0.5)) {
                HStack(alignment: .top, spacing: s(2)) {
                    Txt(title).wide()
                    badge(state, key.flag("usable") ? C.foreground : C.danger)
                }
                ForEach(facts, id: \.self) { Quiet($0) }
            }
            .wide()
            Icon("chevron-right", size: s(4), tint: C.mutedText)
        }
        .padding(.horizontal, s(3) + 1).padding(.vertical, s(2) + 1)
        .frame(minHeight: u(52))
        .press(tag, label: ([title, state] + facts).joined(separator: " "), active: C.muted, corner: Round.md, run: run)
        .overlay(Frame(color: C.border, corner: Round.md))
    }

    private func badge(_ state: String, _ color: Color) -> some View {
        Txt(state, size: Size.XS, color: color, lines: 1)
            .padding(.horizontal, s(2) + 1).padding(.vertical, s(0.5) + 1)
            .overlay(Capsule(style: .circular).strokeBorder(color.opacity(0.5), lineWidth: 1).allowsHitTesting(false))
            .fixedSize()
    }
}

private struct KeyDetail: View {
    @ObservedObject var m: Mobile
    @ObservedObject var access: Access
    let told: Record
    let kept: Record
    let rule: Bool
    @State private var next: Record?
    @State private var asking = false
    @Environment(\.look) private var look

    private var id: String { kept.selfID }
    private var key: Record { next ?? kept }
    private var days: [[Record]] { key.grid("days") }
    private var mode: String { access.daily && days.contains { !$0.isEmpty } ? "per_day" : key.text("hours") }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            Btn(
                rule ? tr("キーなしの接続") : tr("アクセスキー"), "chevron-left", fill: .ghost, size: .s, tip: tr("一覧に戻る"), tag: rule ? "keyless-back" : "key-back"
            ) {
                dismissKeyboard()
                access.show("")
            }
            if let issued = access.issued, issued.id == id { Issued(m: m, secret: issued.secret) { withAnimation(quint(0.2)) { access.issued = nil } } }
            VStack(alignment: .leading, spacing: 0) {
                if !rule {
                    KeyLine(tr("名前"), first: true) { name }
                    KeyLine(tr("キー")) {
                        VStack(alignment: .leading, spacing: s(0.5)) {
                            Txt(key.text("masked"), mono: true, lines: 1)
                            Quiet(key.text("issued"))
                        }
                    }
                }
                KeyLine(tr("状態"), first: rule) { state }
                KeyLine(tr("権限")) { ability }
                KeyLine(tr("ロック中", of: "access")) { locked }
                KeyLine(tr("開始")) { starts }
                KeyLine(tr("期限")) { expires }
                KeyLine(tr("利用時間")) { hours }
            }
            .padding(.horizontal, s(2)).padding(1)
            .overlay(Frame(color: C.border, corner: Round.md))
            Wrap(gap: s(1.5)) { if rule { removal } else { turns } }
        }
        .onChange(of: line(kept)) { _ in next = nil }
    }

    @ViewBuilder private var name: some View {
        if access.naming { KeyName(access: access, name: key.text("name"), save: rename) } else {
            HStack(spacing: s(1.5)) {
                Txt(key.text("name"), lines: 1)
                Icon("pencil", size: s(3.5), tint: C.mutedText)
            }
            .padding(.horizontal, s(2))
            .frame(minHeight: u(26))
            .press("key-name", label: key.text("name"), active: C.muted, corner: Round.md, more: "", hold: { m.layers.tip(tr("名前を変更"), $0) }) {
                access.wording = nil
                access.naming = true
            }
        }
    }

    private var state: some View {
        let usable = key.flag("usable")
        return Txt(usable ? key.text("state") : tr("無効（{state}）", ["state": key.text("state")]), color: usable ? nil : C.danger).accessibilityIdentifier("key-state")
    }

    private var ability: some View {
        Wrap(gap: s(1.5)) {
            ForEach([false, true], id: \.self) { only in
                Pill(only ? tr("読み取りのみ") : tr("読み書き"), key.flag("read_only") == only, tag: "key-read:\(only)") { change("read_only", ["value": String(only)]) }
            }
        }
    }

    private var locked: some View {
        Wrap(gap: s(1.5)) {
            ForEach([true, false], id: \.self) { on in
                Pill(on ? tr("アクセスを許可する") : tr("アクセスを不可能にする"), key.flag("while_locked") == on, tag: "key-locked:\(on)", enabled: !asking) { allow(on) }
            }
        }
    }

    private var starts: some View {
        Wrap(gap: s(1)) {
            moment("starts", "expires", rule ? tr("追加時") : tr("発行時"))
            if !key.text("starts").isEmpty { Btn(tr("外す"), fill: .ghost, size: .s, tag: "key-starts-clear") { change("starts") } }
        }
    }

    private var expires: some View {
        Wrap(gap: s(1)) {
            moment("expires", "starts", tr("なし"))
            Btn(tr("期間"), "chevron-down", fill: .ghost, size: .s, tag: "key-presets", place: { at in
                m.layers.menu(at, told.rows("presets").map { preset in Choice(preset.text("name")) { change("expires_in", ["value": preset.selfID]) } })
            })
        }
    }

    private func moment(_ field: String, _ other: String, _ none: String) -> some View {
        DateField(key.text("\(field)Text"), "key-\(field)", none: none) { at in
            m.pickDate(at, key.text(field), ["other": key.text(other)]) { change(field, ["value": $0]) }
        }
    }

    private var hours: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Wrap(gap: s(1.5)) {
                ForEach(told.rows("modes"), id: \.selfID) { one in
                    Pill(one.text("name"), one.selfID == mode, tag: "key-hours:\(one.selfID)") {
                        change("hours", ["value": one.selfID], daily: one.selfID == "per_day")
                    }
                }
            }
            if mode == "per_day" {
                VStack(alignment: .leading, spacing: s(1)) { ForEach(days.indices, id: \.self) { weekday($0) } }
            } else if let range = days.first(where: { !$0.isEmpty })?.first, mode != "always" { span(nil, 0, range) }
        }
    }

    private func weekday(_ day: Int) -> some View {
        let name = told.strings("weekdays")[day]
        let on = !days[day].isEmpty
        let last = on && days.filter { !$0.isEmpty }.count == 1
        return Wrap(gap: s(3), gapY: s(1)) {
            HStack(spacing: s(2)) {
                Toggle(on, enabled: !last, tip: name, tag: "key-day:\(day)") { _ in change("day", ["day": String(day)], daily: true) }
                Txt(name, lines: 1)
            }
            .frame(minWidth: u(Words.lang == "ja" ? 64 : 80), minHeight: u(28), alignment: .leading)
            if on {
                VStack(alignment: .leading, spacing: s(1)) {
                    ForEach(Array(days[day].enumerated()), id: \.offset) { slot, range in span(day, slot, range) }
                }
            } else { Quiet(tr("なし"), size: Size.SM).frame(minHeight: u(28)) }
        }
    }

    private func span(_ day: Int?, _ slot: Int, _ range: Record) -> some View {
        Wrap(gap: s(1)) {
            clock("from", day, slot, range)
            Txt(Words.lang == "ja" ? "〜" : "–")
            if range.int("to") <= range.int("from") { Quiet(tr("翌日"), size: Size.SM) }
            clock("to", day, slot, range)
        }
    }

    private func clock(_ side: String, _ day: Int?, _ slot: Int, _ range: Record) -> some View {
        let told: (Int) -> String = { String(format: "%d:%02d", $0 / 60, $0 % 60) }
        let now = range.int(side)
        let place = day.map(String.init) ?? "all"
        let tag = "key-\(side):\(place)\(slot > 0 ? ":\(slot)" : "")"
        return Plain(told(now), "chevron-down", tag: tag, tip: side == "from" ? tr("始まりの時刻") : tr("終わりの時刻")) { at in
            let times = (range["\(side)s"] as? [NSNumber] ?? []).map(\.intValue)
            m.layers.menu(at, times.map { time in
                Choice(told(time), "", time == now) {
                    var values = ["slot": String(slot), "value": String(time)]
                    if let day { values["day"] = String(day) }
                    change(side, values)
                }
            }, high: u(320))
        }
    }

    @ViewBuilder private var turns: some View {
        Plain(tr("ローテート"), "refresh-cw", tag: "key-rotate", enabled: !asking) { at in
            m.layers.menu(at, [Choice(tr("新しいキーを発行する（今のキーは使えなくなります）"), whole: true, run: rotate)])
        }
        Btn(tr("失効させる"), "trash", fill: .dangerFramed, size: .s, tag: "key-revoke", place: { at in
            m.layers.menu(at, [Choice(tr("このキーを失効させる（元に戻せません）"), whole: true, run: revoke)])
        })
    }

    private var removal: some View {
        Btn(tr("この決まりを外す"), "trash", fill: .dangerFramed, size: .s, tag: "keyless-remove") { m.access("remove_rule", id) { _ in access.show("") } }
    }

    private func change(_ command: String, _ values: [String: String] = [:], daily each: Bool? = nil) {
        m.access(command, id, values, lost: { access.naming = false }) { told in
            withAnimation(quint(0.2)) {
                next = told.rows(rule ? "rules" : "keys").first { $0.selfID == id }
                if let each { access.daily = each }
                if command == "name" { access.naming = false }
            }
        }
    }

    private func rename(_ text: String) {
        let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty || name == key.text("name") { access.naming = false } else { change("name", ["value": name]) }
    }

    private func allow(_ on: Bool) {
        guard key.flag("while_locked") != on else { return }
        owned(on, rule ? tr("ロック中もキーなしの接続を許可する") : tr("ロック中もこのアクセスキーを許可する")) { change("while_locked", ["value": String(on)]) }
    }

    private func rotate() {
        let name = key.text("name")
        owned(key.flag("while_locked"), tr("ロック中も使えるアクセスキーをローテートする")) {
            m.access("rotate", id) { told in
                withAnimation(quint(0.2)) { access.issued = Fresh(id: told.text("made"), secret: told.text("secret")) }
                m.say(tr("アクセスキー「{name}」をローテートしました。", ["name": name]))
            }
        }
    }

    private func revoke() {
        let name = key.text("name")
        m.access("revoke", id) { _ in
            access.show("")
            access.issued = nil
            m.say(tr("アクセスキー「{name}」を失効させました。", ["name": name]))
        }
    }

    private func owned(_ needed: Bool, _ reason: String, _ then: @escaping () -> Void) {
        guard needed, m.lockEnabled else { return then() }
        guard !asking else { return }
        asking = true
        let target = m.profile
        Task {
            let passed = await Owner.confirm(reason) { m.fail($0) }
            asking = false
            if passed && target == m.profile && !m.locked { then() }
        }
    }
}

private struct KeyName: View {
    @ObservedObject var access: Access
    let name: String
    let save: (String) -> Void
    @State private var focus = Focus()

    var body: some View {
        Entry(
            access.wording ?? name, tip: tr("アクセスキーの名前"), tag: "key-name-input", small: true, focus: focus, all: true,
            leave: leave, done: { dismissKeyboard() }
        ) { access.wording = $0 }
            .onAppear { focus.request() }
    }

    private func leave() {
        if access.wording == nil && InputKeeper.removed { return }
        save(access.wording ?? name)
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
        Beside(lead: u(96), gap: s(3), least: u(280), drop: s(1)) {
            Quiet(name, size: Size.SM)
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
            HStack(spacing: s(2)) {
                Txt(tr("発行したキー（表示は今回のみ）")).wide()
                Btn(tr("隠す"), "x", fill: .ghost, size: .s, tag: "key-hide", run: hide)
            }
            Txt(secret, mono: true).textSelection(.enabled).accessibilityIdentifier("key-secret")
            Wrap(gap: s(1.5)) {
                Plain(tr("キーをコピー"), "copy", tag: "key-copy") { _ in m.copy(secret, tr("アクセスキーをコピーしました。")) }
                if !url.isEmpty {
                    Plain(tr("MCP の設定（JSON）"), "braces", tag: "key-config", whole: true) { _ in m.copy(clientText(url, secret), tr("MCP の設定をコピーしました。")) }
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
    @State private var host = ""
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
                let entries: [String: Any?] = ["command": command, "port": Int(UInt16(port) ?? 0), "fixed": fixed, "host": host, "epoch": state?.int("epoch") ?? 0]
                let next = try await m.send(native("mcp", entries))
                withAnimation(state == nil ? nil : quint(0.2)) {
                    state = next
                    fixed = next.flag("fixed")
                    port = next.text("port")
                    host = next.text("host")
                }
            } catch { withAnimation(quint(0.2)) { fault = error.localizedDescription } }
        }
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: s(4)) {
                label().wide()
                if running { Plain(tr("停止する"), "square", tag: "http-stop", enabled: !busy) { _ in call("stop") } }
                else { Plain(tr("起動する"), "play", tag: "http-start", enabled: ready && !busy) { _ in call("start") } }
            }
            HStack(spacing: s(2)) {
                Circle().fill(running ? C.success : C.mutedText).frame(width: s(2), height: s(2))
                Txt(running ? tr("受付中") : tr("停止中"), color: running ? nil : C.mutedText, lines: 1).accessibilityIdentifier("http-state")
            }
            if running { address }
            place
            named
            if !fault.isEmpty { broken }
        }
        .task(id: m.profile) { call("status") }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in call("status") }
    }

    private var address: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Txt(url, mono: true).textSelection(.enabled).accessibilityIdentifier("http-url")
            Wrap(gap: s(1)) {
                Btn(tr("URL をコピー"), "copy", fill: .ghost, size: .s, tag: "http-copy") { m.copy(url, tr("URL をコピーしました。")) }
                Btn(tr("MCP の設定（JSON）"), "braces", fill: .ghost, size: .s, tag: "http-config") {
                    m.copy(clientText(url, "<ACCESS_KEY>"), tr("MCP の設定をコピーしました。"))
                }
            }
        }
    }

    private var place: some View {
        Wrap(gap: s(3)) {
            Quiet(tr("ポート"), size: Size.SM).frame(width: u(96), alignment: .leading)
            HStack(spacing: s(1.5)) {
                Pill(tr("自動"), !fixed, enabled: !running) { withAnimation(quint(0.2)) { fixed = false } }
                Pill(tr("固定"), fixed, enabled: !running) { withAnimation(quint(0.2)) { fixed = true } }
            }
            if fixed && !running {
                Entry(port, tip: tr("ポート"), tag: "http-port", small: true, mono: true, kind: .numberPad) { port = String($0.filter(\.isNumber).prefix(5)) }
                    .frame(width: u(120))
            } else { Quiet(fixed ? port : tr("{port}（空きポートを自動で選択）", ["port": port]), size: Size.SM) }
        }
    }

    private var named: some View {
        Wrap(gap: s(3)) {
            Quiet(tr("ホスト"), size: Size.SM).frame(width: u(96), alignment: .leading)
            if !running {
                Entry(host, tip: tr("ホスト"), tag: "http-host", small: true, mono: true, kind: .URL) { host = $0 }
                    .frame(width: u(160))
            } else { Quiet(host, size: Size.SM) }
        }
    }

    private var broken: some View {
        HStack(alignment: .top, spacing: s(1.5)) {
            Icon("circle-alert", size: s(4), tint: C.danger).padding(.top, s(0.5))
            Txt(fault, color: C.danger)
        }
    }
}

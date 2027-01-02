import SwiftUI
import UIKit

struct Same: Equatable, @unchecked Sendable {
    private let values: [Any]

    init(_ values: Any...) { self.values = values }

    static func == (a: Same, b: Same) -> Bool { (a.values as NSArray).isEqual(to: b.values) }
}

struct TaskSheet: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let id: String

    var body: some View {
        Reading(m, screen("task", ["id": id]), lost: { if window.task == id { window.task = "" } }) { task in
            Sheeting(m: m, window: window, task: task, mark: Same(task)).equatable().id(task.selfID)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

private struct Sheeting: View {
    let m: Mobile
    let window: Window
    let task: Record
    let mark: Same
    @State private var jump = Jump()
    @State private var lower = false
    @State private var whole = false
    @State private var rows = 0
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ScrollViewReader { reader in
            let _ = (jump.reader = reader)
            Scroll(fill: true) { page.padding(s(4)) }.environment(\.jump, jump)
        }
        .bar(.top) { bar }
        .task { await fill() }
        .task(id: task.selfID) { if task.flag("unread") { m.act("read_task", ["id": task.selfID, "all": true]) } }
        .onChange(of: task.flag("answered")) { if $0 { m.act("read_task", ["id": task.selfID]) } }
    }

    private func fill() async {
        guard !whole else { return }
        do {
            if Look.tall < 1000 { try await Task.sleep(nanoseconds: 160_000_000) }
            lower = true
            let count = task.rows("timeline").count
            while rows < count {
                try await Task.sleep(nanoseconds: 16_000_000)
                rows += 8
            }
            try await Task.sleep(nanoseconds: 16_000_000)
        } catch { return }
        whole = true
        jump.ready()
    }

    private var bar: some View {
        let id = task.selfID
        return HStack(spacing: 0) {
            Txt(tr("タスクの詳細"), bold: true, lines: 1).wide().accessibilityAddTraits(.isHeader)
            Btn(icon: "link", size: .s, tip: tr("リンクをコピー")) { m.copy(task.text("url")) }.ticking()
            Btn(icon: "bookmark", size: .s, tip: tr("完了チケット")) { m.tickets(id) }
            Btn(icon: "ellipsis", size: .s, tip: tr("メニュー"), tag: "detail-menu", place: { rect in
                m.menuOf(rect, "sheet", ["id": id], .topRight, more: [
                    Choice(tr("タブで出す"), "panels-top-left") {
                        m.addWindow(window.place)
                        m.window.task = id
                    },
                    Choice(tr("一覧に戻す"), "list-todo") { window.task = "" },
                ])
            })
            Btn(icon: "x", size: .s, tip: tr("閉じる"), tag: "detail-close") { window.task = "" }
        }
        .padding(.leading, Capped.words(BAR)).padding(.trailing, Capped.cells)
        .frame(height: BAR)
        .background(Touch { _ in })
        .pane(BAR / 2, thick: .menu, inset: false)
        .padding(.horizontal, 6).padding(.bottom, 6)
        .snug()
    }

    private var page: some View {
        let crew = line(task.rows("mentions"))
        return VStack(alignment: .leading, spacing: s(4)) {
            VStack(alignment: .leading, spacing: s(1.5)) {
                TitleRow(m: m, task: task)
                Links(m: m, task: task)
            }
            Hand(m: m, window: window, task: task)
            Made(m: m, task: task)
            Description(m: m, window: window, task: task).equatable()
            Card(gap: s(3)) { ForEach(task.rows("props"), id: \.name) { Prop(m: m, window: window, id: task.selfID, title: task.text("title"), tracked: task.text("tracked"), prop: $0, mark: Same($0)).equatable() } }
            Actions(m: m, task: task)
            Pinned(m: m, window: window, task: task, crew: crew)
            Reports(m: m, window: window, task: task, crew: crew)
            if lower { more(crew) }
        }
        .wide()
    }

    @ViewBuilder private func more(_ crew: String) -> some View {
        Comments(m: m, window: window, task: task, crew: crew, limit: whole ? nil : rows)
        ForEach(task.rows("plugins"), id: \.selfID) { PluginCard(m: m, task: task, plugin: $0) }
        Subtasks(m: m, window: window, task: task)
        Attachments(m: m, task: task)
        if whole {
            Card {
                Section(tr("削除"))
                Btn(tr("このタスクを削除"), fill: .dangerFramed, size: .s) {
                    m.deleteTasks([task.selfID], shared: task.rows("props").contains { !$0.rows("linked").isEmpty })
                }
            }
        }
        Color.clear.frame(height: s(8))
    }
}

extension Sheeting: Equatable {
    nonisolated static func == (a: Sheeting, b: Sheeting) -> Bool { a.mark == b.mark }
}

struct Section: View {
    let name: String
    init(_ name: String) { self.name = name }
    var body: some View { Txt(name, size: Size.BASE, bold: true, lines: 1).accessibilityAddTraits(.isHeader) }
}

private struct TitleRow: View {
    @ObservedObject var m: Mobile
    let task: Record
    @State private var text: String?
    @State private var focus = Focus()
    @State private var fresh = false
    @State private var begun = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack(alignment: .topLeading) {
            if let text {
                Entry(
                    text, tip: tr("タイトル"), tag: "title-input", focus: focus, all: fresh, most: 8, size: Size.XL, bold: true, leave: done, change: type
                )
                .onAppear { focus.request() }
            } else { shown }
        }
        .onAppear(perform: begin)
        .onChange(of: m.naming) { _ in begin() }
    }

    private var shown: some View {
        HStack(spacing: s(2)) {
            Txt(task.text("title"), size: Size.XL, bold: true)
            if task.flag("readonly") { Icon("lock", size: u(14), tint: C.mutedText) }
        }
        .padding(.horizontal, s(2) + 1).padding(.vertical, s(1) + 1)
        .press("detail-title", active: C.accent.opacity(0.4), corner: Round.md) {
            begun = task.text("title")
            text = begun
        }
        .offset(x: -u(8))
    }

    private func begin() {
        guard m.naming == task.selfID, text == nil else { return }
        fresh = true
        begun = task.text("title")
        text = begun
    }

    private func type(_ next: String) {
        guard next.contains("\n") else {
            text = next
            return
        }
        let was = text ?? ""
        if next.filter({ $0 != "\n" }) == was { focus.leave() } else { text = next.replacingOccurrences(of: "\n", with: " ") }
    }

    private func done() {
        guard let now = text?.trimmingCharacters(in: .whitespacesAndNewlines) else { return }
        text = nil
        fresh = false
        if m.naming == task.selfID { m.naming = "" }
        if !now.isEmpty && now != begun && now != task.text("title") { m.act("title", ["id": task.selfID, "text": now]) }
    }
}

private struct Links: View {
    @ObservedObject var m: Mobile
    let task: Record
    @State private var adding: String?
    @State private var focus = Focus()

    var body: some View {
        let id = task.selfID
        Wrap(gap: s(1.5)) {
            ForEach(task.rows("urls"), id: \.linkKey) { link in
                let url = link.text("url")
                LinkChip(
                    icon: link.text("icon"), label: link.text("label"), tip: tr("URL を外す"), hold: { m.copy(url) },
                    open: { m.browse(url) }, remove: { m.act("remove_url", ["id": id, "text": url]) }
                )
            }
            ForEach(task.rows("artifacts"), id: \.selfID) { artifact in
                let key = artifact.selfID
                let name = artifact.text("title")
                LinkChip(
                    icon: "panels-top-left", label: name, tip: tr("アーティファクトを削除"), hold: nil, open: { m.go(["go": "artifact", "id": key]) },
                    remove: {
                        m.layers.confirm(tr("アーティファクトを削除"), tr("「{name}」を削除します。元に戻せません。", ["name": name]), tr("削除する")) { m.act("delete_artifact", ["id": key]) }
                    }
                )
            }
            if let adding {
                Entry(
                    adding, hint: "https://", tip: "URL", tag: "url-input", small: true, focus: focus, kind: .URL, leave: save, done: save
                ) { self.adding = $0 }
                .frame(width: u(260))
                .onAppear { focus.request() }
            } else {
                Btn(icon: "link", fill: .ghost, size: .xs, tip: tr("URL を追加")) { adding = "" }
            }
        }
    }

    private func save() {
        guard let text = adding?.trimmingCharacters(in: .whitespacesAndNewlines) else { return }
        adding = nil
        if !text.isEmpty { m.act("add_url", ["id": task.selfID, "text": text]) }
    }
}

private extension Dictionary where Key == String, Value == Any {
    var linkKey: String { text("url") }
}

private struct LinkChip: View {
    let icon: String
    let label: String
    let tip: String
    let hold: (() -> Void)?
    let open: () -> Void
    let remove: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Limit(max: 400) {
            HStack(spacing: s(1)) {
                Icon(icon, size: rem(0.875))
                Txt(label, lines: 1)
                RemoveX(tip, tag: "unlink:\(label)", run: remove)
            }
            .padding(EdgeInsets(top: s(0.5) + 1, leading: s(2) + 1, bottom: s(0.5) + 1, trailing: s(0.5) + 1))
            .press("link:\(label)", active: C.accent, corner: Round.md, more: tr("コピー"), hold: hold.map { hold in { _ in hold() } }, run: open)
            .overlay(Frame(color: C.border, corner: Round.md))
        }
    }
}

private struct Hand: View {
    @ObservedObject var m: Mobile
    let window: Window
    let task: Record
    @State private var open = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = task.selfID
        let state = m.handed(id)
        let kind = state.text("kind")
        let why = state.text("why")
        if kind == "arrange" && state.flag("busy") {
            HStack(spacing: s(2)) {
                Spinner(rem(0.875))
                Shimmer(tr("AI が整えています"))
            }
        }
        if !why.isEmpty {
            HStack(spacing: s(2)) {
                Icon("bot", size: rem(0.875), tint: C.mutedText)
                Quiet(why, size: Size.SM)
                Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: kind == "track" ? tr("もう一度更新する") : tr("もう一度整える"), tag: "arrange-again") { m.hand(kind, id) }
                if !m.mirrored { Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "arrange-close") { m.arranging[id] = nil } }
            }
        }
        HStack(spacing: s(1)) {
            Btn(icon: "bot", fill: .ghost, size: .xs, tip: tr("このタスクについて AI と話す")) { m.askAbout(task) }
            Btn(icon: "terminal", fill: .ghost, size: .xs, tip: tr("このタスクでターミナルを開く"), tag: "task-terminal") {
                window.terminal.open(id, task.text("title"))
                window.go(Place("terminal"))
            }
            let runs = task.rows("runs")
            if !runs.isEmpty {
                Btn(tr("AI の記録 {n}", ["n": runs.count]), open ? "chevron-down" : "chevron-right", fill: .ghost, size: .xs, tag: "ai-log") { withAnimation(quint(0.2)) { open.toggle() } }
            }
        }
        if open { VStack(alignment: .leading, spacing: 0) { ForEach(task.rows("runs"), id: \.selfID) { Run(m: m, row: $0, small: false) } }.transition(.opacity) }
    }
}

private struct Made: View {
    @ObservedObject var m: Mobile
    let task: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let made = task.rows("made")
        Wrap(gap: s(3)) {
            StatusBadge(task.obj("status"))
            Btn(tr("変更履歴"), "rotate-ccw-clock", size: .s) { m.history(task.selfID) }
            Quiet(task.obj("workspace").text("name"), size: Size.SM, lines: 1)
            if !task.isNull("synced") {
                HStack(spacing: s(1)) {
                    Icon("refresh-cw", size: rem(0.75), tint: C.mutedText)
                    Quiet(task.text("synced"), size: Size.SM, lines: 1)
                }
            }
            Wrap(gap: s(3), gapY: s(1)) { ForEach(Array(made.indices), id: \.self) { line(made[$0]) } }
        }
    }

    private func line(_ made: Record) -> some View {
        HStack(spacing: s(1.5)) {
            if let who = made.maybe("who") {
                Speaker(who, who.isNull("initial") ? u(24) : s(6)).ink(C.mutedText)
                Txt(who.text("name"), bold: true, lines: 1)
                if !who.isNull("badge") { Badge(who.text("badge")) }
            }
            Quiet(made.text("text"), size: Size.SM)
        }
    }
}

struct Badge: View {
    let text: String
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        Quiet(text, lines: 1).padding(.horizontal, s(1.5) + 1).padding(.vertical, 1)
            .background(Capsule(style: .circular).fill(C.secondary))
            .overlay(Capsule(style: .circular).strokeBorder(C.border, lineWidth: 1))
            .fixedSize()
            .allowsHitTesting(false)
    }
}

struct Mark: View {
    static var roomy: Bool { Look.wide >= 448 }

    let badged: Badged
    let named: Bool
    @Environment(\.look) private var look

    init(_ badged: Badged, named: Bool = true) {
        self.badged = badged
        self.named = named
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(1)) {
            Icon(badged.icon, size: rem(0.75), tint: .white)
            if named { Txt(badged.name, size: Size.XS, color: .white, lines: 1, leading: 1) }
        }
        .padding(.horizontal, s(named ? 1 : 0.5) + 1).padding(.vertical, s(0.5) + 1)
        .background(RoundedRectangle(cornerRadius: rem(0.25)).fill(hue(badged.tint, C.mutedText)))
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: badged.name))
        .allowsHitTesting(false)
    }
}

private struct Prop: View {
    let m: Mobile
    let window: Window
    let id: String
    let title: String
    let tracked: String
    let prop: Record
    let mark: Same
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        #if NAVIGATION_TEST
        let _ = Drawn.count("task prop")
        #endif
        if ["people", "date", "menu", "elapsed"].contains(prop.text("kind")) && Look.wide - s(16) - u(96) < rem(9) {
            VStack(alignment: .leading, spacing: s(1)) {
                Txt(prop.text("name"), color: C.mutedText, bold: true)
                value.wide()
            }
        } else {
            HStack(alignment: .firstTextBaseline, spacing: s(2)) {
                Txt(prop.text("name"), color: C.mutedText, bold: true).frame(width: u(96), alignment: .leading).padding(.top, s(1))
                value.wide()
            }
        }
    }

    private func menu(_ rect: CGRect) { m.menuOf(rect, prop.obj("menu").text("of"), ["id": id]) }

    @ViewBuilder private var value: some View {
        let tag = "p-\(prop.selfID)"
        switch prop.text("kind") {
        case "status": Cell("p-status", menu) { StatusBadge(prop.obj("status")) }
        case "priority": Cell("p-priority", menu) { PriorityLabel(prop.obj("priority")) }
        case "people": Assignees(m: m, id: id, prop: prop)
        case "date": Cell(tag, { m.pickDate($0, id, prop.selfID, prop.text("value")) }) { told }
        case "menu":
            VStack(alignment: .leading, spacing: s(1)) {
                Select(prop.text("text"), tag: tag, tip: prop.text("name"), icon: prop.text("icon"), small: true, open: menu).spill(s(3))
                if !prop.isNull("note") { Quiet(prop.text("note")) }
            }
        case "words":
            HStack(alignment: .top, spacing: s(1)) {
                Inline(prop.text("text"), tr("未設定"), tag) { m.act("repeat_ai", ["id": id, "text": $0]) }
                if !prop.text("text").isEmpty { RemoveX(tr("AI への指示を外す"), tag: "\(tag)-remove") { m.act("repeat_ai", ["id": id, "text": ""]) } }
            }
        case "estimate": Cell("p-estimate", { m.pickEstimate($0, id, prop.text("text")) }) { told }
        default: rest
        }
    }

    @ViewBuilder private var rest: some View {
        switch prop.text("kind") {
        case "percent": Parts(m: m, id: id, prop: prop, title: title, tracked: tracked)
        case "elapsed": Spent(prop: prop, menu: menu)
        case "labels": Labels(m: m, id: id, labels: prop.strings("labels"))
        case "parent": Parent(m: m, window: window, id: id, parent: prop.maybe("parent"))
        case "places": Places(m: m, id: id, prop: prop)
        default: Txt(prop.text("text")).padding(.top, s(1))
        }
    }

    @ViewBuilder private var told: some View {
        if prop.isNull("text") { Quiet(tr("未設定"), size: Size.SM) } else { Txt(prop.text("text")) }
    }
}

extension Prop: Equatable {
    nonisolated static func == (a: Prop, b: Prop) -> Bool { a.id == b.id && a.title == b.title && a.tracked == b.tracked && a.mark == b.mark }
}

private struct Parts: View {
    @ObservedObject var m: Mobile
    let id: String
    let prop: Record
    let title: String
    let tracked: String

    var body: some View {
        let state = m.handed(id)
        let tracked = m.mirrored ? state.text("tracked") : self.tracked
        let value = prop.int("value")
        let choices = (prop["choices"] as? [Any] ?? []).compactMap { ($0 as? NSNumber)?.intValue }
        Wrap(gap: s(1.5)) {
            HStack(spacing: s(2)) {
                Percent(value, u(64))
                Txt("\(value)%", lines: 1)
            }
            .padding(.trailing, s(1))
            ForEach(choices, id: \.self) { choice in
                Chip("\(choice)%", choice == value, tag: "p-percent:\(choice)") { m.act("percent", ["id": id, "value": choice]) }
            }
            if state.flag("busy") && state.text("kind") == "track" {
                HStack(spacing: s(2)) {
                    Spinner(rem(0.875))
                    Shimmer(tr("AI がコメントから更新中"))
                }
            }
            else if !tracked.isEmpty { Btn(icon: "undo-2", fill: .ghost, size: .s, tip: tr("AI の更新（{what}）を元に戻す", ["what": tracked]), tag: "tracked-undo") {
                let question = tr("「{name}」の AI の更新（{tracked}）を元に戻しますか？", ["name": title, "tracked": tracked])
                m.layers.confirm(tr("元に戻す"), question, tr("元に戻す")) { m.hand("undo", id) }
            } }
        }
    }
}

struct Inline: View {
    private let text: String
    private let empty: String
    private let tag: String
    private let save: (String) -> Void
    @State private var now: String?
    @State private var focus = Focus()
    @Environment(\.look) private var look

    init(_ text: String, _ empty: String, _ tag: String, save: @escaping (String) -> Void) {
        self.text = text
        self.empty = empty
        self.tag = tag
        self.save = save
    }

    var body: some View {
        let _ = look
        if let now {
            Entry(now, tip: empty, tag: "\(tag)-input", focus: focus, most: 8, leave: done) { self.now = $0 }.onAppear { focus.request() }
        } else {
            ZStack(alignment: .leading) { if text.isEmpty { Quiet(empty, size: Size.SM) } else { Txt(text) } }
                .padding(.horizontal, s(2))
                .frame(minHeight: 32)
                .press(tag, active: C.accent.opacity(0.4), corner: Round.md) { now = text }
        }
    }

    private func done() {
        guard let next = now else { return }
        now = nil
        if next != text { save(next) }
    }
}

private struct Assignees: View {
    @ObservedObject var m: Mobile
    let id: String
    let prop: Record
    @State private var open = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            shown
            Unfold(open) {
                VStack(alignment: .leading, spacing: s(1)) {
                    choices
                    Btn(tr("担当者を登録"), "user-plus", fill: .ghost, size: .s, place: { m.menuOf($0, "other_people", ["id": id]) })
                }
                .padding(.top, s(1))
            }
        }
    }

    private var shown: some View {
        let people = prop.rows("people")
        return VStack(alignment: .leading, spacing: s(1.5)) {
            if people.isEmpty { Quiet(tr("未割り当て"), size: Size.SM) }
            ForEach(people, id: \.selfID) { row($0) }
        }
        .wide()
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .press("p-people", base: open ? C.accent.opacity(0.4) : .clear, active: C.accent.opacity(0.4), corner: Round.md, state: .folds(open)) { withAnimation(quint(0.2)) { open.toggle() } }
        .bleed(u(8))
    }

    private func row(_ person: Record) -> some View {
        let name = person.text("name")
        let done = person.flag("done")
        return HStack(spacing: s(2)) {
            Dot(done, done ? tr("{name} さんの分を未完了に戻す", ["name": name]) : tr("{name} さんの分を完了にする", ["name": name]), "p-done:\(name)") {
                m.act("share", ["id": id, "person": person.selfID])
            }
            Avatar(person)
            Txt(name, lines: 1)
            if person.has("roles") {
                Txt(person.text("roles"), size: Size.XS, color: C.mutedText, bold: true, lines: 1)
                    .padding(.horizontal, s(1.5)).padding(.vertical, s(0.5))
                    .panel(C.muted, C.border, 4)
            }
        }
    }

    private var choices: some View {
        let rows = prop.rows("choices")
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.indices), id: \.self) { at in
                VStack(alignment: .leading, spacing: 0) {
                    if at > 0 { Rule() }
                    choice(rows[at])
                    if rows[at].has("roles") { roles(rows[at]) }
                }
            }
        }
        .wide()
        .panel(C.raised, C.border, Round.md)
    }

    private func choice(_ person: Record) -> some View {
        let key = person.selfID
        return HStack(spacing: s(2)) {
            Tick(person.flag("on"), s(5))
            Avatar(person)
            Name(m, key, person.text("name")) { m.act("rename_person", ["id": key, "text": $0]) }.wide()
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(2))
        .press("p-as:\(person.text("name"))", active: C.accent) { m.act("person", ["id": id, "person": key]) }
    }

    private func roles(_ person: Record) -> some View {
        Wrap(gap: s(1.5)) {
            ForEach(person.rows("roles"), id: \.code) { role in
                RoleChip(role: role, tag: "p-role:\(person.text("name")):\(role.code)") {
                    m.act("role", ["id": id, "person": person.selfID, "role": role.code])
                }
            }
        }
        .padding(EdgeInsets(top: s(0.5), leading: s(10), bottom: s(2), trailing: s(3)))
    }
}

private extension Dictionary where Key == String, Value == Any {
    var code: String { text("code") }
}

private struct RoleChip: View {
    let role: Record
    let tag: String
    let run: () -> Void
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    var body: some View {
        let _ = look
        let lit = role.flag("on")
        let color = lit ? C.primaryText : ink ?? C.foreground
        HStack(spacing: s(1)) {
            Txt(role.text("code"), size: Size.XS, color: color, bold: true)
            Txt(role.text("label"), size: Size.XS, color: color, lines: 1)
        }
        .padding(.horizontal, s(2) + 1).padding(.vertical, s(1) + 1)
        .press(tag, base: lit ? C.primaryFill : C.raised, active: lit ? C.primaryPressed : C.accent, corner: Round.md, on: lit, run: run)
        .overlay(Frame(color: lit ? C.primary : C.border, corner: Round.md))
    }
}

private struct Spent: View {
    let prop: Record
    let menu: (CGRect) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(1)) {
            HStack(spacing: s(2)) {
                Wrap(gap: s(2), gapY: 0) { words }.ink(C.secondaryText).environment(\.leading, 1.25)
                Icon("chevron-down", size: rem(0.875), tint: C.mutedText)
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(0.5))
            .frame(minHeight: rem(1.5))
            .press("p-elapsed", active: C.pressed, corner: Round.md, at: menu)
            if let meter = prop.maybe("meter") { bar(meter) }
            if !prop.isNull("pr") { Quiet(prop.text("pr")).padding(.horizontal, s(2)) }
        }
    }

    @ViewBuilder private var words: some View {
        if prop.flag("running") { Icon("timer", size: rem(0.875), tint: C.mutedText) }
        Txt(prop.text("text"), color: prop.flag("over") ? C.danger : nil, lines: 1)
        if let diff = prop.maybe("diff") {
            let over = diff.flag("over")
            Txt(diff.text("text"), size: Size.XS, color: over ? C.danger : C.mutedText, lines: 1).padding(.horizontal, s(1.5))
                .background(over ? C.danger.opacity(0.12) : C.secondary)
                .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
        }
        if prop.has("span") { Quiet(prop.text("span")) }
    }

    private func bar(_ meter: Record) -> some View {
        let spent = meter.num("spent")
        let estimate = max(1, meter.num("estimate"))
        let whole = max(spent, estimate)
        return GeometryReader { room in
            HStack(spacing: 0) {
                Rectangle().fill(C.success).frame(width: room.size.width * CGFloat(min(spent, estimate) / whole))
                Rectangle().fill(C.danger).frame(width: room.size.width * CGFloat(max(0, spent - estimate) / whole))
                Spacer(minLength: 0)
            }
        }
        .frame(maxWidth: u(260))
        .frame(height: u(6))
        .background(C.muted)
        .clipShape(Capsule(style: .circular))
        .padding(.horizontal, s(2))
        .allowsHitTesting(false)
    }
}

private struct Labels: View {
    @ObservedObject var m: Mobile
    let id: String
    let labels: [String]
    @State private var text = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Wrap(gap: s(1.5)) {
            ForEach(labels, id: \.self) { label in
                HStack(spacing: s(0.5)) {
                    Txt(label, color: C.secondaryText, lines: 1)
                    RemoveX(tr("「{name}」を外す", ["name": label]), tag: "unlabel:\(label)") { m.act("remove_label", ["id": id, "text": label]) }
                }
                .padding(EdgeInsets(top: s(0.5), leading: s(2.5), bottom: s(0.5), trailing: s(0.5)))
                .background(Capsule(style: .circular).fill(C.secondary))
            }
            Entry(text, hint: tr("ラベルを追加"), tag: "label-input", small: true, done: add) { text = $0 }.frame(width: u(168))
        }
    }

    private func add() {
        let next = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !next.isEmpty else { return }
        m.act("add_label", ["id": id, "text": next])
        text = ""
    }
}

private struct Parent: View {
    let m: Mobile
    let window: Window
    let id: String
    let parent: Record?

    var body: some View {
        if let parent {
            HStack(spacing: s(2)) {
                Txt(parent.text("title"), lines: 1)
                Btn(tr("開く"), size: .xs, tag: "parent-open") { window.task = parent.selfID }
                Btn(tr("外す"), fill: .ghost, size: .xs, tag: "parent-drop") { m.act("parent", ["id": id, "parent": nil]) }
            }
        } else { Quiet(tr("なし"), size: Size.SM) }
    }
}

private struct Places: View {
    @ObservedObject var m: Mobile
    let id: String
    let prop: Record

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            HStack(alignment: .firstTextBaseline, spacing: s(2)) {
                Txt(prop.obj("home").text("name"), lines: 1)
                Btn(tr("移動"), size: .xs, tag: "move") { m.moveTasks([id]) }
            }
            ForEach(prop.rows("linked"), id: \.selfID) { place in
                HStack(alignment: .firstTextBaseline, spacing: s(2)) {
                    Txt(place.text("name"), lines: 1)
                    Btn(tr("外す"), fill: .ghost, size: .xs, tag: "unlink:\(place.text("name"))") { m.act("unlink", ["id": id, "workspace": place.selfID]) }
                }
            }
            if prop.flag("linkable") { Btn(tr("ほかのワークスペースと同期"), fill: .ghost, size: .xs) { m.linkTask(id) } }
        }
    }
}

struct StateBtn: View {
    private let name: String
    private let state: Record
    private let size: Big
    private let enabled: Bool
    private let run: () -> Void

    init(_ name: String, _ state: Record, _ size: Big = .m, enabled: Bool = true, run: @escaping () -> Void) {
        self.name = name
        self.state = state
        self.size = size
        self.enabled = enabled
        self.run = run
    }

    var body: some View {
        Btn(name, state.text("icon"), fill: state.selfID == "completed" ? .success : .framed, size: size, enabled: enabled, run: run)
    }
}

private struct Actions: View {
    @ObservedObject var m: Mobile
    let task: Record

    var body: some View {
        let id = task.selfID
        VStack(alignment: .leading, spacing: s(2)) {
            Wrap {
                ForEach(task.rows("actions"), id: \.name) { action in
                    StateBtn(action.text("name"), action.obj("look")) { m.act(action.obj("act")) { _ in m.arrange(id, comment: true) } }
                }
            }
            if !task.isNull("note") { Quiet(task.text("note")) }
        }
    }
}

private struct Pinned: View {
    let m: Mobile
    let window: Window
    let task: Record
    let crew: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let pinned = task.rows("pinned")
        if !pinned.isEmpty {
            VStack(alignment: .leading, spacing: s(1)) {
                Quiet(tr("ピン留め"))
                ForEach(pinned, id: \.selfID) { Bubble(m, window, task, $0, crew, wide: true).equatable() }
            }
            .wide()
            .padding(s(2))
            .pane()
        }
    }
}

private struct Reports: View {
    let m: Mobile
    let window: Window
    let task: Record
    let crew: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let reports = task.rows("reports")
        if !reports.isEmpty || task.flag("reportEmpty") {
            VStack(alignment: .leading, spacing: s(1)) {
                Quiet(tr("完了報告"))
                ForEach(reports, id: \.selfID) { Bubble(m, window, task, $0, crew, wide: true).equatable() }
                if reports.isEmpty {
                    Txt(tr("完了報告はまだありません"))
                    Btn(tr("完了報告を書く"), "pen", size: .s) { window.compose(task.selfID, Compose("report")) }
                }
            }
            .wide()
            .padding(s(2) + 1)
            .overlay(Frame(color: C.border, corner: Round.md))
        }
    }
}

private extension AnyTransition {
    static var swap: AnyTransition { .asymmetric(insertion: .opacity, removal: .identity) }
}

private struct Description: View {
    let m: Mobile
    let window: Window
    let task: Record
    let mark: Same
    @State private var open: Bool
    @State private var written: String?
    @State private var focus = Focus()
    @State private var picked = Picked()
    @Environment(\.look) private var look

    init(m: Mobile, window: Window, task: Record) {
        self.m = m
        self.window = window
        self.task = task
        mark = Same(task.selfID, task.text("description"), task.rows("prose"), task.rows("mentions"), task.flag("readonly"))
        _open = State(initialValue: !m.drafts["description:\(task.selfID)"].isEmpty)
    }

    private var key: String { "description:\(task.selfID)" }

    var body: some View {
        let _ = look
        Card {
            Section(tr("説明"))
            if open { VStack(alignment: .leading, spacing: s(2)) { editor }.transition(.swap) } else if task.text("description").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Quiet(tr("説明を追加…"), size: Size.SM).padding(.vertical, s(1)).wide()
                    .press("description", active: C.accent.opacity(0.4), corner: Round.md, run: edit)
                    .transition(.swap)
            } else {
                VStack(alignment: .leading, spacing: s(2)) {
                    Prose(m, task.rows("prose")).environment(\.selects, true).environment(\.picked, picked)
                    HStack(spacing: s(1)) {
                        Btn(tr("編集"), fill: .ghost, size: .xs, tag: "description", run: edit)
                        if !task.flag("readonly") { Btn(tr("選択範囲にコメント"), fill: .ghost, size: .xs, tag: "description-quote", run: quote) }
                    }
                }
                .transition(.swap)
            }
        }
    }

    private func edit() { withAnimation(quint(0.2)) { open = true } }

    private func quote() {
        let text = picked.text
        if text.isEmpty { m.fail(tr("説明の文章を選択してください。")) } else { window.compose(task.selfID, Compose(quote: text)) }
    }

    @ViewBuilder private var editor: some View {
        Composer(m, key, task.rows("mentions"), task.selfID, hint: tr("説明を追加…"), focus: focus, start: task.text("description"), lines: 8, written: { written = $0 })
            .onAppear { focus.request() }
        HStack(spacing: s(2)) {
            Btn(tr("保存"), fill: .primary, size: .s, tag: "description-save", run: save)
            Btn(tr("キャンセル"), size: .s, tag: "description-cancel", run: close)
        }
    }

    private func save() {
        let kept = m.drafts[key]
        let text = written ?? (kept.isEmpty ? task.text("description") : kept)
        m.act("description", ["id": task.selfID, "text": text]) { _ in close() }
    }

    private func close() {
        m.drafts[key] = ""
        written = nil
        withAnimation(quint(0.2)) { open = false }
    }
}

extension Description: Equatable {
    nonisolated static func == (a: Description, b: Description) -> Bool { a.mark == b.mark }
}

private struct PluginCard: View {
    @ObservedObject var m: Mobile
    let task: Record
    let plugin: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Card {
            HStack(spacing: s(2)) {
                Icon("puzzle", size: rem(0.875), tint: C.mutedText)
                Section(plugin.text("name"))
            }
            PluginFields(m: m, id: task.selfID, plugin: plugin)
        }
    }
}

private struct Subtasks: View {
    let m: Mobile
    let window: Window
    let task: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let list = task.obj("subtasks")
        Card {
            HStack(spacing: s(1)) {
                Section(tr("サブタスク"))
                Quiet(list.text("text"), lines: 1)
            }
            ForEach(list.rows("rows"), id: \.selfID) { line($0) }
            SubtaskEntry(m: m, drafts: m.drafts, id: task.selfID)
        }
    }

    private func line(_ sub: Record) -> some View {
        let closed = sub.flag("closed")
        return HStack(spacing: s(2)) {
            StatusBadge(sub.obj("status"))
            Txt(sub.text("title"), color: closed ? C.mutedText : nil, strike: closed, lines: 1).wide()
        }
        .padding(.vertical, s(0.5))
        .press("subtask:\(sub.selfID)", corner: Round.md) { window.task = sub.selfID }
    }
}

private struct SubtaskEntry: View {
    let m: Mobile
    @ObservedObject var drafts: Drafts
    let id: String

    private var key: String { "subtask:\(id)" }

    var body: some View {
        Entry(drafts[key], hint: tr("サブタスクを追加…"), tag: "subtask-input", small: true, done: add) { drafts[key] = $0 }
    }

    private func add() {
        let text = drafts[key].trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        drafts[key] = ""
        m.act("subtask", ["id": id, "text": text])
    }
}

private struct Attachments: View {
    @ObservedObject var m: Mobile
    let task: Record

    var body: some View {
        let id = task.selfID
        Card {
            Ends {
                HStack(spacing: s(2)) {
                    Section(tr("添付"))
                    Quiet(task.text("filesText"), lines: 1).wide()
                }
            } tail: {
                Btn(tr("ファイルを追加"), size: .s) { Picker.files(m, many: true) { urls in m.attach(urls, id) } }
            }
            ForEach(task.rows("files"), id: \.selfID) { file in
                let name = file.text("name")
                let key = file.selfID
                if file.flag("image") { Picture(m, ["file": key, "alt": name]) }
                HStack(spacing: s(1)) {
                    Txt(name, lines: 1).wide()
                    Quiet(file.text("size"), lines: 1)
                    Btn(tr("開く"), fill: .ghost, size: .xs, tag: "file-open:\(name)") { m.openFile(key, name) }
                    Btn(tr("保存"), fill: .ghost, size: .xs, tag: "file-save:\(name)") { m.export(name, native("copy_file", ["id": key])) }
                    Btn(tr("削除"), fill: .ghost, size: .xs, tag: "file-delete:\(name)") { m.detach(key, id) }
                }
            }
        }
    }
}

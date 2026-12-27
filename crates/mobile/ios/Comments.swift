import SwiftUI

struct Compose: Hashable {
    var mode = "comment"
    var thread = ""
    var quote = ""

    init(_ mode: String = "comment", _ thread: String = "", quote: String = "") {
        self.mode = mode
        self.thread = thread
        self.quote = quote
    }

    var plain: Bool { mode == "comment" && quote.isEmpty }

    func key(_ task: String) -> String { mode == "reply" ? "reply:\(thread)" : "\(mode):\(task)" }
}

@MainActor final class Jump {
    var reader: ScrollViewProxy?
    private var target = ""
    private var whole = false

    func to(_ next: String) {
        target = next
        if whole { go() }
    }

    func ready() {
        whole = true
        go()
    }

    private func go() {
        guard !target.isEmpty else { return }
        let aim = target
        target = ""
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
            withAnimation(quint(0.2)) { self?.reader?.scrollTo(aim, anchor: aim == "compose" ? .bottom : .center) }
        }
    }
}

private struct JumpKey: EnvironmentKey { static let defaultValue: Jump? = nil }

extension EnvironmentValues {
    var jump: Jump? {
        get { self[JumpKey.self] }
        set { self[JumpKey.self] = newValue }
    }
}

struct Comments: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let task: Record
    let crew: String
    let limit: Int?

    var body: some View {
        let id = task.selfID
        let all = task.rows("timeline")
        let rows = Array(all.prefix(limit ?? all.count))
        Card {
            HStack(spacing: s(1)) {
                Section(tr("コメント"))
                Quiet(task.text("commentsText"), lines: 1)
            }
            ForEach(Array(rows.indices), id: \.self) { at in line(id, rows[at]) }
            ForEach(limit == nil ? m.answering(id) : [], id: \.selfID) { bot in
                HStack(alignment: .top, spacing: s(2)) {
                    Face(bot.merged(["main": false]), u(24), busy: true)
                    VStack(alignment: .leading, spacing: s(1)) {
                        HStack(spacing: s(1)) {
                            Txt(bot.text("name"), lines: 1)
                            if bot.flag("main") { MainStar() }
                        }
                        Shimmer(tr("答えを書いています"))
                            .padding(.horizontal, s(3)).padding(.vertical, s(2))
                            .background(C.foreground.opacity(0.08))
                            .clipShape(Corners(u(4), u(14), u(14), u(14)))
                    }
                }
            }
            if m.edits && limit == nil { ComposeBox(m: m, window: window, task: task) }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("comments")
    }

    @ViewBuilder private func line(_ id: String, _ row: Record) -> some View {
        switch row.text("kind") {
        case "event": EventRow(m: m, id: id, row: row, mark: Same(row)).equatable()
        case "thread": ThreadBox(m: m, window: window, task: task, row: row, crew: crew, sought: window.comment).equatable().id("\(row.selfID).\(row.flag("resolved"))")
        default: Bubble(m, window, task, row, crew, sought: window.comment).equatable()
        }
    }
}

private struct EventRow: View {
    let m: Mobile
    let id: String
    let row: Record
    let mark: Same
    @Environment(\.look) private var look

    private var lead: String {
        guard let who = row.maybe("who") else { return "" }
        if who.flag("main") { return tr("{name}が", ["name": ""]) }
        return row.flag("san") ? tr("{name} さんが", ["name": who.text("name")]) : tr("{name}が", ["name": who.text("name")])
    }

    var body: some View {
        let _ = look
        #if NAVIGATION_TEST
        let _ = Drawn.count("comment")
        #endif
        let who = row.maybe("who")
        HStack(alignment: .top, spacing: s(2)) {
            Icon(row.text("icon"), size: rem(0.75), tint: C.mutedText).frame(width: s(6), height: s(6))
                .background(Circle().fill(C.muted))
                .overlay(Circle().strokeBorder(C.border, lineWidth: 1).allowsHitTesting(false))
            Wrap(gap: s(1.5), gapY: 0) {
                if let who, who.flag("main") {
                    Txt(who.text("name"), bold: true, lines: 1)
                    MainStar()
                }
                Remark(lead: lead, text: row.text("text"))
                if let who, !who.isNull("badge") { Badge(who.text("badge")) }
                Quiet(row.text("time"), lines: 1)
                if row.flag("history") { Btn(tr("変更履歴"), fill: .ghost, size: .xs) { m.history(id) } }
            }
            .wide()
        }
    }
}

extension EventRow: Equatable {
    nonisolated static func == (a: EventRow, b: EventRow) -> Bool { a.id == b.id && a.mark == b.mark }
}

private struct Remark: View {
    let lead: String
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let font = Look.face(letters(Size.SM))
        let gap = max(0, letters(Size.SM) * 1.618 - font.lineHeight)
        let first = Text(verbatim: lead).font(Font(Look.face(letters(Size.SM), bold: true) as CTFont)).foregroundColor(C.foreground)
        let rest = Text(verbatim: text).font(Font(font as CTFont)).foregroundColor(C.mutedText)
        (first + rest)
            .lineSpacing(gap)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.vertical, gap / 2)
            .allowsHitTesting(false)
    }
}

private struct ThreadBox: View {
    let m: Mobile
    let window: Window
    let task: Record
    let row: Record
    let crew: String
    let sought: String
    let mark: Same
    @State private var open: Bool
    @Environment(\.look) private var look

    init(m: Mobile, window: Window, task: Record, row: Record, crew: String, sought: String) {
        self.m = m
        self.window = window
        self.task = task
        self.row = row
        self.crew = crew
        self.sought = ([row.obj("comment")] + row.rows("replies")).contains { $0.selfID == sought } ? sought : ""
        mark = Same(task.selfID, row)
        _open = State(initialValue: !row.flag("resolved"))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            head
            Unfold(open) { VStack(alignment: .leading, spacing: s(1)) { inside }.padding(.top, s(1)) }
        }
        .task(id: sought) { if !sought.isEmpty { open = true } }
        .wide()
        .padding(s(2) + 1)
        .overlay(Frame(color: C.border, corner: Round.md))
    }

    private var head: some View {
        let resolved = row.flag("resolved")
        let id = row.selfID
        return HStack(spacing: s(1)) {
            Quiet((resolved ? tr("レビュー（解決済み）") : tr("レビュー", of: "comment")) + (open ? "" : "　" + row.text("first")), lines: 1).wide()
            if resolved { Btn(open ? tr("折りたたむ") : tr("開く"), fill: .ghost, size: .xs, tag: "thread-fold:\(id)") { withAnimation(quint(0.2)) { open.toggle() } } }
            Btn(resolved ? tr("再開する") : tr("解決済みにする"), fill: .ghost, size: .xs, tag: "resolve:\(id)") {
                m.act("resolve_comment", ["id": id, "on": !resolved])
            }
        }
    }

    @ViewBuilder private var inside: some View {
        let replies = row.rows("replies")
        if let anchor = row.maybe("anchor") {
            VStack(alignment: .leading, spacing: 0) {
                Quiet(anchor.text("text"), size: Size.SM)
                if !anchor.flag("found") { Quiet(tr("（説明のこの部分は書き換えられました）")) }
            }
            .padding(.leading, s(2)).leftLine(2)
        }
        Bubble(m, window, task, row.obj("comment"), crew, sought: sought).equatable()
        if !replies.isEmpty {
            VStack(alignment: .leading, spacing: s(1)) {
                ForEach(replies, id: \.selfID) { Bubble(m, window, task, $0, crew, sought: sought).equatable() }
            }
            .padding(.leading, s(4))
        }
        Btn(tr("返信"), fill: .ghost, size: .xs, tag: "reply:\(row.selfID)") { window.compose(task.selfID, Compose("reply", row.selfID)) }
    }
}

extension ThreadBox: Equatable {
    nonisolated static func == (a: ThreadBox, b: ThreadBox) -> Bool { a.sought == b.sought && a.crew == b.crew && a.mark == b.mark }
}

struct Bubble: View {
    private let m: Mobile
    private let window: Window
    private let task: Record
    private let row: Record
    private let crew: String
    private let wide: Bool
    private let lit: Bool
    private let mark: Same
    @State private var editing: Bool
    @State private var anchor = Anchor()
    @Environment(\.look) private var look
    @Environment(\.jump) private var jump

    init(_ m: Mobile, _ window: Window, _ task: Record, _ row: Record, _ crew: String, sought: String = "", wide: Bool = false) {
        self.m = m
        self.window = window
        self.task = task
        self.row = row
        self.crew = crew
        self.wide = wide
        lit = sought == row.selfID && !wide
        mark = Same(task.selfID, row)
        _editing = State(initialValue: !m.drafts["edit:\(row.selfID)"].isEmpty)
    }

    private var id: String { row.selfID }
    private var mine: Bool { row.flag("mine") }

    var body: some View {
        let _ = look
        #if NAVIGATION_TEST
        let _ = Drawn.count("comment")
        #endif
        let grouped = row.flag("grouped")
        HStack(alignment: .top, spacing: s(2)) {
            if !mine { face }
            VStack(alignment: mine ? .trailing : .leading, spacing: s(1)) {
                if !grouped { head }
                if editing { editor } else { said }
            }
            .wide(mine ? .trailing : .leading)
            if mine { face }
        }
        .offset(y: grouped ? -4 : 0)
        .id(wide ? "copy:\(id)" : "comment:\(id)")
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("comment:\(id)")
        .task(id: lit) { if lit { jump?.to("comment:\(id)") } }
    }

    private var face: some View {
        ZStack { if !row.flag("grouped") { Speaker(row.obj("who").merged(["main": false]), u(24)) } }.frame(width: u(24), height: u(24))
    }

    private var head: some View {
        let who = row.obj("who")
        let flow = Look.big ? AnyLayout(Wrap(gap: s(2), gapY: 0)) : AnyLayout(HStackLayout(spacing: s(2)))
        return flow {
            if !mine {
                Txt(who.text("name"), lines: 1)
                if who.flag("main") { MainStar() }
            }
            if !who.isNull("badge") { Badge(who.text("badge")) }
            Quiet(row.text("time") + (row.flag("edited") ? tr("（編集済み）") : ""), lines: 1).layoutPriority(1)
        }
    }

    private var editor: some View {
        Composer(m, "edit:\(id)", task.rows("mentions"), task.selfID, start: row.text("body"), lines: 3) {
            Btn(tr("保存"), fill: .primary, size: .xs, tag: "edit-save") {
                let text = m.drafts["edit:\(id)"]
                if text.isEmpty || text == row.text("body") { close() } else { m.act("edit_comment", ["id": id, "text": text]) { _ in close() } }
            }
            Btn(tr("キャンセル"), size: .xs, tag: "edit-cancel", run: close)
        }
    }

    private func close() {
        m.drafts["edit:\(id)"] = ""
        editing = false
    }

    @ViewBuilder private var said: some View {
        let round = u(14)
        let sharp = u(4)
        let shape = Corners(mine ? round : sharp, mine ? sharp : round, round, round)
        let prose = row.rows("prose")
        if !prose.isEmpty {
            Prose(m, prose, wide: false)
                .environment(\.tapped, Tapped(tap: { tools(anchor.rect) }, hold: { tools(anchor.rect) }))
                .padding(.horizontal, s(3)).padding(.vertical, s(2)).padding(1)
                .background(Pin(anchor: anchor))
                .tap("bubble:\(id)", hold: tools, at: tools)
                .background(mine ? C.accent : C.foreground.opacity(0.08))
                .clipShape(shape)
                .overlay(shape.stroke(lit ? C.primary : .clear, lineWidth: 1).padding(0.5).allowsHitTesting(false))
        }
        ForEach(row.rows("cards"), id: \.selfID) { TaskCard(window: window, card: $0) }
        if let agent = row.maybe("agent") { Continue(m: m, row: agent, size: .s) }
    }

    private func tools(_ rect: CGRect) {
        m.layers.popup(rect, .free) { layer in
            HStack(spacing: s(0.5)) {
                tool(layer, "link", tr("リンク")) { m.copy(row.text("url"), tr("リンクをコピーしました。")) }
                tool(layer, "copy", tr("コピー")) { m.copy(row.text("body"), tr("コピーしました。")) }
                tool(layer, "pen", tr("編集")) { editing = true }
                if !row.flag("report") {
                    let pinned = row.flag("pinned")
                    tool(layer, pinned ? "pin-off" : "pin", pinned ? tr("ピン留めを外す") : tr("ピン留め")) { m.act("pin_comment", ["id": id, "on": !pinned]) }
                }
                tool(layer, "trash", tr("削除")) { m.act("delete_comment", ["id": id]) }
            }
            .padding(s(0.5))
            .background(Touch { _ in })
            .pane(Round.menu, thick: .menu)
        }
    }

    private func tool(_ layer: MenuLayer, _ icon: String, _ tip: String, _ run: @escaping () -> Void) -> some View {
        Btn(icon: icon, fill: .ghost, tip: tip) {
            m.layers.close(layer)
            run()
        }
    }
}

extension Bubble: Equatable {
    nonisolated static func == (a: Bubble, b: Bubble) -> Bool { a.lit == b.lit && a.wide == b.wide && a.crew == b.crew && a.mark == b.mark }
}

struct TaskCard: View {
    let window: Window
    let card: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let known = card.has("id")
        HStack(spacing: s(2)) {
            if known {
                StatusBadge(card.obj("status"))
                Txt(card.text("title"), bold: true, lines: 1)
                Limit(max: u(90)) { Quiet(card.text("workspace"), lines: 1) }
                Icon("arrow-right", size: rem(0.875), tint: C.mutedText)
            } else {
                Icon("link", size: rem(0.875), tint: C.mutedText)
                Quiet(card.text("title"), size: Size.SM)
            }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1.5)).padding(1)
        .press("card:\(card.selfID)", enabled: known, base: C.raised, corner: Round.md) { window.task = card.selfID }
        .overlay(Frame(color: C.border, corner: Round.md))
    }
}

private struct ComposeBox: View {
    let m: Mobile
    @ObservedObject var window: Window
    let task: Record
    @State private var focus = Focus()
    @Environment(\.look) private var look
    @Environment(\.jump) private var jump

    private var mode: Compose { window.composing(task.selfID) }

    var body: some View {
        let _ = look
        let id = task.selfID
        let mode = mode
        VStack(alignment: .leading, spacing: s(2)) {
            if !mode.plain { head(mode) }
            Composer(m, mode.key(id), task.rows("mentions"), id, hint: tr("コメントを追加"), focus: focus, lines: 5).id(mode.key(id))
                .modifier(Reporting(on: mode.mode == "report"))
            if mode.plain { ForEach(task.obj("compose").strings("notes"), id: \.self) { Quiet($0) } }
            Sends(drafts: m.drafts, key: mode.key(id)) { blank in
                SendRow(m: m, window: window, id: id, compose: task.obj("compose"), mode: mode, blank: blank, mark: Same(task.obj("compose"))).equatable()
            }
        }
        .wide()
        .id("compose")
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("compose")
        .task(id: "\(mode.mode).\(mode.thread).\(mode.quote).\(window.focused)") {
            guard window.focused == id else { return }
            window.focused = ""
            jump?.to("compose")
            focus.request()
        }
    }

    private func head(_ mode: Compose) -> some View {
        let report = mode.mode == "report"
        return HStack(spacing: s(2)) {
            Quiet(mode.quote.isEmpty ? (report ? tr("完了報告を書く") : tr("スレッドに返信します")) : tr("「{quote}」にレビューコメントを付けます", ["quote": mode.quote]), lines: 1).wide()
            Btn(tr("キャンセル"), fill: .ghost, size: .xs, tag: "compose-cancel") { window.compose(task.selfID, Compose(), focus: false) }
        }
    }

}

private struct Sends<Content: View>: View {
    @ObservedObject var drafts: Drafts
    let key: String
    @ViewBuilder let content: (Bool) -> Content

    var body: some View { content(drafts[key].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) }
}

private struct SendRow: View {
    let m: Mobile
    let window: Window
    let id: String
    let compose: Record
    let mode: Compose
    let blank: Bool
    let mark: Same
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let report = mode.mode == "report"
        let rows = compose.obj(mode.quote.isEmpty ? mode.mode : "reply").rows(blank ? "empty" : "text")
        return Wrap {
            if !report {
                Btn(mode.mode == "reply" ? tr("返信する") : tr("コメントする"), fill: .primary, size: .s, tag: "comment-send", enabled: !blank) { send(false, nil) }
            }
            if mode.plain { Btn(tr("レビューとしてコメント"), size: .s, enabled: !blank) { send(true, nil) } }
            ForEach(rows, id: \.name) { action in
                StateBtn(action.text("name"), action.obj("look"), .s, enabled: !report || !blank) { send(false, action.obj("look").selfID) }
            }
        }
    }

    private func send(_ review: Bool, _ status: String?) {
        let key = mode.key(id)
        let reply = mode.thread.isEmpty ? nil : mode.thread
        let quote = mode.quote.isEmpty ? nil : mode.quote
        m.act("comment", ["id": id, "body": m.drafts[key], "review": review, "reply": reply, "status": status, "quote": quote]) { done in
            m.drafts[key] = ""
            window.compose(id, Compose(), focus: false)
            m.said(id, done)
        }
    }
}

extension SendRow: Equatable {
    nonisolated static func == (a: SendRow, b: SendRow) -> Bool { a.id == b.id && a.mode == b.mode && a.blank == b.blank && a.mark == b.mark }
}

private struct Reporting: ViewModifier {
    let on: Bool

    func body(content: Content) -> some View {
        if on {
            content.padding(s(2)).background(C.success.opacity(0.05))
                .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
                .overlay(Frame(color: C.success.opacity(0.6), corner: Round.md, width: 2))
        } else { content }
    }
}

import SwiftUI
import UIKit
import UniformTypeIdentifiers

private var ORB: CGFloat { u(32) }
private let TEXT_FILE = 128 * 1024
private let OUTPUT: CGFloat = 220
private let LIST: CGFloat = 320

struct Orb: View {
    private let icon: String
    private let tip: String
    private let fill: Color?
    private let line: Color?
    private let tint: Color?
    private let enabled: Bool
    private let tag: String
    private let place: (CGRect) -> Void
    @Environment(\.layers) private var layers
    @Environment(\.ink) private var ink
    @Environment(\.look) private var look

    init(
        _ icon: String, _ tip: String, fill: Color? = nil, line: Color? = nil, tint: Color? = nil, enabled: Bool = true, tag: String? = nil,
        place: @escaping (CGRect) -> Void
    ) {
        self.icon = icon
        self.tip = tip
        self.fill = fill
        self.line = line
        self.tint = tint
        self.enabled = enabled
        self.tag = tag ?? tip
        self.place = place
    }

    init(
        _ icon: String, _ tip: String, fill: Color? = nil, line: Color? = nil, tint: Color? = nil, enabled: Bool = true, tag: String? = nil,
        run: @escaping () -> Void
    ) {
        self.init(icon, tip, fill: fill, line: line, tint: tint, enabled: enabled, tag: tag, place: { _ in run() })
    }

    var body: some View {
        let _ = look
        let back = fill ?? C.secondary
        Icon(icon, size: rem(1), tint: enabled ? tint ?? ink ?? C.foreground : C.faint)
            .frame(width: ORB, height: ORB)
            .press(
                tag, label: tip, enabled: enabled, base: enabled ? back : back.opacity(0.15), active: C.pressed, corner: ORB / 2,
                hold: { layers?.tip(tip, $0) }, at: place
            )
            .overlay(Circle().strokeBorder(line ?? C.border, lineWidth: 1).allowsHitTesting(false))
    }
}

struct Shimmer: View {
    private let text: String
    @Environment(\.ink) private var ink
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        let own = ink ?? C.foreground
        if Look.still { Txt(text, color: C.mutedText, lines: 1) } else {
            Txt(text, color: own.opacity(0.45), lines: 1).overlay(sweep(own).mask(Txt(text, color: own, lines: 1)))
        }
    }

    private func sweep(_ color: Color) -> some View {
        TimelineView(.animation(minimumInterval: 1 / 30, paused: false)) { time in
            let part = time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.6) / 1.6
            GeometryReader { room in
                LinearGradient(colors: [color.opacity(0), color, color.opacity(0)], startPoint: .leading, endPoint: .trailing)
                    .frame(width: 60)
                    .offset(x: CGFloat(part) * (room.size.width + 60) - 60)
            }
        }
        .allowsHitTesting(false)
    }
}

struct Elapsed: View {
    let since: Date

    var body: some View {
        TimelineView(.periodic(from: since, by: 1)) { time in
            let seconds = max(0, Int(time.date.timeIntervalSince(since)))
            Txt(String(format: "%d:%02d", seconds / 60, seconds % 60), size: Size.XS, color: C.mutedText, mono: true, lines: 1)
        }
    }
}

struct BotPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let place: Place

    var body: some View {
        if let bot = m.bot(place.id) { BotRoom(m: m, window: window, talk: m.talk(bot.selfID, window), place: place, bot: bot) }
    }
}

private struct BotRoom: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @ObservedObject var talk: Talk
    let place: Place
    let bot: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            switch talk.page {
            case "settings":
                SideBar(title: "AI の設定", bot: bot) { talk.page = "" }
                SettingsPanel(m: m, page: "Ai", seat: talk.seat).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            case "runs":
                SideBar(title: "AI の実行履歴", bot: bot) { talk.page = "" }
                Runs(m: m, talk: talk).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            default:
                ChatBar(m: m, window: window, talk: talk, bot: bot)
                Conversation(m: m, talk: talk, bot: bot)
            }
        }
        .background(glass(C.background).ignoresSafeArea(edges: .bottom))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bot-page")
        .task(id: "\(talk.bot).\(m.stamp)") {
            if !place.chat.isEmpty && talk.id.isEmpty && talk.form == nil { talk.open(place.chat) } else { talk.load() }
        }
    }
}

private struct SideBar: View {
    let title: String
    let bot: Record
    let back: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Orb("arrow-left", "チャットに戻る", run: back)
            Txt(title, lines: 1).wide()
            Face(bot, u(24))
        }
        .padding(.horizontal, s(2))
        .frame(height: u(48))
        .bottomLine()
    }
}

private struct ChatBar: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @ObservedObject var talk: Talk
    let bot: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let warned = m.base.obj("jobs").flag("auto")
        ZStack {
            HStack(spacing: u(4)) {
                Orb("history", "会話の一覧") { m.layers.drawer(u(260)) { layer in Chats(m: m, window: window, layer: layer) } }
                Push()
                if warned {
                    Orb("zap", "オート実行", fill: C.warning.opacity(0.16), line: C.warning.opacity(0.4), tint: C.warning, tag: "auto") { talk.page = "settings" }
                }
                Orb("message-square-plus", "新しいチャット") { talk.open("") }
                Orb("ellipsis", "メニュー", tag: "chat-menu", place: { m.layers.menu($0, menu()) })
            }
            pill(warned ? u(136) : u(176))
        }
        .padding(.horizontal, s(2))
        .frame(height: u(48))
        .bottomLine()
    }

    private func pill(_ most: CGFloat) -> some View {
        Limit(max: most) {
            HStack(spacing: s(2)) {
                Face(bot, u(24), busy: talk.running)
                Txt(bot.text("name"), lines: 1)
                Icon("chevron-down", size: rem(0.75), tint: C.mutedText)
            }
            .padding(.leading, u(4)).padding(.trailing, u(10))
            .frame(height: ORB)
        }
        .press("bot-pill", base: C.secondary, active: C.pressed, corner: ORB / 2, at: { m.layers.menu($0, m.botMenu(window, bot)) })
        .overlay(Capsule(style: .circular).strokeBorder(C.border, lineWidth: 1).allowsHitTesting(false))
    }

    private func menu() -> [Choice] {
        [
            Choice("設定", "settings") { talk.page = "settings" },
            Choice("シェルを開く", "terminal") { window.go(Place("terminal")) },
            Choice("新しいタブで開く", "app-window") { m.addWindow(Place("bot", talk.bot, talk.id)) },
            Choice("AI の実行履歴", "list-todo") { talk.page = "runs" },
        ]
    }
}

private extension Mobile {
    func botMenu(_ window: Window, _ bot: Record) -> [Choice] {
        let own = bot.selfID
        let rows = shell.rows("bots").map { row in
            Choice(row.text("name"), "", row.selfID == own, kind: row.flag("main") ? "main" : "", face: row.with(["main": false])) {
                window.go(Place("bot", row.selfID))
            }
        }
        return rows + [
            .line,
            Choice("bot を追加", "plus") { [self] in newBot(window) },
            Choice("bot を編集", "square-pen") { [self] in settings("AiBots", own) },
        ]
    }

    func newBot(_ window: Window) {
        act("new_bot") { [self] in
            naming = $0.selfID
            window.go(Place("bot", $0.selfID))
        }
    }
}

struct Chats: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let layer: DrawerLayer
    @State private var find = ""
    @Environment(\.look) private var look

    private var own: String { window.place.kind == "bot" ? m.bot(window.place.id)?.selfID ?? "" : "" }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(1)) {
                Entry(find, hint: "検索", tip: "会話を検索", icon: "search", clear: true, bare: true) { find = $0 }
                    .padding(.leading, s(2))
                    .frame(height: s(7))
                    .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.secondary))
                Btn(icon: "plus", fill: .ghost, size: .s, tip: "bot を追加") {
                    m.layers.close(layer)
                    m.newBot(window)
                }
            }
            .padding(.horizontal, s(2)).padding(.top, s(2))
            Reading(m, screen("chats", ["q": find])) { shown in
                VStack(alignment: .leading, spacing: 0) {
                    faces(shown.rows("bots"))
                    rows(shown)
                }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chats")
    }

    private func faces(_ bots: [Record]) -> some View {
        Wrap(gap: s(1)) {
            ForEach(bots, id: \.selfID) { bot in
                let id = bot.selfID
                VStack(spacing: s(1)) {
                    Face(bot, u(40), busy: m.talks.values.contains { $0.bot == id && $0.running })
                    Txt(bot.text("name"), size: Size.XS, lines: 1)
                }
                .padding(.vertical, s(1.5))
                .frame(width: u(58))
                .press("chats-bot:\(id)", base: id == own ? C.muted : .clear, active: C.pressed, corner: Round.md, on: id == own) {
                    m.layers.close(layer)
                    window.go(Place("bot", id))
                }
            }
        }
        .padding(.horizontal, s(2)).padding(.top, s(2))
    }

    private func rows(_ shown: Record) -> some View {
        let here = own.isEmpty ? "" : m.talk(own, window).id
        return Scroll(fill: true) {
            LazyVStack(alignment: .leading, spacing: s(1)) {
                if shown.rows("rows").isEmpty {
                    Txt(shown.text("empty"), color: C.mutedText, align: .center).frame(maxWidth: .infinity).padding(.top, s(10))
                }
                ForEach(shown.rows("rows"), id: \.selfID) { row in
                    ChatRow(m: m, row: row, on: row.selfID == here) {
                        m.layers.close(layer)
                        m.openChat(row.obj("bot").selfID, row.selfID)
                    }
                }
            }
            .padding(s(2))
        }
    }
}

private struct ChatRow: View {
    @ObservedObject var m: Mobile
    let row: Record
    let on: Bool
    let open: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = row.selfID
        let busy = m.talks.values.contains { $0.id == id && $0.running }
        HStack(spacing: s(2)) {
            Face(row.obj("bot").merged(["main": false]), u(28), busy: busy, round: false)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: s(1)) {
                    Txt(row.text("title"), lines: 1, leading: 1.4).wide()
                    if busy { Spinner(rem(0.75)) } else { Quiet(row.text("time"), lines: 1).layoutPriority(1) }
                }
                Txt(row.text("preview"), size: Size.XS, color: C.mutedText, lines: 1, leading: 1.4)
            }
            .wide()
            Btn(icon: "trash", fill: .ghost, size: .xs, tip: "会話を消す", tag: "chat-delete:\(id)", enabled: !busy) { m.deleteChat(row) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: u(48))
        .press("chat:\(id)", base: on ? C.muted : .clear, active: C.pressed, corner: Round.md, on: on, run: open)
    }
}

private struct Runs: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk

    var body: some View {
        Reading(m, screen("chats", ["q": ""])) { shown in
            let rows = shown.rows("rows").filter { !$0.text("took").isEmpty }
            Scroll(fill: true) {
                LazyVStack(alignment: .leading, spacing: s(1)) {
                    if rows.isEmpty { Quiet("実行はまだありません", size: Size.SM).padding(s(2)) }
                    ForEach(rows, id: \.selfID) { run($0) }
                }
                .padding(s(2))
            }
        }
    }

    private func run(_ row: Record) -> some View {
        HStack(spacing: s(2)) {
            Icon("circle-check", size: s(4), tint: C.success)
            Txt(row.text("title"), lines: 1).wide()
            Txt(row.text("took"), size: Size.XS, color: C.mutedText, mono: true, lines: 1).layoutPriority(1)
            Quiet(row.text("time"), lines: 1).layoutPriority(1)
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: s(10))
        .press("run:\(row.selfID)", corner: Round.md) {
            talk.page = ""
            m.openChat(row.obj("bot").selfID, row.selfID)
        }
    }
}

private struct Dress {
    let fill: Color
    let text: Color
    let line: Color?

    init(_ look: Record?, _ fill: Color, _ text: Color) {
        if let look {
            self.fill = hex(look.text("fill"))
            self.text = hex(look.text("text"))
            line = look.text("border").isEmpty ? nil : hex(look.text("border"))
        } else {
            self.fill = fill
            self.text = text
            line = nil
        }
    }
}

private struct Conversation: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    @Environment(\.look) private var look

    private var halo: Halo? {
        guard let row = talk.form?.maybe("look")?.maybe("halo"), row.num("alpha") > 0 else { return nil }
        return Halo(color: hue(row.text("color"), C.background).opacity(row.num("alpha")), width: CGFloat(row.num("width")), blur: CGFloat(row.num("blur")))
    }

    var body: some View {
        let _ = look
        let scene = talk.form?.maybe("look")
        let ink = scene?.text("ink") ?? ""
        VStack(spacing: 0) {
            History(m: m, talk: talk, bot: bot)
            if !talk.fault.isEmpty { Fault(talk.fault) { talk.fault = "" } }
            if bot.flag("main") { Checked(m: m) }
            Talkbox(m: m, talk: talk, drafts: m.drafts, bot: bot)
        }
        .ink(ink.isEmpty ? nil : hex(ink))
        .environment(\.halo, halo)
        .background { if let scene { Scene(scene).ignoresSafeArea(edges: .bottom) } }
    }
}

struct Fault: View {
    private let text: String
    private let close: () -> Void
    @Environment(\.look) private var look

    init(_ text: String, close: @escaping () -> Void) {
        self.text = text
        self.close = close
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(text, color: C.dangerText).wide()
            Icon("x", size: s(3.5), tint: C.dangerText).frame(width: s(6), height: s(6))
                .press("fault-close", label: "閉じる", active: C.dangerPressed, corner: Round.md, run: close)
        }
        .padding(.leading, s(3)).padding(.trailing, s(1)).padding(.vertical, s(1))
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.danger))
        .environment(\.halo, nil)
        .padding(.horizontal, s(3)).padding(.bottom, s(2))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("fault")
    }
}

private struct Checked: View {
    @ObservedObject var m: Mobile
    @State private var open = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let why = BackgroundWork.fault(m.profile, "watch")
        if m.checking || !why.isEmpty {
            ZStack {
                if m.checking { busy } else { failed(why) }
            }
            .ink(C.foreground)
            .environment(\.halo, nil)
            .padding(.horizontal, s(3)).padding(.bottom, s(2))
        }
    }

    private var busy: some View {
        HStack(spacing: s(2)) {
            Spinner(rem(0.875))
            Quiet("定期チェック", lines: 1)
        }
        .wide()
        .padding(.horizontal, s(2))
        .frame(height: s(7))
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.muted))
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("checking")
    }

    private func failed(_ why: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                HStack(spacing: s(2)) {
                    Icon("circle-x", size: s(3.5), tint: C.danger)
                    VStack(alignment: .leading, spacing: 0) {
                        Txt("定期チェック", size: Size.XS, lines: 1)
                        Txt(why.split(separator: "\n").first.map(String.init) ?? "", size: Size.XS, color: C.danger)
                    }
                    .wide()
                    Icon(open ? "chevron-down" : "chevron-right", size: s(3.5), tint: C.mutedText)
                }
                .tap("checked-why") { open.toggle() }
                Btn(icon: "refresh-cw", fill: .ghost, size: .xs, tip: "もう一度実行", tag: "check-again") { m.check() }
                Btn(icon: "x", fill: .ghost, size: .xs, tip: "表示を消す", tag: "check-close") { m.forgive("watch") }
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            if open { Txt(why, size: Size.XS, color: C.danger).wide().padding(.horizontal, s(3)).padding(.bottom, s(2)) }
        }
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.danger.opacity(0.12)))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("checked")
    }
}

private struct History: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    @State private var wide: CGFloat = 0
    @State private var ended = true
    @Environment(\.look) private var look

    private var extra: Int { (talk.sent.isEmpty ? 0 : 1) + (talk.running ? 1 : 0) + (talk.pending == nil ? 0 : 1) }

    var body: some View {
        let _ = look
        let rows = talk.history
        ZStack(alignment: .top) {
            Color.clear.allowsHitTesting(false)
            if talk.form != nil && rows.isEmpty && extra == 0 { Scroll(fill: true) { Blank(m: m, plan: m.plan, talk: talk, bot: bot) } } else { list(rows) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .room { wide = $0 - s(6) }
    }

    private func list(_ rows: [Record]) -> some View {
        let sides = talk.form?.obj("bubbles").obj(Look.dark ? "dark" : "light")
        let mine = Dress(sides?.maybe("me"), C.primary, C.primaryText)
        let theirs = Dress(sides?.maybe("bot"), glass(C.secondary), C.foreground)
        return ScrollViewReader { reader in
            Scroll(fill: true) {
                LazyVStack(alignment: .leading, spacing: s(2)) {
                    ForEach(Array(rows.indices), id: \.self) { row(rows[$0], mine, theirs) }
                    if !talk.sent.isEmpty { Said(m: m, row: ["text": talk.sent], coat: mine, mine: true, wide: wide) }
                    if talk.running { working }
                    if let pending = talk.pending, !talk.running { Ask(talk: talk, pending: pending) }
                    Color.clear.frame(height: 1).id("end").onAppear { ended = true }.onDisappear { ended = false }
                }
                .padding(s(3))
            }
            .accessibilityIdentifier("history")
            .onAppear { jump(reader) }
            .onChange(of: "\(talk.id).\(rows.count + extra)") { _ in jump(reader) }
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in if ended { jump(reader, 0.3) } }
        }
    }

    private func jump(_ reader: ScrollViewProxy, _ wait: Double = 0.06) {
        DispatchQueue.main.async { reader.scrollTo("end", anchor: .bottom) }
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { reader.scrollTo("end", anchor: .bottom) }
    }

    @ViewBuilder private func row(_ row: Record, _ mine: Dress, _ theirs: Dress) -> some View {
        switch row.text("kind") {
        case "time": Dim(row.text("text")).padding(.top, s(2))
        case "note": Noted(text: row.text("text"))
        case "tools": Tools(talk: talk, row: row)
        case "me": Said(m: m, row: row, coat: mine, mine: true, wide: wide)
        default: Said(m: m, row: row, coat: theirs, mine: false, wide: wide)
        }
    }

    private var working: some View {
        HStack(spacing: s(3)) {
            Face(bot, u(24), busy: true)
            Shimmer(talk.sent.isEmpty ? "実行中" : "考え中")
            Elapsed(since: talk.since)
        }
        .padding(s(1))
    }
}

private struct Dim: View {
    let text: String
    @Environment(\.ink) private var ink
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        Txt(text, size: Size.XS, color: ink?.opacity(0.75) ?? C.mutedText, mono: true, align: .center).frame(maxWidth: .infinity)
    }
}

private struct Noted: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Quiet(text)
            .padding(.horizontal, s(3)).padding(.vertical, s(1))
            .panel(glass(C.background), C.border, Round.lg)
            .environment(\.halo, nil)
            .padding(.horizontal, s(4))
            .frame(maxWidth: .infinity)
    }
}

private struct Said: View {
    let m: Mobile
    let row: Record
    let coat: Dress
    let mine: Bool
    let wide: CGFloat
    @State private var anchor = Anchor()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if mine {
            Limit(max: wide > 0 ? wide * 0.85 : .infinity) { bubble }.frame(maxWidth: .infinity, alignment: .trailing)
        } else { bubble.frame(maxWidth: .infinity) }
    }

    private var bubble: some View {
        let blocks = row.rows("prose")
        let corner = u(18)
        return VStack(alignment: .leading, spacing: 0) {
            if blocks.isEmpty { Txt(row.text("text")) } else { Prose(m, blocks, color: coat.text, wide: !mine) }
        }
        .frame(maxWidth: mine ? nil : .infinity, alignment: .leading)
        .ink(coat.text)
        .environment(\.halo, nil)
        .environment(\.tapped, Tapped(tap: nil, hold: { tools(anchor.rect) }))
        .padding(.horizontal, s(4)).padding(.vertical, s(mine ? 2 : 3))
        .background(Pin(anchor: anchor))
        .tap(mine ? "said-me" : "said-bot", hold: tools, run: {})
        .panel(coat.fill, coat.line, corner)
    }

    private func tools(_ rect: CGRect) {
        let body = row.text("text")
        var items = [Choice(mine ? "発言をコピー" : "回答をコピー", "copy") { m.copy(body, "コピーしました") }]
        if !mine {
            items.append(Choice("アーティファクトを作る", "file-plus") {
                m.act("new_artifact", ["task": nil, "kind": "markdown", "body": body]) { m.window.go(Place("artifact", $0.selfID)) }
            })
        }
        m.layers.menu(rect, items)
    }
}

private struct Tools: View {
    @ObservedObject var talk: Talk
    let row: Record
    @Environment(\.look) private var look

    private var at: Int { row.int("at") }

    var body: some View {
        let _ = look
        let open = talk.opened.contains(at)
        let rows = row.strings("rows")
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Icon(open ? "chevron-down" : "chevron-right", size: s(3), tint: C.mutedText)
                Icon("wrench", size: s(3), tint: C.mutedText)
                Txt(row.text("text"), size: Size.XS, lines: 1).layoutPriority(1)
                Quiet(rows.last ?? "", lines: 1).wide()
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            .press("tools:\(at)") { if open { talk.opened.removeAll { $0 == at } } else { talk.opened.append(at) } }
            if open { inside(rows) }
        }
        .panel(C.background, C.border, Round.md)
        .rise(.low, Round.md)
        .ink(nil)
        .environment(\.halo, nil)
    }

    private func inside(_ rows: [String]) -> some View {
        let last = talk.history.last { $0.text("kind") == "tools" }?.int("at") == at
        return VStack(alignment: .leading, spacing: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                HStack(spacing: s(2)) {
                    Icon("check", size: s(3), tint: C.success)
                    Txt(rows[index], size: Size.XS)
                }
            }
            if last && !talk.output.isEmpty { Output(talk.output) }
        }
        .wide()
        .padding(.horizontal, s(2)).padding(.vertical, s(1.5))
        .topLine()
    }
}

struct Output: View {
    private let text: String
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        Limit(high: OUTPUT) { Scroll { Printed(printed(text, UIColor(C.foreground))).padding(s(2)) }.frame(maxWidth: .infinity) }
            .background(C.muted)
            .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
    }
}

private struct Ask: View {
    @ObservedObject var talk: Talk
    let pending: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            Txt(pending.text("label"))
            if !pending.text("target").isEmpty { Quiet(pending.text("target")) }
            Output(pending.text("args"))
            Wrap {
                Btn("許可", fill: .primary, size: .s) { talk.answer(true) }
                Btn("このチャットでは常に許可", size: .s) { talk.answer(true, keep: true) }
                Btn("拒否", size: .s) { talk.answer(false) }
            }
        }
        .wide()
        .padding(s(3))
        .panel(C.background, C.primary, Round.md)
        .rise(.mid, Round.md)
        .ink(nil)
        .environment(\.halo, nil)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("confirm-run")
    }
}

private struct Blank: View {
    @ObservedObject var m: Mobile
    @ObservedObject var plan: Plan
    @ObservedObject var talk: Talk
    let bot: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = bot.selfID
        VStack(spacing: s(2)) {
            Face(bot, u(56))
            Limit(max: 240) {
                Name(m, id, bot.text("name"), size: Size.BASE) { m.act("rename_bot", ["id": id, "text": $0]) }.padding(.horizontal, s(2))
            }
            .press("bot-name", corner: Round.md) { m.naming = id }
            setup(talk.served())
        }
        .frame(maxWidth: .infinity)
        .padding(.top, s(10)).padding(.horizontal, s(3))
    }

    @ViewBuilder private func setup(_ served: Served) -> some View {
        if served.config == nil {
            switch served.kind {
            case "plan": Btn("ChatGPT で続ける", "log-in", size: .s, tag: "service-setup", busy: plan.waiting) { plan.signIn() }
            case "api": Btn("API キーを設定", "settings", size: .s, tag: "service-setup") { talk.page = "settings" }
            case "local", "custom": Btn("サーバーを設定", "server", size: .s, tag: "service-setup") { talk.page = "settings" }
            default: Btn("エージェントを設定", "settings", size: .s, tag: "service-setup") { talk.page = "settings" }
            }
        }
    }
}

private struct Talkbox: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    @ObservedObject var drafts: Drafts
    let bot: Record
    @State private var field = Draft()
    @Environment(\.look) private var look

    private var now: Draft {
        let kept = drafts[talk.draft]
        return kept == field.text ? field : Draft(kept)
    }

    private var ready: Bool {
        let blank = now.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (!blank || !talk.about.isEmpty) && talk.pending == nil && talk.form != nil
    }

    private func put(_ next: Draft) {
        field = next
        drafts[talk.draft] = next.text
    }

    private func send() { if ready && !talk.running { talk.send(now.text) } }

    var body: some View {
        let _ = look
        let corner = u(21)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: s(1)) {
                if !talk.about.isEmpty { chips }
                HStack(alignment: .bottom, spacing: 0) {
                    Orb("plus", "ファイルを添付", fill: .clear, line: .clear, run: attach)
                    Field(now, hint: "\(bot.text("name")) に聞く", tag: "message", most: rows, bare: true, done: send, change: put)
                        .padding(.horizontal, s(2))
                        .frame(minHeight: ORB)
                    if talk.running { Orb("square", "停止", fill: C.background, line: C.danger.opacity(0.4), tint: C.danger) { talk.stop() } }
                    else { Orb("arrow-up", "送信", fill: C.primary, line: .clear, tint: C.primaryText, enabled: ready, run: send) }
                }
            }
            .padding(s(1))
            .panel(C.secondary, C.input, corner)
            .rise(.mid, corner)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("talkbox")
            Pills(m: m, talk: talk)
        }
        .ink(nil)
        .environment(\.halo, nil)
        .padding(.horizontal, s(3)).padding(.top, s(1)).padding(.bottom, s(3))
    }

    private var rows: Int { max(2, Int(180 / (rem(Size.SM) * 1.618))) }

    private var chips: some View {
        Wrap(gap: s(1)) {
            ForEach(talk.about, id: \.linked) { task in
                HStack(spacing: s(1)) {
                    Icon("list-todo", size: s(3))
                    Limit(max: 220) { Txt(task.text("title"), size: Size.XS, lines: 1) }
                    RemoveX("タスクを外す") { talk.about.removeAll { $0.linked == task.linked } }
                }
                .padding(.leading, s(2)).padding(.trailing, s(0.5))
                .frame(height: s(6))
                .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.background))
            }
        }
        .padding(.horizontal, s(1)).padding(.top, s(1))
    }

    private func attach() {
        let failure = Failure("128 KB 以内の UTF-8 テキストを選んでください")
        Picker.files(m, [.text, .json, .xml, .sourceCode, .commaSeparatedText]) { urls in
            guard let url = urls.first else { return }
            m.attempt {
                let open = url.startAccessingSecurityScopedResource()
                defer { if open { url.stopAccessingSecurityScopedResource() } }
                let data = try Data(contentsOf: url)
                guard data.count <= TEXT_FILE, let text = String(data: data, encoding: .utf8) else { throw failure }
                put(now.line(url.lastPathComponent + "\n" + text))
            }
        }
    }
}

private extension Dictionary where Key == String, Value == Any {
    var linked: String { text("url") }
}

private struct Caret: View {
    private let label: String
    private let tag: String
    private let tip: String
    private let busy: Bool
    private let place: (CGRect) -> Void
    @Environment(\.look) private var look

    init(_ label: String, _ tag: String, _ tip: String, busy: Bool = false, place: @escaping (CGRect) -> Void) {
        self.label = label
        self.tag = tag
        self.tip = tip
        self.busy = busy
        self.place = place
    }

    var body: some View {
        let _ = look
        Limit(max: 220) {
            HStack(spacing: s(1)) {
                Txt(label, lines: 1, leading: 1.25)
                if busy { Spinner(rem(0.75)) } else { Icon("chevron-down", size: rem(0.75), tint: C.mutedText) }
            }
            .padding(.horizontal, s(1.5))
            .frame(height: s(7))
        }
        .press(tag, label: tip == label ? label : "\(tip): \(label)", active: C.pressed, corner: Round.md, at: place)
    }
}

extension Mobile {
    func depths(_ served: Served) -> [(String, String)] {
        guard let config = served.config else { return [] }
        let told = listed(config)?.efforts ?? []
        if !told.isEmpty { return efforts.filter { $0.0 == "default" || told.contains($0.0) } }
        return served.row.flag("effort") ? efforts : []
    }
}

private struct Pills: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let served = talk.served()
        let usage = talk.usage
        Wrap(gap: s(0.5)) {
            service(served)
            if let config = served.config { model(served, config) }
            effort(served)
            Caret("許可", "allow", "許可") { m.layers.popup($0) { _ in Allowances(talk: talk) } }
            if let line = usage.split(separator: "\n").first {
                Caret(String(line), "usage", "使用状況") { m.layers.popup($0) { _ in Popover(width: 280, corner: Round.md) { Txt(usage).padding(s(2)) } } }
            }
        }
        .wide()
        .padding(.top, s(2.5))
    }

    private func service(_ served: Served) -> some View {
        let short = served.own.called ?? served.row.text("short")
        return Caret(short.isEmpty ? "サービス" : short, "service", "サービス") { rect in
            m.layers.popup(rect) { layer in
                ServicePick(m: m, on: served.id) { id in
                    m.layers.close(layer)
                    talk.seat.service(id)
                }
            }
        }
    }

    private func model(_ served: Served, _ config: Connection) -> some View {
        Caret(m.modelName(config, served.model), "model", "モデル", busy: m.listed(config)?.busy ?? false) { rect in
            m.layers.popup(rect) { layer in
                ModelPick(m: m, config: config, on: served.model) { id in
                    m.layers.close(layer)
                    talk.seat.model(id)
                }
            }
        }
    }

    @ViewBuilder private func effort(_ served: Served) -> some View {
        let rows = m.depths(served)
        if !rows.isEmpty {
            Caret(rows.first { $0.0 == served.effort }?.1 ?? "標準", "effort", "考える深さ") { rect in
                m.layers.menu(rect, rows.map { row in Choice(row.1, "", row.0 == served.effort) { talk.seat.effort(row.0) } })
            }
        }
    }
}

private struct Allowances: View {
    @ObservedObject var talk: Talk

    var body: some View {
        Popover(width: 280, corner: Round.md) {
            ForEach(Array(allowances.indices), id: \.self) { index in
                let row = allowances[index]
                let on = talk.allowed(row.0)
                HStack(spacing: s(2)) {
                    Tick(on)
                    Txt(row.1, lines: 1).wide()
                }
                .padding(.horizontal, s(2))
                .frame(minHeight: 38)
                .press("allow:\(row.0)", label: row.1, corner: Round.md, on: on) { talk.choose(["allow": talk.pick.obj("allow").with([row.0: !on])]) }
            }
        }
    }
}

private struct PickRow: View {
    let tag: String
    let label: String
    let on: Bool
    var hint = ""
    var badge = ""
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            ZStack { if on { Icon("check", size: 16) } }.frame(width: 16)
            Txt(label, lines: 1).wide().layoutPriority(1)
            if !hint.isEmpty { Limit(max: 120) { Quiet(hint, lines: 1) } }
            if !badge.isEmpty { Quiet(badge, lines: 1).fixedSize().padding(.horizontal, s(1)).overlay(Frame(color: C.border, corner: Round.md)) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: 38)
        .press(tag, corner: Round.md, on: on, run: run)
    }
}

private struct PickList<More: View, Content: View>: View {
    @Binding private var find: String
    private let more: More
    private let content: Content
    @Environment(\.look) private var look

    init(_ find: Binding<String>, @ViewBuilder more: () -> More, @ViewBuilder content: () -> Content) {
        _find = find
        self.more = more()
        self.content = content()
    }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            HStack(spacing: s(1)) {
                Entry(find, hint: "検索", tag: "pick-search", icon: "search", clear: true, bare: true) { find = $0 }.padding(.leading, s(2)).frame(height: s(7))
                more
            }
            .padding(s(1))
            .bottomLine()
            Limit(high: LIST) { Scroll { VStack(alignment: .leading, spacing: 0) { content }.wide().padding(s(1)) }.frame(width: 280) }
        }
        .frame(width: 280)
        .background(Touch { _ in })
        .panel(C.popover, C.border, Round.lg)
        .rise(.mid, Round.lg)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }
}

private struct Family: Identifiable {
    let id: String
    var rows: [Record]

    static func of(_ rows: [Record]) -> [Family] {
        var made: [Family] = []
        for row in rows {
            let name = row.text("group")
            if let at = made.firstIndex(where: { $0.id == name }) { made[at].rows.append(row) } else { made.append(Family(id: name, rows: [row])) }
        }
        return made
    }
}

struct ServicePick: View {
    @ObservedObject var m: Mobile
    let on: String
    let pick: (String) -> Void
    @State private var find = ""

    private var rows: [Record] {
        let word = find.trimmingCharacters(in: .whitespacesAndNewlines)
        return m.services().filter { word.isEmpty || m.called($0).localizedCaseInsensitiveContains(word) }
    }

    var body: some View {
        PickList($find, more: { EmptyView() }) {
            ForEach(Family.of(rows)) { family in
                Quiet(family.id, lines: 1).padding(.horizontal, s(2)).padding(.vertical, s(1))
                ForEach(family.rows, id: \.selfID) { row in
                    PickRow(tag: "service:\(row.selfID)", label: m.called(row), on: row.selfID == on, badge: row.text("badge")) { pick(row.selfID) }
                }
            }
            if rows.isEmpty { Quiet("見つかりません", size: Size.SM).padding(s(2)) }
        }
    }
}

struct ModelPick: View {
    @ObservedObject var m: Mobile
    let config: Connection
    let on: String
    let pick: (String) -> Void
    @State private var find = ""

    private var word: String { find.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var rows: [Record] {
        m.models(config).filter { word.isEmpty || $0.text("name").localizedCaseInsensitiveContains(word) || $0.selfID.localizedCaseInsensitiveContains(word) }
    }

    var body: some View {
        let list = m.listed(config)
        PickList($find, more: {
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "モデル一覧を更新", busy: list?.busy ?? false) { m.listModels(config, again: true) }
        }) {
            if let fault = list?.fault, !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).padding(.horizontal, s(3)).padding(.vertical, s(2)) }
            ForEach(Family.of(rows)) { family in
                if !family.id.isEmpty { Quiet(family.id, lines: 1).padding(.horizontal, s(2)).padding(.vertical, s(1)) }
                ForEach(family.rows, id: \.selfID) { row in
                    let id = row.selfID
                    PickRow(tag: "model:\(id)", label: row.text("name"), on: id == on, hint: row.text("name") == id ? "" : id) { pick(id) }
                }
            }
            if !word.isEmpty && !rows.contains(where: { $0.selfID == word }) { typed }
            else if rows.isEmpty { Quiet("モデルはありません", size: Size.SM).padding(s(2)) }
        }
        .onAppear { m.listModels(config) }
    }

    private var typed: some View {
        HStack(spacing: s(2)) {
            Icon("pen", size: 16)
            Txt(word, lines: 1).wide()
            Quiet("この ID を使う", lines: 1).layoutPriority(1)
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: 38)
        .press("model:typed", corner: Round.md) { pick(word) }
    }
}

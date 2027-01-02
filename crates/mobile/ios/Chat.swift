import SwiftUI
import UIKit
import UniformTypeIdentifiers

private var ORB: CGFloat { reach(u(32)) }
private let OUTPUT: CGFloat = 220
private var LIST: CGFloat { u(320) }

func orbThatFits(_ room: CGFloat, orbs: Int, pill: CGFloat, most: CGFloat) -> CGFloat {
    let count = CGFloat(orbs)
    let share = (room - pill - u(4) * count) / (count + Capped.words(1))
    return max(TOUCH, min(most, share.rounded(.down)))
}

private struct OrbSide: EnvironmentKey { static let defaultValue: CGFloat? = nil }

extension EnvironmentValues {
    fileprivate var orbSide: CGFloat? {
        get { self[OrbSide.self] }
        set { self[OrbSide.self] = newValue }
    }
}

struct Orb: View {
    private let icon: String
    private let tip: String
    private let fill: Color?
    private let line: Color?
    private let tint: Color?
    private let enabled: Bool
    private let plain: Bool
    private let tag: String
    private let place: (CGRect) -> Void
    @Environment(\.layers) private var layers
    @Environment(\.look) private var look
    @Environment(\.orbSide) private var fitted

    init(
        _ icon: String, _ tip: String, fill: Color? = nil, line: Color? = nil, tint: Color? = nil, enabled: Bool = true, plain: Bool = false, tag: String? = nil,
        place: @escaping (CGRect) -> Void
    ) {
        self.icon = icon
        self.tip = tip
        self.fill = fill
        self.line = line
        self.tint = tint
        self.enabled = enabled
        self.plain = plain
        self.tag = tag ?? tip
        self.place = place
    }

    init(
        _ icon: String, _ tip: String, fill: Color? = nil, line: Color? = nil, tint: Color? = nil, enabled: Bool = true, plain: Bool = false, tag: String? = nil,
        run: @escaping () -> Void
    ) {
        self.init(icon, tip, fill: fill, line: line, tint: tint, enabled: enabled, plain: plain, tag: tag, place: { _ in run() })
    }

    var body: some View {
        let _ = look
        let side = fitted ?? ORB
        Icon(icon, size: grip(rem(0.875)), tint: enabled ? tint ?? C.secondaryText : C.faint)
            .frame(width: side, height: side)
            .press(tag, label: tip, enabled: enabled, active: C.pressed, corner: side / 2, more: "", hold: { layers?.tip(tip, $0) }, at: place)
            .modifier(Rounded(side: side, plain: plain, fill: fill.map { $0.opacity(enabled ? 1 : 0.3) }, line: line))
    }
}

private struct Rounded: ViewModifier {
    let side: CGFloat
    let plain: Bool
    let fill: Color?
    let line: Color?

    func body(content: Content) -> some View {
        if plain { content } else { content.pane(side / 2, tint: fill, line: line, thick: .menu, inset: false) }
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
            Txt(String(format: "%d:%02d", seconds / 60, seconds % 60), color: C.mutedText, mono: true, lines: 1)
        }
    }
}

struct BotPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let place: Place

    var body: some View {
        if let bot = m.bot(place.id) { BotRoom(m: m, window: window, talk: m.talk(bot.selfID, window, chat: place.chat), place: place, bot: bot) }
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
            case "settings", "bot":
                SettingsPanel(m: m, page: "Ai", seat: talk.seat, about: talk.page == "bot" ? bot.selfID : "").id("\(talk.page):\(bot.selfID)").frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .bar(.top) { SideBar(title: tr("AI の設定")) { talk.page = "" } }
            case "runs":
                Runs(m: m).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .bar(.top) { SideBar(title: tr("AI の実行履歴")) { talk.page = "" } }
            default:
                Conversation(m: m, talk: talk, bot: bot) { ChatBar(m: m, window: window, talk: talk, bot: bot) { window.listing.toggle() } }
                    .overlay(Listing(m: m, window: window).padding(.top, ORB + 15).environment(\.floor, talk.form?.maybe("look") == nil ? 0 : Ground.busy))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bot-page")
        .task(id: "\(ObjectIdentifier(talk)).\(m.stamp)") {
            if !place.chat.isEmpty && talk.recall.isEmpty && talk.id.isEmpty && talk.form == nil { talk.open(place.chat) } else { talk.load() }
        }
    }
}

private struct Swept: ViewModifier {
    let m: Mobile
    let window: Window
    let way: Way
    let close: () -> Void
    @State private var slide: CGFloat = 0

    private func along(_ far: CGFloat) -> CGFloat { way == .left ? -far : far }

    func body(content: Content) -> some View {
        content.offset(x: slide).background(Pull(
            ready: { go, _ in go == way && m.layers.quiet && !window.menu && window.task.isEmpty },
            start: { _, _ in },
            drag: { slide = along(max(0, along($0))) },
            release: { far, speed in
                if Fling.opens(along(far), along(speed)) { close() } else { withAnimation(Look.still ? nil : quint(0.2)) { slide = 0 } }
            }
        ))
    }
}

private struct Listing: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        GeometryReader { room in
            ZStack(alignment: .topLeading) {
                if window.listing {
                    C.overlay.allowsHitTesting(false).tap("chats-shade", label: tr("閉じる"), run: close).ignoresSafeArea().transition(.opacity)
                    Chats(m: m, window: window, close: close)
                        .frame(width: min(u(260), room.size.width * 0.86), height: room.size.height - s(4), alignment: .top)
                        .background(Touch { _ in dismissKeyboard() })
                        .pane(Round.sheet, thick: .sheet, inset: false)
                        .padding(s(2))
                        .modifier(Swept(m: m, window: window, way: .left, close: close))
                        .transition(Look.still ? .opacity : .move(edge: .leading))
                }
            }
            .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
            .animation(quint(0.2), value: window.listing)
        }
        .allowsHitTesting(window.listing)
    }

    private func close() { window.listing = false }
}

struct ThreadCover: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window

    var body: some View {
        if window.place.kind == "bot", window.task.isEmpty, let bot = m.bot(window.place.id) {
            Threaded(m: m, window: window, talk: m.talk(bot.selfID, window, chat: window.place.chat), bot: bot)
        }
    }
}

private struct Threaded: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @ObservedObject var talk: Talk
    let bot: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let open = talk.page.isEmpty ? talk.branch : nil
        ZStack {
            if let of = open {
                ThreadPanel(m: m, thread: m.thread(talk, of, window), bot: bot) { talk.branch = nil }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .background(Touch { _ in dismissKeyboard() })
                    .background {
                        ZStack {
                            C.background
                            Backdrop()
                        }
                        .ignoresSafeArea()
                    }
                    .modifier(Swept(m: m, window: window, way: .right) { talk.branch = nil })
                    .transition(Look.still ? .opacity : .move(edge: .trailing))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(quint(0.2), value: open)
        .allowsHitTesting(open != nil)
    }
}

private struct ThreadPanel: View {
    @ObservedObject var m: Mobile
    @ObservedObject var thread: Talk
    let bot: Record
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Conversation(m: m, talk: thread, bot: bot) {
            HStack(spacing: s(2)) {
                Orb("arrow-left", tr("チャットに戻る"), tag: "thread-close", run: close)
                HStack(spacing: s(2)) {
                    Icon("messages-square", size: rem(1))
                    Txt(tr("スレッド"), lines: 1)
                }
                .padding(.horizontal, s(4))
                .frame(height: ORB)
                .pane(ORB / 2, thick: .menu, inset: false)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 10)
            .frame(height: ORB + 15)
            .snug()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("thread")
        .task(id: "\(ObjectIdentifier(thread)).\(m.stamp)") { thread.load() }
    }
}

private struct ThreadMark: View {
    @ObservedObject var m: Mobile
    let talk: Talk
    let row: Record
    let mine: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let of = talk.of(row)
        let busy = m.talks.values.contains { $0.running && of.same($0.thread) }
        let kept = row.maybe("thread")
        if busy || kept != nil {
            HStack(spacing: s(1.5)) {
                if let bot = m.bot(talk.bot) { Face(talk.face(bot), u(20), busy: busy) }
                if let kept { Txt(kept.text("text"), color: C.primary, lines: 1) }
                if busy { Shimmer(tr("考え中")) } else if kept?.flag("failed") == true {
                    Icon("circle-alert", size: s(3.5), tint: C.danger)
                    Txt(tr("エラー"), size: Size.XS, color: C.danger, lines: 1)
                } else {
                    Quiet(tr("最終返信"), lines: 1)
                    Txt(kept?.text("time") ?? "", size: Size.XS, color: C.mutedText, mono: true, lines: 1)
                }
            }
            .padding(.horizontal, s(1.5))
            .frame(minHeight: u(28))
            .press("thread:\(of.at)", label: tr("スレッドを開く"), active: C.pressed, corner: Round.md) { talk.branch = of }
            .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
            .ink(nil)
            .environment(\.halo, nil)
        }
    }
}

private struct SideBar: View {
    let title: String
    let back: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(0.5)) {
            Btn(icon: "arrow-left", fill: .ghost, size: .s, tip: tr("チャットに戻る"), run: back)
            Txt(title, lines: 1).padding(.leading, s(1)).wide()
            Orb("x", tr("閉じる"), tag: "side-close", run: back).environment(\.orbSide, BAR - 8)
        }
        .padding(.horizontal, s(3))
        .frame(height: BAR)
        .background(Touch { _ in })
        .pane(BAR / 2, thick: .menu, inset: false)
        .padding(.horizontal, 6).padding(.bottom, 6)
        .snug()
    }
}

private struct Middle: Layout {
    let gap: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let whole = sizes.map(\.width).reduce(0, +) + gap * CGFloat(max(0, sizes.count - 1))
        return CGSize(width: proposal.width ?? whole, height: sizes.map(\.height).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 3 else { return }
        let wide = subviews.map { $0.sizeThatFits(.unspecified).width }
        let most = bounds.maxX - wide[2] - gap - wide[1]
        let middle = max(bounds.minX + wide[0] + gap, min(bounds.midX - wide[1] / 2, most))
        for (view, x) in zip(subviews, [bounds.minX, middle, bounds.maxX - wide[2]]) {
            view.place(at: CGPoint(x: x, y: bounds.midY), anchor: .leading, proposal: .unspecified)
        }
    }
}

private struct ChatBar: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @ObservedObject var talk: Talk
    let bot: Record
    let list: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let warned = m.base.obj("jobs").flag("auto")
        GeometryReader { room in
            let side = orbThatFits(room.size.width, orbs: warned ? 4 : 3, pill: u(28) + s(1.5) + rem(0.75), most: ORB)
            Middle(gap: u(4)) {
                Orb("history", tr("会話の一覧"), run: list)
                pill(side)
                HStack(spacing: u(4)) {
                    if warned {
                        Orb("zap", tr("オート実行"), fill: C.warning.opacity(0.16), line: C.warning.opacity(0.4), tint: C.warning, tag: "auto") { talk.page = "settings" }
                    }
                    Orb("message-square-plus", tr("新しいチャット")) { m.startChat(talk.bot) }
                    Orb("ellipsis", tr("メニュー"), tag: "chat-menu", place: { m.layers.menu($0, menu(), .topRight) })
                }
            }
            .frame(width: room.size.width, height: room.size.height)
            .environment(\.orbSide, side)
        }
        .padding(.horizontal, 10)
        .frame(height: ORB + 15)
    }

    private func pill(_ side: CGFloat) -> some View {
        HStack(spacing: s(1.5)) {
            Face(talk.face(bot), u(24), busy: talk.running)
            Icon("chevron-down", size: rem(0.75), tint: C.mutedText)
        }
        .padding(.leading, u(4)).padding(.trailing, Capped.words(side))
        .frame(height: side)
        .press("bot-pill", label: tr("bot を選ぶ"), active: C.pressed, corner: side / 2, at: { m.layers.menu($0, talk.gone ? m.nextBots(talk) : m.botMenu(window, bot), .topCenter) })
        .pane(side / 2, thick: .menu, inset: false)
    }

    private func menu() -> [Choice] {
        [
            Choice(tr("設定"), "settings") { talk.page = "settings" },
            Choice(tr("シェルを開く"), "terminal") { window.go(Place("terminal")) },
            Choice(tr("新しいタブで開く"), "app-window") { m.addWindow(Place("bot", talk.bot, talk.id)) },
            Choice(tr("AI の実行履歴"), "list-todo") { talk.page = "runs" },
        ]
    }
}

extension Mobile {
    fileprivate func nextBots(_ talk: Talk) -> [Choice] {
        shell.rows("bots").map { row in
            Choice(row.text("name"), "", false, kind: row.flag("main") ? "main" : "", face: row.with(["main": false])) { [self] in chooseBot(talk, row.selfID) }
        }
    }

    fileprivate func botMenu(_ window: Window, _ bot: Record) -> [Choice] {
        let own = bot.selfID
        let rows = shell.rows("bots").map { row in
            Choice(row.text("name"), "", row.selfID == own, kind: row.flag("main") ? "main" : "", face: row.with(["main": false])) {
                window.go(Place("bot", row.selfID))
            }
        }
        return rows + [
            .line,
            Choice(tr("bot を追加"), "plus") { [self] in newBot(window) },
            Choice(tr("bot を編集"), "square-pen") { [self] in talk(own, window).page = "bot" },
            pinChoice(.bot(own)),
        ]
    }

    func newBot(_ window: Window) {
        act("new_bot") { [self] in
            naming = $0.selfID
            window.go(Place("bot", $0.selfID))
        }
    }
}

struct ChatsPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window

    var body: some View { Chats(m: m, window: window) {} }
}

private struct Chats: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let close: () -> Void
    @State private var find = ""
    @Environment(\.look) private var look

    private var own: String { window.place.kind == "bot" ? m.bot(window.place.id)?.selfID ?? "" : "" }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(1)) {
                Finder(text: find, tip: tr("会話を検索")) { find = $0 }
                    .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.secondary))
                Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("bot を追加")) {
                    close()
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
                    Txt(bot.text("name"), size: Size.XS, lines: 1).padding(.horizontal, s(0.5))
                }
                .padding(.vertical, s(1.5))
                .frame(width: u(58))
                .press("chats-bot:\(id)", base: id == own ? C.muted : .clear, active: C.pressed, corner: Round.md, on: id == own) {
                    close()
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
                        close()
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
                Ends { Txt(row.text("title"), lines: 1).wide() } tail: {
                    if busy { Spinner(rem(0.75)) } else { Quiet(row.text("time"), lines: 1) }
                }
                if !row.text("preview").isEmpty { Quiet(row.text("preview"), lines: 1) }
            }
            .wide()
            Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("会話を消す"), tag: "chat-delete:\(id)", enabled: !busy) { m.deleteChat(row) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: u(48))
        .press("chat:\(id)", base: on ? C.muted : .clear, active: C.pressed, corner: Round.md, on: on, run: open)
    }
}

private struct Runs: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Reading(m, screen("runs")) { shown in
            let rows = shown.rows("rows")
            Scroll(fill: true) {
                LazyVStack(alignment: .leading, spacing: s(1)) {
                    if rows.isEmpty {
                        Txt(tr("実行はまだありません"), color: C.mutedText, align: .center).frame(maxWidth: .infinity).padding(.top, s(10))
                    }
                    ForEach(rows, id: \.selfID) { Run(m: m, row: $0, small: false) }
                }
                .padding(s(2))
                .pane(long: true)
                .padding(s(2))
            }
        }
    }
}

struct Dress: Equatable {
    let fill: Color?
    let text: Color
    let line: Color?

    init(_ look: Record?, _ fill: Color?, _ text: Color) {
        if let look {
            let own = channels(look.text("fill"))
            self.fill = Color(.sRGB, red: own[0], green: own[1], blue: own[2], opacity: Look.solid ? own[3] : min(own[3], 0.88))
            self.text = hex(look.text("text"))
            line = look.text("border").isEmpty ? nil : hex(look.text("border"))
        } else {
            self.fill = fill
            self.text = text
            line = nil
        }
    }
}

private struct Conversation<Top: View>: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    @ViewBuilder let top: () -> Top
    @Environment(\.look) private var look

    private var halo: Halo? {
        guard let row = talk.form?.maybe("look")?.maybe("halo"), row.num("alpha") > 0 else { return nil }
        return Halo(color: hue(row.text("color"), C.background).opacity(row.num("alpha")), width: CGFloat(row.num("width")), blur: CGFloat(row.num("blur")))
    }

    var body: some View {
        let _ = look
        let scene = talk.form?.maybe("look")
        let ink = scene?.text("ink") ?? ""
        History(m: m, talk: talk, bot: bot)
            .bar(.top) {
                VStack(spacing: 0) {
                    top()
                    if !talk.fault.isEmpty { Failed(text: talk.fault) { talk.fault = "" } }
                }
                .ink(nil)
                .environment(\.halo, nil)
            }
            .afloat {
                VStack(spacing: 0) {
                    if talk.thread == nil { Tray(m: m, talk: talk, bot: bot) }
                    if talk.gone { BotGone(m: m, talk: talk) }
                    if m.writes { TutorialTalk(m: m, talk: talk) }
                    if m.writes || talk.running { Talkbox(m: m, talk: talk, bot: bot) }
                }
            }
        .ink(ink.isEmpty ? nil : hex(ink))
        .environment(\.halo, halo)
        .environment(\.floor, scene == nil ? 0 : Ground.busy)
        .preference(key: Ground.self, value: scene == nil ? 0 : Ground.busy)
        .background { if let scene { Scene(scene, mark: "\(ObjectIdentifier(talk)).\(talk.edition)").equatable().ignoresSafeArea() } }
    }
}

private struct Failed: View {
    let text: String
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(text, size: Size.XS, color: C.dangerText).wide()
            Icon("x", size: grip(s(3)), tint: C.dangerText).frame(width: TOUCH, height: TOUCH)
                .press("fault-close", label: tr("閉じる"), active: C.dangerPressed, corner: Round.md, run: close)
        }
        .padding(.leading, s(3))
        .background(Touch { _ in })
        .pane(tint: C.dangerFill, inset: false)
        .padding(.horizontal, 10).padding(.bottom, 6)
        .environment(\.halo, nil)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("fault")
    }
}

private struct BotGone: View {
    let m: Mobile
    @ObservedObject var talk: Talk
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(talk.form?.obj("face").text("name") ?? "", size: Size.XS, color: C.dangerText).wide()
            if m.writes {
                Plain(tr("bot を選ぶ"), tag: "bot-again", enabled: !talk.running, more: true) { m.layers.menu($0, m.nextBots(talk), .bottomLeft) }
            }
        }
        .padding(.leading, s(3)).padding(.trailing, s(1)).padding(.vertical, s(1))
        .background(Touch { _ in })
        .pane(tint: C.dangerFill, inset: false)
        .padding(.horizontal, s(3)).padding(.top, s(1))
        .ink(nil)
        .environment(\.halo, nil)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bot-gone")
    }
}

private struct Tray: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record

    private var running: [Record] {
        guard bot.flag("main") else { return [] }
        return m.mirrored ? m.far.obj("autos").rows("autos") : m.autos.sorted { $0.key < $1.key }.map(\.value)
    }

    private var apart: [Record] {
        if m.mirrored { return m.far.obj("autos").rows("apart").filter { $0.text("bot") == bot.selfID } }
        let threads = m.talks.values.filter { $0.thread != nil && $0.running && $0.bot == bot.selfID }
        return threads.map { ["chat": $0.id, "title": tr("並列: {title}", ["title": String($0.sent.split(separator: "\n").first ?? "")])] }
    }

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(running.enumerated()), id: \.offset) { going($0.element).padding(.bottom, s(1)) }
            ForEach(apart, id: \.chatID) { row($0).padding(.bottom, s(1)) }
            if bot.flag("main") {
                Reading(m, screen("runs")) { shown in
                    let failed = shown.rows("rows").filter { $0.flag("failed") && !$0.flag("seen") }.prefix(3)
                    VStack(spacing: 0) {
                        ForEach(Array(failed), id: \.selfID) { row in
                            Run(m: m, row: row, small: true)
                                .background(Touch { _ in })
                                .pane(line: C.danger.opacity(0.5), thick: .menu, inset: false)
                                .accessibilityElement(children: .contain)
                                .accessibilityIdentifier("run-failed")
                                .padding(.bottom, s(1))
                        }
                    }
                }
            }
        }
        .ink(C.foreground)
        .environment(\.halo, nil)
        .padding(.horizontal, s(3))
    }

    private func row(_ one: Record) -> some View {
        Apart(m: m, row: one) {
            let branch = m.talks.values.first { $0.id == one.chatID }?.thread
            if let branch, branch.chat == talk.id { talk.branch = branch } else if let branch { m.openChat(bot.selfID, branch.chat) } else {
                m.openChat(one.text("worker").isEmpty ? bot.selfID : one.text("worker"), one.chatID)
            }
        }
    }

    private func going(_ row: Record) -> some View {
        HStack(spacing: s(2)) {
            Spinner(rem(0.875))
            Face(bot, u(16), busy: true)
            Quiet(row.text("title"), lines: 1)
        }
        .wide()
        .padding(.horizontal, s(2))
        .frame(minHeight: s(7))
        .tap("running") { if !row.text("task").isEmpty { m.window.task = row.text("task") } }
        .background(Touch { _ in })
        .pane(s(3.5), thick: .menu, inset: false)
    }
}

private struct Apart: View {
    let m: Mobile
    let row: Record
    let open: () -> Void

    var body: some View {
        let done = row.flag("done")
        let failed = row.flag("failed")
        HStack(spacing: s(2)) {
            HStack(spacing: s(2)) {
                if done { Icon(failed ? "circle-x" : "circle-check", size: s(3.5), tint: failed ? C.danger : C.success) } else { Spinner(rem(0.875)) }
                VStack(alignment: .leading, spacing: 0) {
                    Quiet(row.text("title"), lines: 1)
                    if done && failed { Txt(row.text("reason"), size: Size.XS, color: C.danger) }
                }
                .wide()
            }
            .tap("apart:\(row.chatID)") { open() }
            Btn(icon: "x", fill: .ghost, size: .xs, tip: done ? tr("表示を消す") : tr("停止"), tag: "apart-close:\(row.chatID)") {
                if m.mirrored { m.run { _ = try await m.send(native("let_go", ["id": row.chatID])) } } else { m.talks.values.first { $0.id == row.chatID && $0.running }?.stop() }
            }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: s(7))
        .background(Touch { _ in })
        .pane(s(3.5), line: failed ? C.danger.opacity(0.5) : nil, thick: .menu, inset: false)
    }
}

struct Run: View {
    @ObservedObject var m: Mobile
    let row: Record
    let small: Bool
    @State private var open = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = row.selfID
        let failed = row.flag("failed")
        let size = small ? Size.XS : Size.SM
        let repeated = open && row.text("detail").hasPrefix(row.text("reason"))
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                HStack(spacing: s(2)) {
                    Icon(failed ? "circle-x" : "circle-check", size: small ? s(3.5) : s(4), tint: failed ? C.danger : C.success)
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(spacing: s(2)) {
                            Txt(row.text("title"), size: size, lines: 1).wide()
                            if !small, !Look.big { Quiet(row.text("time"), lines: 1).layoutPriority(1) }
                        }
                        if failed, !repeated { Txt(row.text("reason"), size: size, color: C.danger) }
                        if !small, Look.big { Quiet(row.text("time"), lines: 1) }
                    }
                    .wide()
                    if small { Icon(open ? "chevron-down" : "chevron-right", size: s(3.5), tint: C.mutedText) }
                }
                .tap("run:\(id)", state: .folds(open)) { withAnimation(quint(0.2)) { open.toggle() } }
                if failed { Btn(icon: "refresh-cw", fill: .ghost, size: .xs, tip: tr("もう一度実行"), tag: "run-again:\(id)") { m.again(id) } }
                if !row.text("task").isEmpty { Btn(icon: "list-todo", fill: .ghost, size: .xs, tip: tr("タスクを開く"), tag: "run-task:\(id)") { m.window.task = row.text("task") } }
                if small { Btn(icon: "x", fill: .ghost, size: .xs, tip: tr("表示を消す"), tag: "run-close:\(id)") { m.forgive(id) } }
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            .frame(minHeight: small ? s(7) : s(10))
            Unfold(open) { lines }
        }
    }

    private var lines: some View {
        let detail = row.text("detail")
        let all = row.rows("lines")
        return VStack(alignment: .leading, spacing: s(1)) {
            ForEach(Array(all.indices), id: \.self) { Txt(all[$0].text("text"), size: Size.XS, color: tint(all[$0].text("look"))).wide() }
            if !detail.isEmpty {
                HStack(alignment: .top, spacing: s(1)) {
                    Txt(detail, size: Size.XS, color: C.mutedText, mono: true).wide().padding(s(2))
                        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.muted))
                    Btn(icon: "copy", fill: .ghost, size: .xs, tip: tr("コピー"), tag: "run-copy:\(row.selfID)") { m.copy(detail) }
                }
            }
        }
        .padding(.horizontal, s(3)).padding(.bottom, s(2))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("run-lines")
    }

    private func tint(_ look: String) -> Color { look == "danger" ? C.danger : look == "quiet" ? C.mutedText : C.foreground }
}

private struct Placed: Identifiable {
    let id: Int
    let at: Int
    let row: Record

    static func all(_ rows: [Record]) -> [Placed] {
        var times = 0
        return rows.enumerated().map { at, row in
            if row.text("kind") == "time" {
                times += 1
                return Placed(id: -times, at: at, row: row)
            }
            return Placed(id: at - times, at: at, row: row)
        }
    }
}

private struct Living: Identifiable {
    let at: Int
    var id: String { "live:\(at)" }
}

private struct History: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    @State private var wide: CGFloat = 0
    @State private var over = false
    @State private var edge = Edge()
    @StateObject private var spot = Perch()
    @Environment(\.look) private var look

    private var extra: Int { (talk.sent.isEmpty ? 0 : 1) + (talk.sentFiles.isEmpty ? 0 : 1) + (talk.working ? 1 : 0) + (talk.steps.isEmpty ? 0 : 1) + (talk.asker == nil ? 0 : 1) + (talk.writing.isEmpty ? 0 : 1) + talk.rows.count + talk.later.count }

    private var ended: Bool { edge.tail <= edge.floor + s(6) || edge.whole && spot.unmoved }
    private var near: Bool { ended || spot.holding || spot.gliding || edge.lifts == spot.lifts && Date() < edge.due }
    private var answered: Bool { talk.working && (talk.sent.isEmpty || !talk.writing.isEmpty) }
    private var fits: Bool { spot.unmoved && spot.within(answered ? s(16) : s(6)) && (answered ? edge.status : edge.tail) <= edge.floor + s(2) }

    private var root: String {
        guard talk.thread != nil else { return "" }
        let root = talk.form?.text("root") ?? ""
        return talk.history.first { $0.text("kind") == "me" }?.text("text") == root ? "" : root
    }

    @ViewBuilder private var opening: some View {
        if !root.isEmpty {
            Txt(root)
                .wide()
                .padding(.horizontal, s(3)).padding(.vertical, s(2))
                .pane(Round.lg, line: C.border, long: true, inset: false)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("thread-root")
        }
    }

    var body: some View {
        let _ = look
        let rows = talk.history
        ZStack(alignment: .top) {
            Color.clear.allowsHitTesting(false)
            if talk.form != nil && rows.isEmpty && extra == 0 {
                Scroll(fill: true, free: true) {
                    VStack(spacing: 0) {
                        opening.padding([.horizontal, .top], s(3))
                        Blank(m: m, plan: m.plan, talk: talk, bot: bot)
                    }
                }
            } else { list(rows) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .coordinateSpace(name: "history")
        .room { wide = $0 - s(6) }
        .background { Brink(bottom: true, tell: rise) }
        .tall { edge.space = $0; measure() }
    }

    private func rise(_ floor: CGFloat) {
        let covers = near && floor < edge.floor - 0.5
        edge.floor = floor
        if covers { spot.glide() }
    }

    private func measure() {
        let next = edge.high > edge.space
        if over != next { over = next }
    }

    private func list(_ rows: [Record]) -> some View {
        let sides = talk.form?.obj("bubbles").obj(Look.dark ? "dark" : "light")
        let mine = Dress(sides?.maybe("me"), C.primaryFill, C.primaryText)
        let theirs = Dress(sides?.maybe("bot"), nil, C.foreground)
        let now = talk.rows
        return ScrollViewReader { reader in
            Scroll(fill: true, free: true) {
                LazyVStack(alignment: .leading, spacing: s(2)) {
                    opening.background(PerchRow(spot: spot, at: -1))
                    ForEach(Placed.all(rows + talk.unsaved(bot))) { one in row(one.row, one.at, mine, theirs).background(PerchRow(spot: spot, at: one.at)) }
                    if now.isEmpty {
                        if !talk.steps.isEmpty { Steps(steps: talk.steps, spot: spot).background(PerchRow(spot: spot, at: -2)) }
                        Streamed(m: m, live: talk.live, coat: theirs, wide: wide).background(PerchRow(spot: spot, at: -3))
                    }
                    ForEach(now.indices.map(Living.init)) { one in live(now[one.at], mine, theirs).background(PerchRow(spot: spot, at: -100 - one.at)) }
                    ForEach(talk.later, id: \.mark) { followed(["text": $0.text, "files": $0.files], $0.mark, Record.waiting, mine) }
                    if let asker = talk.asker, let asks = asker.asks { PcAsk(talk: asker, asks: asks).background(PerchRow(spot: spot, at: -4)) }
                    if talk.working { working.background(PerchRow(spot: spot, at: -5)).background { Brink { edge.status = $0 } }.onDisappear { edge.status = .infinity } }
                    Color.clear.frame(height: 1 + s(3)).id("end").background(PerchRow(spot: spot, at: -6)).background { Brink { edge.tail = $0 } }.onDisappear { edge.tail = .infinity }
                }
                .padding([.horizontal, .top], s(3))
                .tall { edge.high = $0; measure() }
                .background(PerchFinder(spot: spot))
            }
            .accessibilityIdentifier("history")
            .onChange(of: over) { if $0 { follow(reader, false, edge.working) } }
            .onAppear {
                spot.redraw = { bottom(reader) }
                follow(reader, false, false)
            }
            .onDisappear { spot.redraw = nil }
            .onChange(of: "\(talk.id).\(talk.working).\(rows.count + extra).\(talk.steps.count).\(talk.reacted.count + (rows.last?.rows("reactions").count ?? 0))") { _ in follow(reader, true, true) }
            .onChange(of: talk.editing) { of in
                guard let of, let place = talk.history.firstIndex(where: { $0.text("kind") == "me" && of.same(talk.of($0)) }) else { return }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { show(reader, place) }
            }
            .overlay(alignment: .bottom) {
                if spot.away {
                    Orb("arrow-down", tr("一番下へ"), fill: C.raised, tag: "to-bottom") { spot.end(); land(reader) }
                        .padding(.bottom, s(3))
                        .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.15), value: spot.away)
            .onReceive(talk.live.$text.dropFirst().removeDuplicates()) { _ in
                DispatchQueue.main.async { if near { jump(reader, true) } }
            }
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in if near { spot.glide() } }
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in if spot.pulled { spot.glide(afterFinger: true) } else if near { spot.glide() } }
        }
    }

    private func follow(_ reader: ScrollViewProxy, _ grew: Bool, _ smooth: Bool) {
        let asked = talk.working && !edge.working || talk.later.count > edge.later
        let stays = asked || near
        edge.working = talk.working
        edge.later = talk.later.count
        edge.whole = false
        guard !talk.history.isEmpty || extra > 0 else { return spot.leave() }
        let opened = spot.open(talk.id, "spot.\(m.profile).\(talk.id)", m.prefs)
        guard opened || !grew || stays else { return }
        if grew && !opened || talk.running { spot.end() }
        guard let kept = spot.held else { return jump(reader, smooth && !opened) }
        for wait in [0, 0.06, 0.2] {
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
                guard spot.held == kept else { return }
                if !spot.sees(kept.row) { show(reader, kept.row, .top) }
                spot.place(kept)
            }
        }
    }

    private func show(_ reader: ScrollViewProxy, _ at: Int, _ anchor: UnitPoint? = nil) {
        guard let one = Placed.all(talk.history).first(where: { $0.at == at }) else { return }
        spot.pin(false)
        reader.scrollTo(one.id, anchor: anchor)
    }

    private func jump(_ reader: ScrollViewProxy, _ smooth: Bool) {
        let lifts = spot.lifts
        edge.lifts = lifts
        edge.due = Date(timeIntervalSinceNow: 0.3)
        if smooth && !fits { spot.glide() }
        DispatchQueue.main.async { if spot.lifts == lifts { settle(reader, smooth) } }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.06) { if spot.lifts == lifts { settle(reader, smooth) } }
        settleAgain(reader, smooth, lifts, spot.touches, [0.3, 0.4, 0.5, 0.8])
    }

    private func settleAgain(_ reader: ScrollViewProxy, _ smooth: Bool, _ lifts: Int, _ touches: Int, _ waits: [Double]) {
        guard let wait = waits.first else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
            guard spot.touches == touches, spot.held == nil else { return }
            if spot.lifts == lifts || spot.strayed, !(ended && spot.atEnd), !spot.gliding { settle(reader, smooth) }
            settleAgain(reader, smooth, lifts, touches, Array(waits.dropFirst()))
        }
    }

    private func settle(_ reader: ScrollViewProxy, _ smooth: Bool) {
        edge.whole = fits
        spot.pin(!edge.whole)
        guard edge.whole else {
            if !smooth || !spot.glide() { bottom(reader) }
            return
        }
        spot.halt()
        spot.recheck()
    }

    private func land(_ reader: ScrollViewProxy) {
        DispatchQueue.main.async { bottom(reader) }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.06) { bottom(reader) }
    }

    private func bottom(_ reader: ScrollViewProxy) {
        if over { reader.scrollTo("end", anchor: .bottom) }
    }

    @ViewBuilder private func row(_ row: Record, _ at: Int, _ mine: Dress, _ theirs: Dress) -> some View {
        let mark = "\(ObjectIdentifier(talk)).\(talk.edition).\(at).\(row.text("mark"))"
        switch row.text("kind") {
        case "time": Dim(row.text("text")).padding(.top, s(2))
        case "note": Noted(m: m, talk: row.flag("again") && m.writes && !talk.running ? talk : nil, text: row.text("text"))
        case "tools": Tools(talk: talk, row: row, spot: spot)
        case let kind where Turned.kinds.contains(kind): Turned(m: m, talk: talk, bot: bot, row: row, coat: theirs)
        case "me" where talk.of(row).same(talk.editing): Rewriting(talk: talk, row: row, wide: wide)
        case "me": Said(m: m, talk: talk, row: row, mark: mark, coat: mine, mine: true, wide: wide).equatable()
        default: Said(m: m, talk: talk, row: row, mark: mark, coat: theirs, mine: false, wide: wide).equatable()
        }
    }

    @ViewBuilder private func live(_ row: Record, _ mine: Dress, _ theirs: Dress) -> some View {
        switch row.text("kind") {
        case "me": followed(row, "\(row.text("mark")).\(row.text("text"))", row.maybe("wait"), mine)
        case "steps": Steps(steps: row.rows("steps"), spot: spot)
        case "note": Noted(m: m, talk: nil, text: row.text("text"))
        default: Writing(m: m, text: row.text("text"), coat: theirs, wide: wide)
        }
    }

    private func followed(_ row: Record, _ mark: String, _ wait: Record?, _ mine: Dress) -> some View {
        VStack(alignment: .trailing, spacing: s(1)) {
            if !row.rows("files").isEmpty { SentFiles(m: m, talk: talk, at: nil, rows: row.rows("files")) }
            if !row.text("text").isEmpty { Said(m: m, row: row, mark: mark, coat: mine, mine: true, wide: wide).equatable() }
            if let wait { Waiting(wait: wait, open: { talk.branch = talk.branchAt(wait.int("thread")) }) { talk.waiting(row, $0) } }
        }
    }

    private var working: some View {
        HStack(spacing: s(3)) {
            Face(bot, u(24), busy: true)
            Shimmer(talk.doing.isEmpty ? tr("考え中") : talk.doing)
            Elapsed(since: talk.since)
        }
        .padding(s(1))
    }
}

private extension Record {
    var chatID: String { text("chat") }
    static var waiting: Record { ["icon": "clock", "text": tr("送信待ち")] }
}

private struct Waiting: View {
    let wait: Record
    var open: () -> Void = {}
    let act: (String) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(1)) {
            if wait.text("icon").isEmpty { Shimmer(wait.text("text")) } else {
                if wait.has("thread") {
                    label.press("waiting-thread", label: tr("スレッドを開く"), active: C.pressed, corner: Round.md, run: open)
                } else { label }
            }
            ForEach(wait.rows("acts"), id: \.selfID) { one in
                Orb(one.text("icon"), one.text("name"), tag: "waiting-" + one.selfID) { act(one.selfID) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("waiting")
    }

    private var label: some View {
        HStack(spacing: s(1)) {
            Icon(wait.text("icon"), size: s(3.5), tint: C.mutedText)
            Quiet(wait.text("text"), lines: 1)
        }
        .padding(.horizontal, s(1))
        .frame(minHeight: u(28))
    }
}

private final class Edge {
    var tail: CGFloat = .infinity
    var status: CGFloat = .infinity
    var floor: CGFloat = 0
    var space: CGFloat = 0
    var high: CGFloat = 0
    var whole = false
    var working = false
    var later = 0
    var lifts = 0
    var due = Date.distantPast
}

private struct Brink: View {
    var bottom = false
    let tell: (CGFloat) -> Void

    var body: some View {
        GeometryReader { room in
            let area = room.frame(in: .global)
            let edge = bottom ? area.maxY : area.minY
            Color.clear.onAppear { tell(edge) }.onChange(of: edge) { tell($0) }
        }
        .allowsHitTesting(false)
    }
}

private struct Rewriting: View {
    let talk: Talk
    let row: Record
    let wide: CGFloat
    @State private var text: String
    @State private var focus = Focus()
    @Environment(\.look) private var look

    init(talk: Talk, row: Record, wide: CGFloat) {
        self.talk = talk
        self.row = row
        self.wide = wide
        _text = State(initialValue: row.text("text"))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .trailing, spacing: s(1)) {
            Entry(text, tip: tr("発言"), tag: "rewrite", focus: focus, most: .max, bare: true) { text = $0 }
                .padding(.horizontal, s(4)).padding(.vertical, s(2))
                .pane(u(18), line: C.primary, inset: false)
                .frame(width: wide > 0 ? wide * 0.85 : nil)
            HStack(spacing: s(1)) {
                Orb("x", tr("キャンセル", of: "edit"), tag: "rewrite-cancel") { talk.editing = nil }
                Orb("check", tr("書き直す"), fill: C.primaryFill, line: .clear, tint: C.primaryText, enabled: !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, tag: "rewrite-done") {
                    talk.rewrite(talk.of(row), text)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .onAppear { focus.request() }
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
    let m: Mobile
    let talk: Talk?
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Quiet(text)
            if let talk {
                Rectangle().fill(C.border).frame(width: 1, height: s(4))
                Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("もう一度"), tag: "again", tint: C.primary) { talk.again() }
                Btn(icon: "arrow-left-right", fill: .ghost, size: .s, tip: tr("別のサービスで"), tag: "again-else", tint: C.primary) { resendElsewhere(m, talk) }
            }
        }
            .padding(.horizontal, s(3)).padding(.vertical, talk == nil ? s(1) : 0)
            .pane(Round.menu)
            .environment(\.halo, nil)
            .padding(.horizontal, s(4))
            .frame(maxWidth: .infinity)
    }
}

private struct Said: View {
    let m: Mobile
    var talk: Talk? = nil
    let row: Record
    let mark: String
    let coat: Dress
    let mine: Bool
    let wide: CGFloat
    @State private var anchor = Anchor()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        #if NAVIGATION_TEST
        let _ = Drawn.count(mark)
        #endif
        VStack(alignment: mine ? .trailing : .leading, spacing: s(1)) {
            if !row.text("from").isEmpty { Quiet(row.text("from")).padding(.horizontal, s(1)) }
            if mine {
                Limit(max: wide > 0 ? wide * 0.85 : .infinity) { bubble }.frame(maxWidth: .infinity, alignment: .trailing)
            } else { bubble.frame(maxWidth: .infinity) }
            if row.flag("edited") { Quiet(tr("（編集済み）")) }
            if let wait = row.maybe("wait"), talk != nil { Waiting(wait: wait) { _ in } }
            if !chips.isEmpty { reactions }
            if let talk, talk.thread == nil, row.has("at") { ThreadMark(m: m, talk: talk, row: row, mine: mine) }
        }
    }

    private var chips: [Record] { row.rows("reactions") }

    private var reactions: some View {
        Wrap(gap: s(1), end: mine) {
            ForEach(chips, id: \.emoji) { chip in Reacted(chip: chip) { react(chip.emoji) } }
        }
        .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
        .ink(nil)
        .environment(\.halo, nil)
    }

    private func react(_ emoji: String) {
        if let talk, row.has("at") { talk.react(talk.of(row), emoji) }
    }

    private var bubble: some View {
        let blocks = row.has("prose") || !mine ? row.rows("prose") : unsaved(row.text("text"))
        let corner = u(18)
        return VStack(alignment: .leading, spacing: 0) {
            if blocks.isEmpty { Txt(row.text("text")) } else { Prose(m, blocks, color: coat.text, wide: !mine) }
        }
        .frame(maxWidth: mine ? nil : .infinity, alignment: .leading)
        .ink(coat.text)
        .environment(\.coated, mine)
        .environment(\.halo, nil)
        .environment(\.tapped, Tapped(tap: nil, hold: { tools(anchor.rect) }))
        .padding(.horizontal, s(4)).padding(.vertical, s(mine ? 2 : 3))
        .background(Pin(anchor: anchor))
        .tap(mine ? "said-me" : "said-bot", hold: tools, run: {})
        .pane(corner, tint: coat.fill, line: coat.line, long: true, inset: false)
    }

    private func unsaved(_ text: String) -> [Record] {
        (try? Rust.call("", json(["prose": text])))?.rows("blocks") ?? []
    }

    private func tools(_ rect: CGRect) {
        let body = row.text("text")
        let items = [
            Choice(mine ? tr("発言をコピー") : tr("回答をコピー"), "copy") { m.copy(body) },
            Choice(tr("一部を選択"), "text-cursor") {
                m.layers.dialog(tr("本文")) { _ in Printed(printed(body, UIColor(C.foreground))).frame(maxWidth: .infinity).accessibilityIdentifier("selectable") }
            },
        ]
        let add = Choice(tr("リアクションを付ける"), "face-slightly-smiling-plus") {
            m.layers.popup(rect, .free) { layer in
                ReactionPick(m: m) { emoji in
                    m.layers.close(layer)
                    react(emoji)
                }
            }
        }
        let edit = Choice(tr("編集"), "pencil") { talk?.editing = talk?.of(row) }
        let branch = talk?.thread == nil && row.has("at") ? [Choice(tr("スレッド"), "messages-square") { talk?.branch = talk?.of(row) }] : []
        let writes = m.writes && talk != nil && row.has("at")
        m.layers.menu(rect, (writes ? [add] : []) + (writes && mine && row.text("from").isEmpty ? [edit] : []) + branch + items, .free)
    }
}

private extension Dictionary where Key == String, Value == Any {
    var emoji: String { text("emoji") }
}

private struct Reacted: View {
    let chip: Record
    let run: () -> Void
    @Environment(\.layers) private var layers
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let high = u(28)
        let mine = chip.flag("mine")
        HStack(spacing: s(1)) {
            Txt(chip.emoji, lines: 1)
            if chip.flag("both") { Txt("2", size: Size.XS, color: C.mutedText, lines: 1) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: high)
        .press("reaction:\(chip.emoji)", label: "\(chip.emoji) \(chip.text("who"))", active: C.pressed, corner: high / 2, on: mine, more: "", hold: { layers?.tip(chip.text("who"), $0) }, run: run)
        .pane(high / 2, tint: mine ? C.primary.opacity(0.14) : nil, line: mine ? C.primary : nil, thick: .menu, inset: false)
    }
}

private struct ReactionPick: View {
    @ObservedObject var m: Mobile
    let pick: (String) -> Void
    @State private var find = ""

    var body: some View {
        PickList($find, more: { EmptyView() }) { _ in
            Reading(m, screen("reactions", ["q": find])) { shown in
                let groups = shown.rows("groups")
                VStack(alignment: .leading, spacing: s(1)) {
                    ForEach(groups, id: \.reactionGroup) { group in
                        if !group.reactionGroup.isEmpty { Heading(group.reactionGroup) }
                        cells(group.strings("rows"))
                    }
                    if groups.allSatisfy({ $0.strings("rows").isEmpty }) { Quiet(tr("見つかりません"), size: Size.SM).padding(s(2)) }
                }
            }
        }
        .accessibilityIdentifier("reactions")
    }

    private func cells(_ rows: [String]) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 0) {
            ForEach(rows, id: \.self) { emoji in
                Txt(emoji, size: Size.LG, lines: 1)
                    .frame(maxWidth: .infinity)
                    .frame(minHeight: u(38))
                    .press("react:\(emoji)", label: emoji, active: C.pressed, corner: Round.md) { pick(emoji) }
            }
        }
    }
}

extension Said: Equatable {
    nonisolated static func == (a: Said, b: Said) -> Bool { a.mark == b.mark && a.mine == b.mine && a.wide == b.wide && a.coat == b.coat }
}

private struct Writing: View {
    @ObservedObject var m: Mobile
    let text: String
    let coat: Dress
    let wide: CGFloat
    @State private var row: Record = [:]

    var body: some View {
        Said(m: m, row: row.isEmpty ? ["text": text] : row, mark: row.isEmpty ? text : "prose:" + row.text("text"), coat: coat, mine: false, wide: wide).equatable()
            .task(id: text) {
                let said = text
                guard let shown = try? await m.read(screen("prose", ["text": said])), !Task.isCancelled else { return }
                row = ["text": said, "prose": shown.rows("blocks")]
            }
    }
}

private struct Streamed: View {
    let m: Mobile
    @ObservedObject var live: LiveText
    let coat: Dress
    let wide: CGFloat

    var body: some View {
        if !live.text.isEmpty { Writing(m: m, text: live.text, coat: coat, wide: wide) }
    }
}

private final class HeadSeat {
    var card: CGFloat = 0
    var lift: CGFloat = 0
}

private struct HeadStays: ViewModifier {
    let seat: HeadSeat
    @State private var lift: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .background { if lift > 0 { Frost() } }
            .offset(y: lift)
            .background(GeometryReader { room in
                let area = room.frame(in: .named("history"))
                let next = Stick.lift(top: area.minY, height: seat.card, head: area.height, gap: s(1))
                Color.clear.onAppear { move(next) }.onChange(of: next) { move($0) }
            })
            .zIndex(1)
    }

    private func move(_ next: CGFloat) {
        seat.lift = next
        lift = next
    }
}

private struct Tools: View {
    @ObservedObject var talk: Talk
    let row: Record
    let spot: Perch
    @State private var seat = HeadSeat()
    @Environment(\.look) private var look
    @Environment(\.layers) private var layers
    @Environment(\.openURL) private var openURL

    private var at: Int { row.int("at") }

    var body: some View {
        let _ = look
        let open = talk.opened.contains(at)
        let rows = row.rows("rows")
        VStack(alignment: .leading, spacing: 0) {
            Folded(open: open, running: false, failed: row.flag("failed"), title: row.text("text"), last: rows.last?.text("text") ?? "", time: row.text("time"))
            .press("tools:\(at)", state: .folds(open), hold: { rect in
                let lines = rows.map { stepText($0.text("text"), $0.text("detail")) }
                stepMenu(layers, rect, lines.joined(separator: "\n"), lines.last ?? "", openURL)
            }) {
                if open && seat.lift > 0 { spot.raise(seat.lift) }
                withAnimation(quint(0.2)) { if open { talk.opened.removeAll { $0 == at } } else { talk.opened.append(at) } }
            }
            .modifier(HeadStays(seat: seat))
            Unfold(open) { inside(rows) }
        }
        .tall { seat.card = $0 }
        .pane(Round.menu)
        .ink(nil)
        .environment(\.halo, nil)
    }

    private func inside(_ rows: [Record]) -> some View {
        let last = talk.history.last { $0.text("kind") == "tools" }?.int("at") == at
        return VStack(alignment: .leading, spacing: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                StepLine(text: rows[index].text("text"), state: rows[index].text("state"), detail: rows[index].text("detail"))
            }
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
            .wide()
            .background(C.muted)
            .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
    }
}

private struct Folded: View {
    let open: Bool
    let running: Bool
    let failed: Bool
    let title: String
    let last: String
    let time: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Icon(open ? "chevron-down" : "chevron-right", size: s(3), tint: C.mutedText)
            if running { Spinner(s(3)) } else { Icon("wrench", size: s(3), tint: failed ? C.danger : C.mutedText) }
            Txt(title, size: Size.XS, lines: 1).layoutPriority(1)
            Quiet(last.components(separatedBy: "\n").first ?? "", lines: 1).wide()
            if !time.isEmpty { Txt(time, size: Size.XS, color: C.mutedText, mono: true, lines: 1) }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
    }
}

private struct Steps: View {
    let steps: [Record]
    let spot: Perch
    @State private var open = false
    @State private var seat = HeadSeat()
    @Environment(\.look) private var look
    @Environment(\.layers) private var layers
    @Environment(\.openURL) private var openURL

    var body: some View {
        let _ = look
        let states = steps.map { $0.text("s") }
        VStack(alignment: .leading, spacing: 0) {
            Folded(open: open, running: states.contains("running"), failed: states.contains { $0 == "failed" || $0 == "denied" }, title: tr("ツール {n} 件", ["n": steps.count]), last: steps.last?.text("t") ?? "", time: "")
                .press("steps", state: .folds(open), hold: { rect in
                    let lines = steps.map { stepText($0.text("t"), $0.text("d")) }
                    stepMenu(layers, rect, lines.joined(separator: "\n"), lines.last ?? "", openURL)
                }) {
                    if open && seat.lift > 0 { spot.raise(seat.lift) }
                    withAnimation(quint(0.2)) { open.toggle() }
                }
                .modifier(HeadStays(seat: seat))
            Unfold(open) {
                VStack(alignment: .leading, spacing: s(1)) { ForEach(Array(steps.indices), id: \.self) { StepLine(text: steps[$0].text("t"), state: steps[$0].text("s"), detail: steps[$0].text("d")) } }
                    .wide()
                    .padding(.horizontal, s(2)).padding(.vertical, s(1.5))
                    .topLine()
            }
        }
            .tall { seat.card = $0 }
            .pane(Round.menu)
            .ink(nil)
            .environment(\.halo, nil)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pc-steps")
    }
}

private struct PcAsk: View {
    @ObservedObject var talk: Talk
    let asks: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: s(2)) {
                if !asks.text("pc").isEmpty { Icon("monitor", size: rem(0.875), tint: C.mutedText) }
                Txt(asks.text("pc").isEmpty ? tr("実行の確認") : tr("{pc} で実行", ["pc": asks.text("pc")]), lines: 1).wide()
            }
            Output(asks.text("text"))
            Wrap(end: true) {
                Btn(tr("拒否"), fill: .ghost, size: .s, tag: "pc-deny", whole: true) { talk.decide("deny") }
                Btn(tr("このチャットでは常に許可"), size: .s, tag: "pc-always", whole: true) { talk.decide("always") }
                Btn(tr("許可"), fill: .primary, size: .s, tag: "pc-allow", whole: true) { talk.decide("allow") }
            }
        }
        .wide()
        .padding(s(3))
        .pane(line: C.primary, thick: .menu)
        .ink(nil)
        .environment(\.halo, nil)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc-ask")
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
        VStack(spacing: s(1)) {
            Face(bot, u(56)).tap("bot-face", label: tr("アイコン")) { talk.page = "bot" }
            Limit(max: 240) { Name(m, id, bot.text("name")) { m.act("rename_bot", ["id": id, "text": $0]) } }
                .frame(minHeight: u(28))
                .press("bot-name", corner: Round.md) { m.naming = id }
            if !m.mirrored { setup(talk.served()) }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, s(10)).padding(.horizontal, s(3))
    }

    @ViewBuilder private func setup(_ served: Served) -> some View {
        if served.config == nil {
            switch served.kind {
            case "plan": if plan.waiting { Btn(tr("ChatGPT で続ける"), size: .s, tag: "service-setup", busy: true) {} } else { Plain(tr("ChatGPT で続ける"), "log-in", tag: "service-setup") { _ in plan.signIn() } }
            case "api": Plain(tr("API キーを設定"), "settings", tag: "service-setup") { _ in talk.page = "settings" }
            case "local", "custom": Plain(tr("サーバーを設定"), "server", tag: "service-setup") { _ in talk.page = "settings" }
            default: Plain(tr("エージェントを設定"), "settings", tag: "service-setup") { _ in talk.page = "settings" }
            }
        }
    }
}

private extension Talk {
    func whole(_ text: String) -> Bool {
        let blank = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (!blank || !about.isEmpty || !files.isEmpty) && files.allSatisfy { $0.part != nil } && form != nil && !gone
    }

    func submit(_ m: Mobile, off: Bool) {
        let text = m.drafts[draft]
        guard whole(text) else { return }
        if off { m.nudge() } else { send(text) }
    }
}

private struct Message: View {
    let m: Mobile
    let talk: Talk
    let turn: Int
    @ObservedObject var foresight: Foresight
    @ObservedObject var drafts: Drafts
    @ObservedObject var caret: Typing
    let key: String
    let hint: String
    let focus: Focus
    let off: Bool
    @Environment(\.look) private var look

    private var now: Draft { caret.draft(drafts[key]) }

    private func put(_ next: Draft) {
        if caret.field != next { caret.field = next }
        drafts[key] = next.text
        talk.absorb(next.text)
    }

    var body: some View {
        let _ = look
        let next = turn < 0 || !now.text.isEmpty ? "" : foresight.text
        let take: (() -> Void)? = next.isEmpty ? nil : { put(Draft(next, NSRange(location: (next as NSString).length, length: 0))) }
        return Field(now, hint: next.isEmpty ? hint : next, tip: hint, tag: "message", focus: focus, most: max(2, Int(180 / (letters(Size.SM) * 1.618))), bare: true, done: { talk.submit(m, off: off) }, take: take, talked: Talked(thread: talk.draft, lines: foresight.lines), change: put)
            .task(id: "\(ObjectIdentifier(talk)) \(turn)") { if turn >= 0 { await foresight.look(talk.history) } }
    }
}

private struct SendSpot: View {
    let m: Mobile
    @ObservedObject var talk: Talk
    let drafts: Drafts
    let off: Bool
    @State private var filled = false

    var body: some View {
        let _ = filled
        SendOrb(m: m, talk: talk, ready: talk.whole(drafts[talk.draft]), running: talk.running, off: off).equatable()
            .onReceive(drafts.filled(talk.draft)) { filled = $0 }
    }
}

private struct SendOrb: View {
    let m: Mobile
    let talk: Talk
    let ready: Bool
    let running: Bool
    let off: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if running && !ready { Orb("square", tr("停止"), fill: C.raised, line: C.danger.opacity(0.4), tint: C.danger) { talk.stop() } }
        else if off { Orb("refresh-cw-off", tr("オフライン"), fill: C.raised, line: C.border, enabled: ready, tag: "送信") { talk.submit(m, off: true) } }
        else { Orb("arrow-up", tr("送信"), fill: C.primaryFill, line: .clear, tint: C.primaryText, enabled: ready) { talk.submit(m, off: false) } }
    }
}

extension SendOrb: Equatable {
    nonisolated static func == (a: SendOrb, b: SendOrb) -> Bool { a.talk === b.talk && a.ready == b.ready && a.running == b.running && a.off == b.off }
}

private struct Abouts: View {
    let talk: Talk
    let key: String
    @ObservedObject var drafts: Drafts
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let about = drafts.about(key)
        if !about.isEmpty { chips(about) }
    }

    private func chips(_ about: [Record]) -> some View {
        Wrap(gap: s(1)) {
            ForEach(about, id: \.linked) { task in
                HStack(spacing: s(1)) {
                    Icon(task.text("icon"), size: s(3), tint: hue(task.text("tint"), C.foreground))
                    Limit(max: 220) { Txt(task.text("title"), size: Size.XS, lines: 1) }
                    RemoveX(task.text("drop"), tag: "drop:\(task.text("url"))") { talk.drop(task) }
                }
                .padding(.leading, s(2))
                .frame(minHeight: TOUCH)
                .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.secondary))
            }
        }
        .padding(.horizontal, s(1)).padding(.top, s(1))
    }
}

private struct Talkbox: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    @State private var focus = Focus()
    @Environment(\.layers) private var layers
    @State private var caret = Typing()
    @Environment(\.look) private var look

    private var off: Bool { m.mirrored && m.signal == "offline" }

    var body: some View {
        let _ = look
        let corner = ORB / 2 + s(1)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: s(1)) {
                if !talk.files.isEmpty {
                    Wrap(gap: s(1)) {
                        ForEach(talk.files) { file in HeldFile(m: m, talk: talk, file: file) { talk.files.removeAll { $0.id == file.id } } }
                    }
                    .padding(.horizontal, s(1)).padding(.top, s(1))
                }
                Abouts(talk: talk, key: talk.draft, drafts: m.drafts)
                Calls(drafts: m.drafts, caret: caret, key: talk.draft, skills: talk.form?.rows("calls") ?? [])
                HStack(alignment: .bottom, spacing: s(1)) {
                    Orb("plus", tr("ファイルを添付"), plain: true, place: attach)
                    Message(m: m, talk: talk, turn: talk.running || talk.gone || off ? -1 : talk.edition, foresight: talk.foresight, drafts: m.drafts, caret: caret, key: talk.draft, hint: talk.gone ? "" : tr("{name} に聞く", ["name": bot.text("name")]), focus: focus, off: off)
                        .padding(.trailing, s(2.5))
                        .frame(minHeight: ORB)
                    SendSpot(m: m, talk: talk, drafts: m.drafts, off: off)
                }
            }
            .padding(s(1))
            .background(Touch { _ in focus.request() })
            .pane(corner, thick: .menu)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("talkbox")
            if !off && !talk.gone { Pills(m: m, talk: talk) }
        }
        .ink(nil)
        .environment(\.halo, nil)
        .padding(.horizontal, s(3)).padding(.top, s(1)).padding(.bottom, s(1))
    }

    private func attach(_ at: CGRect) {
        let copied = UIPasteboard.general.hasImages
        let photo = Choice(tr("写真"), "image") { Picker.photos(m) { talk.attach($0, $1) } }
        let file = Choice(tr("ファイル"), "paperclip") { Picker.files(m, many: true) { talk.attach($0) } }
        let paste = Choice(tr("画像を貼り付け"), "clipboard") {
            for image in UIPasteboard.general.images ?? [] {
                if let data = image.pngData() { talk.attach(data, tr("貼り付けた画像.png")) }
            }
        }
        layers?.menu(at, [photo, file] + (copied ? [paste] : []), .bottomLeft)
    }
}

private extension Dictionary where Key == String, Value == Any {
    var linked: String { text("url") }
    var reactionGroup: String { text("name") }
}

private struct Caret: View {
    private let label: String
    private let tag: String
    private let tip: String
    private let mark: Badged?
    private let spoken: String
    private let busy: Bool
    private let whole: Bool
    private let place: (CGRect) -> Void
    @Environment(\.look) private var look

    init(_ label: String, _ tag: String, _ tip: String, mark: Badged? = nil, spoken: String? = nil, busy: Bool = false, whole: Bool = false, place: @escaping (CGRect) -> Void) {
        self.label = label
        self.tag = tag
        self.tip = tip
        self.mark = mark
        self.spoken = spoken ?? label
        self.busy = busy
        self.whole = whole
        self.place = place
    }

    var body: some View {
        let _ = look
        Group {
            if whole {
                Side { pressed }.clipShape(RoundedRectangle(cornerRadius: TOUCH / 2, style: .circular))
            } else {
                pressed
            }
        }
        .pane(TOUCH / 2, thick: .menu, inset: false)
    }

    private var pressed: some View {
        Limit(max: whole ? .infinity : 260) {
            HStack(spacing: s(1)) {
                Txt(label, color: C.secondaryText, lines: 1, leading: 1.25)
                if let mark { Mark(mark, named: Mark.roomy).accessibilityHidden(true) }
                if busy { Spinner(rem(0.875)) } else { Icon("chevron-down", size: rem(0.875), tint: C.secondaryText.opacity(0.75)) }
            }
            .padding(.horizontal, Capped.words(u(28)))
            .frame(minHeight: TOUCH)
        }
        .press(tag, label: tip == label ? label : "\(tip): \(spoken)", active: C.pressed, corner: TOUCH / 2, at: place)
    }
}

extension Mobile {
    func levels(_ row: Record, _ own: Connection, _ model: String) -> [(String, String)] {
        guard row.flag("effort") else { return [] }
        return (listed(own)?.depths[model] ?? row.rows("depths")).map { ($0.selfID, $0.text("name")) }
    }

    func depths(_ served: Served) -> [(String, String)] {
        told(served.own) ?? levels(served.row, served.own, served.model)
    }
}

private struct Pills: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let served = talk.served()
        HStack(spacing: s(1.5)) {
            model(served)
            Meter(m: m, talk: talk, usage: talk.usage).fixedSize()
        }
        .wide()
        .padding(.top, s(2.5))
    }

    private func model(_ served: Served) -> some View {
        let label = served.config.map { m.modelName($0, served.model) } ?? (served.name.isEmpty ? tr("サービス") : served.name)
        return Caret(label, "model", tr("モデル"), busy: served.config.flatMap { m.listed($0)?.busy } ?? false, whole: true) { _ in
            m.layers.sheet { layer in ModelSheet(m: m, talk: talk, close: { m.layers.close(layer) }) }
        }
    }
}

private enum SheetPage { case main, tuning, service, models }

struct Again: View {
    let m: Mobile
    @ObservedObject var talk: Talk
    var signIn = ""

    var body: some View {
        VStack(spacing: s(2)) {
            HStack(spacing: s(2)) {
                Btn(tr("もう一度"), "refresh-cw", size: .s, tag: "again", wide: true) { talk.again() }
                Btn(tr("別のサービスで"), "arrow-left-right", size: .s, tag: "again-else", wide: true) { resendElsewhere(m, talk) }
            }
            if m.mirrored && !signIn.isEmpty {
                Btn(tr("ターミナルでサインイン"), "terminal", size: .s, tag: "sign-in", wide: true) { openSignIn() }
            }
        }
    }

    private func openSignIn() {
        m.run { [m, talk, signIn] in
            let made = try await m.send(native("sign_in", ["service": signIn, "bot": talk.bot, "chat": talk.id]))
            m.window.terminal.show(m, made.text("pc"), made.int("terminal"), tr("サインイン", of: "terminal"))
            m.window.go(Place("terminal"))
        }
    }
}

@MainActor private func resendElsewhere(_ m: Mobile, _ talk: Talk) {
    m.layers.sheet { layer in ModelSheet(m: m, talk: talk, resends: true, close: { m.layers.close(layer) }) }
}

private struct ModelSheet: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    var resends = false
    let close: () -> Void
    @State private var page = SheetPage.main
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let served = talk.served()
        VStack(spacing: s(3)) {
            head(served)
            switch page {
            case .main: Scroll(fill: true) { front(served).padding(.horizontal, s(4)).padding(.bottom, s(6)) }
            case .tuning: Scroll(fill: true) { tuning(served).padding(.horizontal, s(4)).padding(.bottom, s(6)) }
            case .service:
                ServicePick(m: m, on: served.id, flat: true) { id in
                    if id == "add" || m.unset(id) { close() } else { page = .main }
                    m.choose(id, talk.seat)
                }
            case .models:
                if let config = served.config {
                    ModelPick(m: m, config: config, on: served.model, flat: true) { pick($0) }
                }
            }
        }
        .onAppear { if let config = served.config { m.listModels(config) } }
    }

    private func head(_ served: Served) -> some View {
        let title = switch page {
        case .main, .models: resends ? tr("別のサービスで") : tr("モデル")
        case .tuning: tunedName(served)
        case .service: tr("サービス")
        }
        return ZStack {
            Txt(title, size: Size.LG, lines: 1).accessibilityAddTraits(.isHeader)
            HStack {
                if page == .main { Btn(icon: "x", size: .s, tip: tr("閉じる"), tag: "dialog-close") { close() } }
                else { Btn(icon: "chevron-left", size: .s, tip: tr("戻る"), tag: "sheet-back") { page = .main } }
                Spacer()
            }
        }
        .padding(.horizontal, s(4))
    }

    private func pick(_ id: String) {
        close()
        var after: (@MainActor () -> Void)?
        if resends { after = { [talk] in talk.again() } }
        talk.seat.model(id, then: after)
    }

    private func tunedName(_ served: Served) -> String { m.knobs(served).isEmpty ? tr("エフォート") : tr("モデルの設定") }

    private func front(_ served: Served) -> some View {
        let tuned = served.ready ? m.tuned(served) : nil
        return VStack(spacing: s(3)) {
            surface { link("sheet-service", tr("サービス"), served.name, mark: served.mark) { page = .service } }
            if let config = served.config { favorites(served, config) }
            if let tuned {
                surface { link("sheet-effort", tunedName(served), tuned) { page = .tuning } }
            }
            if served.config != nil { surface { link("sheet-models", tr("他のモデル"), "") { page = .models } } }
        }
    }

    private func first(_ served: Served, _ config: Connection, _ rows: [Record]) -> [Record] {
        let picks = rows.filter { $0.flag("pick") }
        let shown = picks.isEmpty ? Array(rows.prefix(4)) : picks
        guard !served.model.isEmpty, !shown.contains(where: { $0.selfID == served.model }) else { return shown }
        let chosen = rows.first { $0.selfID == served.model } ?? ["id": served.model, "name": m.modelName(config, served.model)]
        return [chosen] + (picks.isEmpty ? Array(shown.prefix(3)) : picks)
    }

    @ViewBuilder private func favorites(_ served: Served, _ config: Connection) -> some View {
        let rows = m.models(config)
        let shown = first(served, config, rows)
        let list = m.listed(config)
        if let fault = list?.fault, !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).wide() }
        if shown.isEmpty {
            if list?.busy == true { Spinner().padding(s(4)) }
        } else {
            surface {
                ForEach(shown, id: \.selfID) { row in
                    if row.selfID != shown.first?.selfID { Divider() }
                    choice("model:\(row.selfID)", row.text("name"), row.selfID == served.model) {
                        pick(row.selfID)
                    }
                }
            }
        }
    }

    private func tuning(_ served: Served) -> some View {
        let depths = m.depths(served)
        return VStack(spacing: s(3)) {
            if !depths.isEmpty {
                surface {
                    ForEach(Array(depths.indices), id: \.self) { index in
                        if index > 0 { Divider() }
                        choice("effort:\(depths[index].0)", depths[index].1, depths[index].0 == served.effort) {
                            talk.seat.effort(depths[index].0)
                            page = .main
                        }
                    }
                }
            }
            ForEach(m.knobs(served), id: \.selfID) { knob in
                VStack(alignment: .leading, spacing: s(1)) {
                    Quiet(knob.text("name")).padding(.leading, s(4))
                    surface {
                        ForEach(knob.rows("choices"), id: \.selfID) { row in
                            if row.selfID != knob.rows("choices").first?.selfID { Divider() }
                            choice("\(knob.selfID):\(row.selfID)", row.text("name"), row.selfID == knob.text("value")) {
                                talk.seat.param(knob.selfID, row.selfID)
                            }
                        }
                    }
                }
                .wide()
            }
        }
    }

    private func surface<V: View>(@ViewBuilder _ content: () -> V) -> some View {
        VStack(spacing: 0) { content() }
            .wide()
            .background(C.raised)
            .clipShape(RoundedRectangle(cornerRadius: u(22)))
    }

    private func choice(_ tag: String, _ label: String, _ on: Bool, run: @escaping () -> Void) -> some View {
        ViewThatFits(in: .horizontal) {
            strip(tag, label, on, run: run)
            Side { strip(tag, label, on, run: run) }
        }
    }

    private func strip(_ tag: String, _ label: String, _ on: Bool, run: @escaping () -> Void) -> some View {
        HStack(spacing: s(2)) {
            Txt(label, lines: 1).fixedSize().wide()
            if on { Icon("check", size: rem(1.25), tint: C.primary) }
        }
        .padding(.horizontal, s(4)).padding(.vertical, s(2))
        .frame(minHeight: TOUCH + s(2))
        .press(tag, active: C.pressed, on: on, run: run)
    }

    private func link(_ tag: String, _ label: String, _ value: String, mark: Badged? = nil, run: @escaping () -> Void) -> some View {
        HStack(spacing: s(2)) {
            Txt(label, lines: 1).layoutPriority(1)
            Spacer(minLength: s(2))
            if !value.isEmpty { Quiet(value, lines: 1) }
            if let mark { Mark(mark) }
            Icon("chevron-right", size: rem(1), tint: C.mutedText)
        }
        .padding(.horizontal, s(4))
        .frame(minHeight: TOUCH + s(2))
        .press(tag, label: value.isEmpty ? label : "\(label): \(value)", active: C.pressed, run: run)
    }
}

struct PickRow: View {
    let tag: String
    let label: String
    let on: Bool
    var mark: Badged?
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            ZStack { if on { Icon("check", size: rem(1)) } }.frame(width: rem(1))
            Txt(label, lines: 1).wide().layoutPriority(1)
            if let mark { Mark(mark) }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .press(tag, base: on ? C.accent : .clear, active: C.pressed, corner: Round.md, on: on, run: run)
    }
}

private struct PickList<More: View, Content: View>: View {
    @Binding private var find: String
    private let count: Int
    private let more: More
    private let content: (Int) -> Content
    private let flat: Bool
    @State private var limit = 16
    @Environment(\.look) private var look

    init(_ find: Binding<String>, count: Int = 0, flat: Bool = false, @ViewBuilder more: () -> More, @ViewBuilder content: @escaping (Int) -> Content) {
        _find = find
        self.count = count
        self.flat = flat
        self.more = more()
        self.content = content
    }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            HStack(spacing: s(1)) {
                Finder(text: find, tip: tr("検索"), tag: "pick-search") { find = $0 }
                more
            }
            .padding(s(1))
            .bottomLine()
            if flat { Scroll(fill: true) { rows } }
            else { Limit(min: u(280) - 2, high: LIST) { Scroll { rows } } }
        }
        .task(id: count) {
            guard limit < count else { return }
            try? await Task.sleep(nanoseconds: 160_000_000)
            while limit < count, !Task.isCancelled {
                limit += 8
                try? await Task.sleep(nanoseconds: 16_000_000)
            }
        }
        .modifier(Boxed(flat: flat))
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }

    private var rows: some View {
        Side { Spread(least: u(280) - 2) { VStack(alignment: .leading, spacing: 0) { content(limit) }.wide().padding(s(1)) } }.modifier(Sideways())
    }
}

private struct Sideways: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 16.4, *) { content.scrollBounceBehavior(.basedOnSize, axes: .horizontal) } else { content }
    }
}

private struct Boxed: ViewModifier {
    let flat: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        let _ = look
        if flat { content.padding(.horizontal, s(3)) }
        else { content.frame(width: u(280) - 2).background(Touch { _ in }).pane(Round.menu, thick: .menu) }
    }
}

private struct Finder: View {
    let text: String
    let tip: String
    var tag: String? = nil
    let change: (String) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(1)) {
            Icon("search", size: s(3.5), tint: C.mutedText)
            Entry(text, hint: tr("検索"), tip: tip, tag: tag, clear: true, bare: true, change: change)
        }
        .padding(.leading, s(2))
        .frame(minHeight: TOUCH)
    }
}

private struct Heading: View {
    let text: String
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        Quiet(text, lines: 1)
            .padding(.horizontal, s(2)).padding(.bottom, s(1))
            .frame(minHeight: rem(Size.SM * 1.618) + s(2), alignment: .bottomLeading)
            .modifier(Stuck())
    }
}

private struct Stuck: ViewModifier {
    func body(content: Content) -> some View {
        let edge = s(1)
        if #available(iOS 17.0, *) {
            content.visualEffect { view, box in view.offset(x: max(0, edge - box.frame(in: .scrollView(axis: .horizontal)).minX)) }
        } else { content }
    }
}

struct Family: Identifiable {
    let id: String
    var rows: [Record]
    var unset = false

    static func of(_ rows: [Record]) -> [Family] {
        var made: [Family] = []
        for row in rows {
            let name = row.text("group")
            if let at = made.firstIndex(where: { $0.id == name }) { made[at].rows.append(row) } else { made.append(Family(id: name, rows: [row])) }
        }
        return made
    }

    static func front(_ families: [Family], _ limit: Int) -> [Family] {
        var left = limit
        return families.compactMap { family in
            guard left > 0 else { return nil }
            var part = family
            part.rows = Array(family.rows.prefix(left))
            left -= part.rows.count
            return part
        }
    }
}

struct ServicePick: View {
    @ObservedObject var m: Mobile
    let on: String
    var flat = false
    let pick: (String) -> Void
    @State private var find = ""
    @State private var groups: [Record]?

    private var rows: [Record] {
        let word = find.trimmingCharacters(in: .whitespacesAndNewlines)
        return m.services().filter { word.isEmpty || "\(m.called($0)) \($0.text("badge")) \($0.text("group"))".localizedCaseInsensitiveContains(word) }
    }

    var body: some View {
        let rows = self.rows
        let ask = m.shelfAsk()
        let key = line(ask)
        let known = m.shelf.ask == key ? m.shelf.groups : groups
        let shelves = known.map { m.shelved(rows, $0) } ?? []
        PickList($find, count: rows.count, flat: flat, more: { EmptyView() }) { limit in
            ForEach(Family.front(shelves, limit)) { family in
                Heading(family.id)
                ForEach(family.rows, id: \.selfID) { row in
                    PickRow(tag: "service:\(row.selfID)", label: row.flag("signedOut") ? tr("{name}・要サインイン", ["name": m.called(row)]) : m.called(row), on: row.selfID == on, mark: Badged(row)) { pick(row.selfID) }
                }
            }
            if rows.isEmpty { Quiet(tr("見つかりません"), size: Size.SM).padding(s(2)) }
            if m.mirrored && limit >= rows.count { PickRow(tag: "service:add", label: tr("サービスを追加"), on: false) { pick("add") } }
        }
        .modifier(Awaited(ready: known != nil))
        .task(id: key) {
            let next = await m.shelve(ask) ?? groups ?? []
            if !Task.isCancelled { groups = next }
        }
        .loadsPcs(m, when: !m.mirrored)
        .task { await m.findAgents() }
    }
}

struct ModelPick: View {
    @ObservedObject var m: Mobile
    let config: Connection
    let on: String
    var flat = false
    let pick: (String) -> Void
    @State private var find = ""

    private var word: String { find.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var rows: [Record] {
        m.models(config).filter { word.isEmpty || $0.text("name").localizedCaseInsensitiveContains(word) || $0.selfID.localizedCaseInsensitiveContains(word) }
    }

    var body: some View {
        let list = m.listed(config)
        let rows = self.rows
        PickList($find, count: rows.count, flat: flat, more: {
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("モデル一覧を更新"), enabled: m.lists(config), busy: list?.busy ?? false) { m.listModels(config, again: true) }
        }) { limit in
            if let fault = list?.fault, !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).padding(.horizontal, s(3)).padding(.vertical, s(2)).frame(width: u(280) - 2 - s(2), alignment: .leading).modifier(Stuck()) }
            ForEach(Family.front(Family.of(rows), limit)) { family in
                if !family.id.isEmpty { Heading(family.id) }
                ForEach(family.rows, id: \.selfID) { row in
                    let id = row.selfID
                    PickRow(tag: "model:\(id)", label: row.text("name"), on: id == on) { pick(id) }
                }
            }
            if rows.isEmpty && !word.isEmpty { Quiet(tr("見つかりません"), size: Size.SM).padding(s(2)) }
            else if rows.isEmpty && list?.busy == true { Quiet(tr("読み込み中"), size: Size.SM).padding(s(2)) }
            else if rows.isEmpty && (list?.fault ?? "").isEmpty { Quiet(tr("モデルはありません"), size: Size.SM).padding(s(2)) }
        }
        .onAppear { m.listModels(config) }
    }
}

struct ShellSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        Limit(max: CONTROL) {
            Central(row.text("text"), tag: "menu:\(row.selfID)", tip: row.text("name"), wide: true) { rect in
                m.layers.popup(rect) { layer in
                    ShellPick(m: m, remote: m.remote, row: row) { value in
                        m.layers.close(layer)
                        m.put(row, value)
                    }
                }
            }
        }
        .loadsPcs(m)
    }
}

private struct ShellPick: View {
    @ObservedObject var m: Mobile
    @ObservedObject var remote: Remote
    let row: Record
    let pick: (String) -> Void

    var body: some View {
        let value = row.text("value")
        Popover(width: u(280)) {
            PickRow(tag: "shell:auto", label: tr("自動"), on: value.isEmpty) { pick("") }
            ForEach(remote.pcs, id: \.selfID) { pc in
                PcShells(m: m, pc: pc.selfID, name: pc.text("name"), on: pc.selfID == row.text("pc") ? row.text("shell") : nil, pick: pick)
            }
            PickRow(tag: "shell:off", label: tr("使わない"), on: value == "off") { pick("off") }
        }
    }
}

private struct PcShells: View {
    @ObservedObject var m: Mobile
    let pc: String
    let name: String
    let on: String?
    let pick: (String) -> Void
    @StateObject private var link: PcLink

    init(m: Mobile, pc: String, name: String, on: String?, pick: @escaping (String) -> Void) {
        self.m = m
        self.pc = pc
        self.name = name
        self.on = on
        self.pick = pick
        _link = StateObject(wrappedValue: PcLink(m, pc))
    }

    private func choose(_ shell: String, _ name: String) { pick(line(["pc": pc, "shell": shell, "name": name])) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(1)) {
                PickRow(tag: "shell:\(pc)", label: name, on: on == "") { choose("", "") }
                if !link.ready { PcState(link: link).padding(.trailing, s(2)) }
            }
            ForEach(link.shells, id: \.selfID) { shell in
                PickRow(tag: "shell:\(pc):\(shell.selfID)", label: shell.text("name"), on: on == shell.selfID) { choose(shell.selfID, shell.text("name")) }
                    .padding(.leading, s(4))
            }
        }
        .task { await link.follow() }
    }
}

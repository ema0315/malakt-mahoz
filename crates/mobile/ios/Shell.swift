import SwiftUI
import UIKit

struct App: View {
    @ObservedObject var m: Mobile
    @Environment(\.colorScheme) private var scheme
    @Environment(\.dynamicTypeSize) private var letters
    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.accessibilityReduceTransparency) private var solid
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.legibilityWeight) private var weight

    var body: some View {
        let _ = prepare()
        ZStack {
            KeyCommands(m: m)
            Floor()
            if Look.ready { Shown(m: m) } else { hex(scheme == .dark ? "#09090b" : "#f4f3f4").ignoresSafeArea() }
        }
        .environment(\.look, Look.edition)
        .environment(\.mark, line(Look.mark))
        .onChange(of: Look.signature) { _ in m.stage?.rootViewController?.setNeedsStatusBarAppearanceUpdate() }
        .onChange(of: scheme) { _ in m.objectWillChange.send() }
        .onChange(of: letters) { _ in m.objectWillChange.send() }
        .onChange(of: still) { _ in m.objectWillChange.send() }
        .onChange(of: solid) { _ in m.objectWillChange.send() }
        .onChange(of: contrast) { _ in m.objectWillChange.send() }
        .onChange(of: weight) { _ in m.objectWillChange.send() }
        .background(GeometryReader { room in Color.clear.onChange(of: room.size) { _ in m.objectWillChange.send() } }.ignoresSafeArea())
    }

    private func prepare() {
        switch Look.data.text("theme") {
        case "dark": Look.dark = true
        case "light": Look.dark = false
        default: Look.dark = scheme == .dark
        }
        Look.system = UIFontMetrics.default.scaledValue(for: 17, compatibleWith: m.stage?.traitCollection) / 17
        Look.still = still
        Look.solid = solid
        Look.sharp = contrast == .increased
        Look.bold = weight == .bold
        let room = m.stage?.bounds.size ?? UIScreen.main.bounds.size
        (Look.wide, Look.tall) = (room.width, max(room.width, room.height))
    }
}

private struct Shown: View {
    @ObservedObject var m: Mobile
    @State private var ground: Double = 0
    @State private var overhead: Bool?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shut = m.locked || m.pcUnguarded
        Host(m.layers) {
            ZStack {
                paper(!shut)
                if !shut { shell.transition(.identity) }
                ZStack {
                    if shut {
                        ZStack {
                            paper(true)
                            LockScreen(m: m, locked: m.locked)
                        }
                        .transition(.asymmetric(insertion: .identity, removal: .opacity.combined(with: .emerge)))
                    }
                }
                .animation(shut ? nil : quint(0.3), value: shut)
                .allowsHitTesting(shut)
                .accessibilityHidden(!shut)
            }
            .environment(\.floor, 0)
            .onPreferenceChange(Overhead.self) { overhead = $0 }
            .onChange(of: overhead) {
                Look.overhead = $0
                m.stage?.rootViewController?.setNeedsStatusBarAppearanceUpdate()
            }
        }
        .environment(\.floor, shut ? 0 : ground)
        .environment(\.colorScheme, C.deep ? .dark : .light)
    }

    @ViewBuilder private func paper(_ shown: Bool) -> some View {
        C.background.ignoresSafeArea()
        if shown { Backdrop().ignoresSafeArea() }
    }

    private var shell: some View {
        Page(m: m, window: m.window, ground: ground).id(m.window.key).frame(maxWidth: .infinity, maxHeight: .infinity)
            .onPreferenceChange(Ground.self) { ground = $0 }
            .overlay { StopSorting(m: m) }
            .bar(.bottom) {
                VStack(spacing: 0) {
                    if !m.shell.obj("feel").isEmpty { FeelBar(m: m, feel: m.shell.obj("feel")) }
                    TutorialCard(m: m)
                    Dock(m: m, window: m.window, lift: m.lift)
                }
            }
            .bar(.top) {
                TopBar(m: m, window: m.window)
                    .environment(\.floor, ground)
            }
            .overlay { ThreadCover(m: m, window: m.window).id(m.window.key) }
            .overlay { LiftedStop(m.lift) }
    }
}

extension Mobile {
    func back() {
        if layers.back() || locked { return }
        if sorting { endSorting() }
        else if window.menu { window.menu = false }
        else if !window.task.isEmpty { window.task = "" }
        else { window.move(true) }
    }
}

struct LockScreen: View {
    @ObservedObject var m: Mobile
    let locked: Bool
    @State private var greeter: Record?

    var body: some View {
        VStack(spacing: s(3)) {
            AppMark(size: Size.LG, bare: locked && m.lockEnabled)
            if !locked { PcNeedsLock() } else if m.lockEnabled {
                if greeter?.flag("shows") ?? true {
                    LockBot(face: greeter?.obj("face"))
                    Ellipse().fill(C.foreground.opacity(0.1)).frame(width: 58, height: 6).background(Probe(tag: "lock-shadow"))
                }
                Txt(greeting, size: 2, bold: true).multilineTextAlignment(.center).padding(.horizontal, s(4))
                Btn(tr("ロックを解除して続ける"), "fingerprint-pattern", fill: .primary, tag: "unlock", whole: true) { m.authenticate() }
            } else { NeedsLock(m: m) }
            if m.profiles.count > 1 {
                Limit(max: 260) {
                    Btn(m.profiles[m.profile] ?? "", "user", fill: .ghost, tag: "profile", more: true, place: { rect in
                        m.layers.menu(rect, m.orderedProfiles.map { key in
                            Choice(m.profiles[key] ?? "", "", key == m.profile) { m.selectProfile(key) }
                        })
                    })
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .ignoresSafeArea()
        .task(id: m.profile) { greeter = await m.greeter() }
    }
}

extension LockScreen {
    var greeting: String {
        let all = Words.greetings
        return all.isEmpty ? tr("おかえりなさい！") : tr(all[m.greeting % all.count])
    }
}

private struct LockBot: View {
    let face: Record?
    @Environment(\.accessibilityReduceMotion) private var still
    private let size: CGFloat = 102

    var body: some View {
        if still { placed } else {
            TimelineView(.animation(minimumInterval: 1 / 30, paused: false)) { time in
                placed.offset(y: rise(time.date.timeIntervalSinceReferenceDate))
            }
        }
    }

    private var placed: some View {
        look
            .frame(width: size, height: size)
            .background(Probe(tag: "lock-bot"))
            .accessibilityHidden(true)
    }

    private func rise(_ time: TimeInterval) -> CGFloat {
        let turn = time.truncatingRemainder(dividingBy: 2.8) / 1.4
        let part = turn < 1 ? turn : 2 - turn
        let eased = part < 0.5 ? 2 * part * part : 1 - 2 * (1 - part) * (1 - part)
        return size * 0.12 * CGFloat(1 - 2 * eased)
    }

    @ViewBuilder private var look: some View {
        if let face, !face.text("icon").isEmpty { Face(face, size) }
        else if face != nil {
            Circle().fill(C.primary.opacity(0.16))
                .overlay { Icon("bot", size: size * 0.5625, tint: C.primary).rotationEffect(.degrees(-6)) }
        } else { Color.clear }
    }
}

private struct AppMark: View {
    let size: CGFloat
    var bare = false
    @Environment(\.look) private var look
    @Environment(\.mark) private var mark

    var body: some View {
        let _ = (look, mark)
        let icon = bare ? "" : Look.mark.text("appIcon")
        let name = Look.data.flag("appNamed") ? Look.data.text("appName") : ""
        if !icon.isEmpty || !name.isEmpty {
            HStack(spacing: s(2)) {
                if !icon.isEmpty { Icon(icon, size: rem(1.25), tint: hue(Look.mark.text("appTint"), C.foreground)).background(Probe(tag: "app-mark-icon")) }
                if !name.isEmpty { Txt(name, size: size, lines: 1).accessibilityIdentifier("app-mark") }
            }
            .background(Probe(tag: "app-mark-box"))
        }
    }
}

private struct Probe: UIViewRepresentable {
    let tag: String

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        view.accessibilityIdentifier = tag
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {}
}

struct Spot {
    let title: String
    var icon = ""
    var tint: Color? = nil
    var face: Record? = nil

    init(_ title: String, _ icon: String = "", _ tint: Color? = nil, face: Record? = nil) {
        self.title = title
        self.icon = icon
        self.tint = tint
        self.face = face
    }
}

extension Mobile {
    func space(_ id: String) -> Record? { shell.rows("workspaces").first { $0.selfID == id } }

    func bot(_ id: String) -> Record? {
        let rows = shell.rows("bots")
        return rows.first { $0.selfID == id } ?? rows.first { $0.flag("main") }
    }

    func spot(_ window: Window) -> Spot {
        let place = window.place
        switch place.kind {
        case "home": return Spot(tr("ホーム"), "house")
        case "list":
            if place.id == "all" { return Spot(tr("すべてのタスク"), "list-todo") }
            if place.id == "unfiled" { return Spot(tr("未所属のタスク"), "inbox") }
            guard let row = space(place.id) else { return Spot(tr("ワークスペース"), "folder") }
            return Spot(row.text("name"), row.text("icon"), hue(row.text("tint"), C.foreground))
        case "bot":
            guard let row = bot(place.id) else { return Spot("bot", "bot") }
            return Spot(row.text("name"), face: row)
        case "artifact": return Spot(window.title.isEmpty ? tr("アーティファクト") : window.title, "panels-top-left")
        case "terminal": return Spot(tr("ターミナル"), "square-terminal")
        case "browser": return Spot(window.title.isEmpty ? tr("ブラウザ") : window.title, "globe")
        case "timer": return Spot(tr("タイマー"), "alarm-clock")
        case "pomodoro": return Spot(tr("ポモドーロ"), "timer")
        default: return Spot(tr("会話の一覧"), "history")
        }
    }
}

private struct SpotIcon: View {
    let spot: Spot
    let size: CGFloat
    @Environment(\.ink) private var ink

    init(_ spot: Spot, _ size: CGFloat) {
        self.spot = spot
        self.size = size
    }

    var body: some View {
        if let face = spot.face { Face(face, size, round: false) }
        else if !spot.icon.isEmpty { Icon(spot.icon, size: size, tint: spot.tint ?? ink ?? C.foreground) }
    }
}

private struct TopBar: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window

    var body: some View {
        if !(["terminal", "browser"].contains(window.place.kind) && window.task.isEmpty) {
            VStack(spacing: 0) {
                TopRow(m: m, window: window) { HeaderTitle(m: m, window: window) }
                    .frame(height: HEADER)
                Tabs(m: m)
            }
        }
    }
}

private struct HeaderTitle: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let spot = m.spot(window)
        return HStack(spacing: s(2)) {
            if let face = spot.face { Face(face, u(18)) } else if spot.tint != nil { SpotIcon(spot, u(18)) }
            Txt(spot.title, size: Size.BASE, bold: true, lines: 1).accessibilityIdentifier("title").accessibilityAddTraits(.isHeader)
        }
        .padding(.horizontal, Capped.words(BAR))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct TopRow<Middle: View>: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    var terminal: Terminal? = nil
    var page: Browsing? = nil
    @ViewBuilder let middle: () -> Middle
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: 6) {
            Btn(icon: "menu", fill: .ghost, size: .s, tip: tr("メニュー"), on: window.menu) { window.menu.toggle() }
                .modifier(Lone())
            middle()
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(height: BAR)
                .background(Touch(tag: "header", hold: { m.headerMenu($0) }) { _ in })
                .pane(BAR / 2, thick: .menu, inset: false)
            if let terminal { PaneCount(m: m, window: window, terminal: terminal).modifier(Lone()) }
            if window.place.kind == "list" && (window.task.isEmpty || Look.beside && Look.wide >= 700) {
                Btn(icon: "chart-column", fill: .ghost, size: .s, tip: tr("統計")) { m.stats(window.place.id) }.modifier(Lone())
            }
            if m.mirrored { SyncButton(m: m).modifier(Lone()) }
            Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: tr("操作"), tag: "app-menu", busy: busy, place: { rect in
                m.layers.popup(rect, .topRight) { _ in AppMenu(m: m, at: rect, page: page) }
            })
            .pressedWhileBusy()
            .modifier(Lone())
            .overlay {
                Color.clear.frame(width: reach(rem(Big.s.height)), height: reach(rem(Big.s.height)))
                    .overlay(alignment: .topTrailing) { Count(m.shell.int("unread"), small: true).offset(x: 5 - Big.s.margin, y: Big.s.margin - 5) }
                    .allowsHitTesting(false)
            }
        }
        .padding(.horizontal, 6)
        .snug()
    }

    private var busy: Bool { m.talks.values.contains { $0.running } || m.arranging.values.contains { $0.flag("busy") } }
}

private struct PaneCount: View {
    @ObservedObject var m: Mobile
    let window: Window
    @ObservedObject var terminal: Terminal
    @State private var anchor = Anchor()

    var body: some View {
        Btn(String(terminal.panes.count), fill: .ghost, size: .s, tip: tr("タブの一覧"), tag: "pane-list", place: { open($0) })
            .background(Pin(anchor: anchor))
            .onChange(of: m.naming) { naming in
                if naming.hasPrefix("group:") || m.windows.contains(where: { $0.key == naming }) { open(anchor.rect) }
            }
    }

    private func open(_ rect: CGRect) {
        m.layers.popup(rect, .topRight) { _ in PaneList(m: m, window: window, terminal: terminal, strip: terminal.strip) }
    }
}

private struct PaneList: View {
    @ObservedObject var m: Mobile
    let window: Window
    @ObservedObject var terminal: Terminal
    @ObservedObject var strip: Strip
    @State private var seen: Seen?

    private struct Seen: Equatable {
        let index: Int
        let split: Bool
        let active: Int
        let folded: [Int]
    }

    private var now: Seen {
        Seen(index: terminal.index, split: terminal.split, active: m.active, folded: strip.groups.filter { $0.flag("collapsed") }.map { $0.int("id") })
    }

    var body: some View {
        Popover(width: min(s(86), UIScreen.main.bounds.width - 16), gap: s(2)) {
            Tabs(m: m)
            Consoles(m: m, window: window, terminal: terminal, listing: true)
        }
        .onAppear { seen = now }
        .onChange(of: now) { next in
            if let seen, seen.folded == next.folded { m.layers.closeMenus() }
            seen = next
        }
    }
}

private struct Lone: ViewModifier {
    func body(content: Content) -> some View {
        content.frame(width: BAR, height: BAR).background(Touch { _ in }).pane(BAR / 2, thick: .menu, inset: false)
    }
}

private struct PageCells: View {
    let m: Mobile
    @ObservedObject var browsing: Browsing
    let at: CGRect

    var body: some View {
        HStack(spacing: 0) {
            Group {
                Btn(icon: "arrow-left", fill: .ghost, size: .s, tip: tr("戻る"), tag: "browser-back", enabled: browsing.back) { browsing.web.goBack() }
                Btn(icon: "arrow-right", fill: .ghost, size: .s, tip: tr("進む"), tag: "browser-forward", enabled: browsing.forward) { browsing.web.goForward() }
                Btn(icon: "external-link", fill: .ghost, size: .s, tip: tr("ブラウザで開く"), tag: "browser-external", enabled: browsing.page != nil) {
                    m.layers.closeMenus()
                    if let url = browsing.page { m.browse(url.absoluteString) }
                }
                FetchedButton(m: m, fetched: m.fetched)
                Btn(icon: "file-search", fill: .ghost, size: .s, tip: tr("ページの操作"), tag: "browser-menu", enabled: browsing.page != nil, place: { _ in
                    m.layers.closeMenus()
                    browsing.pageMenu(m, at)
                })
            }
            .frame(maxWidth: .infinity)
        }
    }
}

private struct AppMenu: View {
    @ObservedObject var m: Mobile
    let at: CGRect
    var page: Browsing? = nil
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Popover(width: min(s(72), UIScreen.main.bounds.width - 16), gap: s(2)) {
            if let page { PageCells(m: m, browsing: page, at: at) }
            Evenly(gap: s(2)) {
                cell(tr("配色")) {
                    Btn(icon: themes.first { $0.0 == theme }?.2 ?? "monitor", fill: .ghost, size: .s, tip: tr("配色")) {
                        leave { m.layers.menu(at, themes.map { id, name, icon in Choice(name, icon, theme == id) { m.act("theme", ["value": id]) } }, .topRight) }
                    }
                }
                cell(tr("タブを追加")) { Btn(icon: "columns-2", fill: .ghost, size: .s, tip: tr("タブを追加"), run: { leave { m.pickPane() } }) }
                cell("bots") { Btn(icon: "bot", fill: .ghost, size: .s, tip: "bots", busy: busy) { leave { m.toggleBot() } } }
                cell(tr("通知")) {
                    Btn(icon: "bell", fill: .ghost, size: .s, tip: tr("通知")) { leave { m.notices() } }
                        .overlay(alignment: .topTrailing) { Count(m.shell.int("unread"), small: true).offset(x: 5 - Big.s.margin, y: Big.s.margin - 5) }
                }
                cell(tr("プロファイル")) { Btn(icon: "user", fill: .ghost, size: .s, tip: tr("プロファイル")) { leave { m.profileMenu(at) } } }
                cell(tr("設定")) { Btn(icon: "settings", fill: .ghost, size: .s, tip: tr("設定")) { leave { m.settings() } } }
                if page != nil { cell(tr("その他")) { Btn(icon: "menu", fill: .ghost, size: .s, tip: tr("その他"), tag: "header-more") { leave { m.headerMenu(at) } } } }
            }
        }
    }

    private func cell<Content: View>(_ name: String, @ViewBuilder button: () -> Content) -> some View {
        VStack(spacing: 0) {
            button()
            Txt(name, size: Size.XS, align: .center).padding(.horizontal, s(1))
        }
    }

    private func leave(_ then: () -> Void) {
        m.layers.closeMenus()
        then()
    }

    private var theme: String { Look.data.text("theme") }
    private var busy: Bool { m.talks.values.contains { $0.running } || m.arranging.values.contains { $0.flag("busy") } }
    private var themes: [(String, String, String)] {
        [("light", tr("ライト"), "sun"), ("dark", tr("ダーク"), "moon"), ("system", tr("システムに合わせる"), "monitor")]
    }
}

extension Mobile {
    func headerMenu(_ rect: CGRect) {
        var items: [Choice] = []
        if lockEnabled { items.append(Choice(tr("ロックする"), "lock") { [self] in lock() }) }
        items.append(Choice(tr("元に戻す"), "undo-2") { [self] in askUndo(false) })
        items.append(Choice(tr("やり直す"), "redo-2") { [self] in askUndo(true) })
        items.append(Choice(tr("新しいウィンドウ"), "app-window") { [self] in pickPane() })
        items.append(Choice(tr("設定"), "settings") { [self] in settings() })
        items.append(Choice(tr("キー操作"), "keyboard") { [self] in keys() })
        layers.menu(rect, items)
    }

    func whereabouts(_ window: Window) -> String {
        let query = window.place.kind == "list" ? window.query(window.place.id).text("q") : ""
        return [window.name.isEmpty ? "" : spot(window).title, query].filter { !$0.isEmpty }.joined(separator: "　")
    }

    func toggleBot() {
        window.menu = false
        if window.place.kind == "bot" {
            if !window.move(true) { window.go(Place()) }
        } else { window.go(Place("bot", base.text("mainBotId"))) }
    }

    func pickPane() {
        let items = panes()
        layers.dialog(tr("新しいウィンドウ"), tall: true, bare: true) { [self] layer in
            PanePicker(m: self, items: items.map(\.0)) { index, here in
                self.layers.close(layer)
                self.window.menu = false
                if here { self.window.go(items[index].1) } else { self.addWindow(items[index].1) }
            }
        }
    }

    func panes() -> [(Choice, Place)] {
        func open(_ name: String, _ icon: String, _ place: Place, tint: Color? = nil, face: Record? = nil) -> (Choice, Place) {
            (Choice(name, icon, kind: place.preview, tint: tint, face: face) {}, place)
        }
        var items = [
            open(tr("ホーム"), "house", Place()), open(tr("すべてのタスク"), "list-todo", Place("list", "all")), open(tr("未所属"), "inbox", Place("list", "unfiled")),
        ]
        for space in shell.rows("workspaces") {
            items.append(open(space.text("name"), space.text("icon"), Place("list", space.selfID), tint: hue(space.text("tint"), C.foreground)))
        }
        for bot in shell.rows("bots") { items.append(open(bot.text("name"), "", Place("bot", bot.selfID), face: bot)) }
        items.append(open(tr("ターミナル"), "square-terminal", Place("terminal")))
        items.append(open(tr("ブラウザ"), "globe", Place("browser")))
        items.append(open(tr("会話の一覧"), "history", Place("chats")))
        items.append(open(tr("タイマー"), "alarm-clock", Place("timer")))
        items.append(open(tr("ポモドーロ"), "timer", Place("pomodoro")))
        return items
    }
}

private extension Place {
    var preview: String {
        switch kind {
        case "list": return tr("タスク一覧・検索・絞り込み")
        case "bot": return tr("bot との会話・履歴")
        case "terminal": return tr("端末内のコマンド・PC 接続")
        case "browser": return tr("Web ページ・ダウンロード")
        case "chats": return tr("会話を探して開く")
        case "timer": return tr("カウントダウン・ストップウォッチ")
        case "pomodoro": return tr("集中と休憩の繰り返し")
        default: return tr("期限が近いタスク・ワークスペース")
        }
    }
}

private struct PanePicker: View {
    let m: Mobile
    let items: [Choice]
    let open: (Int, Bool) -> Void
    @State private var query = ""

    var body: some View {
        let word = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let rows = items.indices.filter { word.isEmpty || (items[$0].label + items[$0].kind).localizedCaseInsensitiveContains(word) }
        VStack(spacing: s(2)) {
            Scroll(fill: true) {
                VStack(spacing: s(1)) {
                    ForEach(rows, id: \.self) { row($0) }
                    if rows.isEmpty { Quiet(tr("一致する候補がありません")) }
                }.wide().animation(quint(0.16), value: rows)
            }
            Entry(query, hint: tr("カラムを検索"), tag: "pane-search", icon: "search", clear: true) { query = $0 }
        }.padding(.horizontal, s(4))
    }

    private func row(_ index: Int) -> some View {
        let item = items[index]
        return HStack(spacing: s(2)) {
            icon(item, rem(1.1))
            Txt(item.label, lines: 1).wide()
        }
        .padding(.horizontal, s(2)).frame(minHeight: 44)
        .press("menu:" + item.label, label: item.label, active: C.pressed, corner: Round.md, hold: { m.layers.menu($0, menu(index), .free) }) { open(index, false) }
    }

    private func menu(_ index: Int) -> [Choice] {
        [
            Choice(tr("新しいウィンドウで開く"), "app-window") { open(index, false) },
            Choice(tr("今のウィンドウで開く"), "replace") { open(index, true) },
        ]
    }

    @ViewBuilder private func icon(_ item: Choice, _ size: CGFloat) -> some View {
        if let face = item.face { Face(face, size) }
        else { Icon(item.icon, size: size, tint: item.tint ?? C.foreground) }
    }
}

private struct Tabs: View {
    static var height: CGFloat { max(TOUCH, rem(1.8)) }

    @ObservedObject var m: Mobile

    var body: some View {
        if m.windows.count > 1 {
            Side {
                HStack(spacing: 0) {
                    StripRow(m: m, strip: m.strip, gap: 0) { index in if m.windows.indices.contains(index) { TabLabel(m: m, window: m.windows[index], index: index) } }
                    Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("タブを追加"), tag: "tab-add", run: { m.pickPane() }).padding(.horizontal, s(1))
                }
                .padding(4)
            }
            .frame(height: Tabs.height + 8)
            .background(Touch { _ in })
            .pane(Tabs.height / 2 + 4, thick: .menu, inset: false)
            .padding(.horizontal, 6).padding(.bottom, 6)
            .snug()
        }
    }
}

private struct TabLabel: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let index: Int

    var body: some View {
        let on = index == m.active
        let spot = m.spot(window)
        let title = window.name.isEmpty ? spot.title : window.name
        HStack(spacing: s(2)) {
            SpotIcon(spot, rem(0.95))
            Limit(max: 130) {
                Name(m, window.key, title, blank: true) {
                    window.name = $0 == spot.title ? "" : $0
                    m.saveWindows()
                }
            }
            RemoveX(tr("{title} を閉じる", ["title": title]), tag: "tab-close:\(index)") { m.closeWindow(index) }
        }
        .ink(on ? C.accentText : C.mutedText)
        .padding(.leading, s(3))
        .frame(height: Tabs.height)
        .press("tab:\(index)", base: on ? C.accent : .clear, active: C.accent, corner: Tabs.height / 2, on: on, hold: { m.layers.menu($0, menu(), .free) }) { m.select(index) }
    }

    private func menu() -> [Choice] {
        var items = [
            Choice(tr("複製"), "copy") { m.copyWindow(index) },
            Choice(tr("名前を変更"), "pencil") { m.naming = window.key },
        ]
        if index > 0 { items.append(Choice(tr("左へ移動"), "arrow-left") { m.moveWindow(index, index - 1) }) }
        if index < m.windows.count - 1 { items.append(Choice(tr("右へ移動"), "arrow-right") { m.moveWindow(index, index + 1) }) }
        let shells = window.place.tabbed || m.strip.group(window.key) != nil
        if shells { items += [.line] + m.strip.choices(m, tab: window.key) }
        return items + [.line, Choice(tr("閉じる"), "x") { m.closeWindow(index) }]
    }
}

private enum Pulled { case none, layer, task, back, ahead, menu, close }

private struct Page: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let ground: Double
    @State private var slide: CGFloat = 0
    @State private var pulled = Pulled.none
    @State private var beyond: Place?
    @State private var settling = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let place = window.place
        ZStack {
            HStack(spacing: 0) {
                if beside && Look.columns == 3 { MenuPage(m: m, window: window).frame(width: rem(15)) }
                ZStack {
                    ForEach([place] + (beyond.map { $0.page == place.page ? [] : [$0] } ?? []), id: \.page) { shown in
                        inside(shown).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                            .offset(x: shown == place ? across : across + (pulled == .ahead ? Look.wide : -Look.wide))
                            .allowsHitTesting(shown == place).accessibilityHidden(shown != place)
                            .transition(entering)
                    }
                }
                if beside && !window.task.isEmpty {
                    TaskSheet(m: m, window: window, id: window.task).id(window.task)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).leftLine()
                        .accessibilityElement(children: .contain).accessibilityIdentifier("column-task")
                }
            }
            .accessibilityHidden((!beside && !window.task.isEmpty) || window.menu)
            .allowsHitTesting(!window.menu && (beside || window.task.isEmpty))
            .animation(quint(0.16), value: place)
            if !beside && !window.task.isEmpty {
                sheet(window.task).offset(x: pulled == .task ? slide : 0).transition(sliding)
            }
            if window.menu || pulled == .menu {
                shade
                drawer.environment(\.floor, ground)
            }
        }
        .animation(Look.still ? nil : quint(0.2), value: window.menu)
        .animation(quint(window.task.isEmpty ? 0.15 : 0.2), value: window.task.isEmpty)
        .background(Pull(ready: { pulling($0, $1) != .none }, start: start, drag: drag, release: release))
        .transformPreference(Overhead.self) { if window.menu || !window.task.isEmpty { $0 = nil } }
    }

    private var beside: Bool { Look.beside && window.place.kind == "list" && Look.wide >= 700 }

    private var aside: Bool {
        guard window.place.kind == "bot", let bot = m.bot(window.place.id) else { return false }
        let talk = m.talk(bot.selfID, window, chat: window.place.chat)
        return talk.page.isEmpty && (window.listing || talk.branch != nil)
    }

    private var across: CGFloat { pulled == .back || pulled == .ahead ? slide : 0 }

    private func pulling(_ way: Way, _ edge: Bool) -> Pulled {
        if settling { return .none }
        if !m.layers.quiet { return way == .right && edge ? .layer : .none }
        if window.menu { return way == .left ? .close : .none }
        if !window.task.isEmpty { return way == .right ? .task : .none }
        if aside { return .none }
        if way == .right {
            if window.place.kind == "browser" && window.browser.back { return .none }
            return m.pullsBack(window) ? .back : .menu
        }
        if window.place.kind == "browser" && window.browser.forward { return .none }
        return window.ahead.isEmpty ? .none : .ahead
    }

    private func start(_ way: Way, _ edge: Bool) {
        pulled = pulling(way, edge)
        guard pulled == .back || pulled == .ahead else { return }
        dismissKeyboard()
        beyond = beside ? nil : pulled == .back ? window.back.last : window.ahead.last
    }

    private func drag(_ far: CGFloat) {
        switch pulled {
        case .none, .layer: break
        case .task: if !beside { slide = max(0, far) }
        case .back, .menu: if !beside || pulled == .menu { slide = max(0, far) }
        case .ahead: if !beside { slide = min(0, far) }
        case .close: slide = min(0, far)
        }
    }

    private func release(_ far: CGFloat, _ speed: CGFloat) {
        let onward = pulled == .ahead || pulled == .close
        let opens = Fling.opens(onward ? -far : far, onward ? -speed : speed)
        if pulled == .back || pulled == .ahead { return turn(opens) }
        withAnimation(Look.still ? nil : quint(0.2)) {
            if opens {
                switch pulled {
                case .layer: m.back()
                case .task: window.task = ""
                case .menu: window.menu = true
                case .close: window.menu = false
                default: break
                }
            }
            slide = 0
            pulled = .none
        }
    }

    private func turn(_ opens: Bool) {
        let backward = pulled == .back
        let from = window.place
        let target = backward ? window.back.last : window.ahead.last
        let time = Look.still || beyond == nil ? 0 : m.shell.num("backTime", 0.2)
        settling = true
        withAnimation(time == 0 ? nil : quint(time)) { slide = opens && beyond != nil ? (backward ? Look.wide : -Look.wide) : 0 }
        Task {
            try? await Task.sleep(nanoseconds: UInt64(time * 1_000_000_000))
            var still = Transaction()
            still.disablesAnimations = true
            withTransaction(still) {
                if opens, window.place == from, (backward ? window.back.last : window.ahead.last) == target { window.move(backward) }
                slide = 0
                pulled = .none
                beyond = nil
                settling = false
            }
        }
    }

    private func drawn(_ wide: CGFloat) -> CGFloat { min(rem(21), wide * 0.87) }

    private var shade: some View {
        C.overlay.opacity(Double(min(1, max(0, 1 + tucked / drawn(Look.wide)))))
            .contentShape(Rectangle()).onTapGesture { window.menu = false }
            .ignoresSafeArea()
            .transition(.opacity)
    }

    private var tucked: CGFloat {
        let shut: CGFloat = window.menu ? 0 : -drawn(Look.wide) - s(4)
        let moved: CGFloat = pulled == .menu || pulled == .close ? slide : 0
        return min(0, shut + moved)
    }

    private var drawer: some View {
        let width = drawn(Look.wide)
        return MenuPage(m: m, window: window)
            .frame(width: width)
            .background(Touch { _ in }.accessibilityHidden(true))
            .pane(Round.sheet, thick: .menu, scrolls: true, inset: false)
            .padding(s(2))
            .offset(x: tucked)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .transition(Look.still ? .opacity : .offset(x: -width - s(4)))
    }

    private var entering: AnyTransition {
        .asymmetric(insertion: Look.still ? .opacity : .offset(y: 8), removal: .opacity.animation(.linear(duration: 0.06)))
    }

    private var sliding: AnyTransition { Look.still ? .opacity : .move(edge: .trailing) }

    private func sheet(_ id: String) -> some View {
        ZStack {
            Touch { _ in dismissKeyboard() }
            TaskSheet(m: m, window: window, id: id).id(id)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            ZStack {
                C.background
                Backdrop()
            }
            .ignoresSafeArea()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sheet")
    }

    @ViewBuilder private func inside(_ place: Place) -> some View {
        switch place.kind {
        case "list": ListPage(m: m, window: window, scope: place.id)
        case "bot": BotPage(m: m, window: window, place: place)
        case "artifact": ArtifactPage(m: m, window: window, id: place.id)
        case "terminal", "browser": TerminalPage(m: m, window: window)
        case "timer": TimerPage(m: m)
        case "pomodoro": PomodoroPage(m: m)
        case "chats": ChatsPage(m: m, window: window)
        default: HomePage(m: m, window: window)
        }
    }
}

private struct MenuPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @State private var whole = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let place = window.place
        let spaces = open
        let bots = m.shell.rows("bots")
        let first = whole ? Int.max : Int(Look.tall / u(30))
        Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(1)) {
                AppMark(size: Size.BASE).padding(.horizontal, s(3)).padding(.vertical, s(1))
                Heading(name: tr("ウィンドウ", of: "page"), icon: "app-window")
                ForEach(Array(m.windows.enumerated()), id: \.element.key) { index, item in WindowRow(m: m, window: item, index: index) }
                NavLink(tr("新しいウィンドウ"), "plus", tag: "window-new", hold: pinning(.opener)) { m.pickPane() }
                Rectangle().fill(C.border).frame(height: 1).padding(.horizontal, s(3)).padding(.vertical, s(1))
                NavLink(tr("ホーム"), "house", place.kind == "home", hold: pinning(.place(Place()))) { window.go(Place()) }
                NavLink(tr("通知"), "bell", count: m.shell.int("unread"), hold: pinning(.notices)) { m.notices() }
                NavLink(tr("アーティファクト", of: "page"), "panels-top-left", hold: pinning(.artifacts)) { m.artifacts() }
                if !m.drafts.left.isEmpty { NavLink(tr("書きかけ"), "pen", count: m.drafts.left.count, hold: pinning(.drafts)) { m.unfinished() } }
                NavLink(tr("すべてのタスク"), "list-todo", place == Place("list", "all"), hold: pinning(.place(Place("list", "all")))) { window.go(Place("list", "all")) }
                NavLink(tr("未所属"), "inbox", place == Place("list", "unfiled"), hold: pinning(.place(Place("list", "unfiled")))) { window.go(Place("list", "unfiled")) }
                NavLink(tr("チュートリアル"), "circle-question-mark", hold: pinning(.tutorial)) { m.startTutorial() }
                NavLink(tr("スクショ"), "camera", tag: "report-open") { m.report() }
                Heading(name: tr("ワークスペース", of: "page"), icon: "layers", add: tr("ワークスペースを追加"), run: { m.act("new_workspace") { m.naming = $0.selfID } })
                if !spaces.isEmpty {
                    branch { ForEach(spaces.prefix(first), id: \.selfID) { space in
                        SpaceRow(m: m, window: window, space: space, on: place == Place("list", space.selfID), folded: window.folded.contains(space.selfID))
                    } }
                }
                let folded = window.folded.contains("bots")
                Heading(name: "bots", icon: folded ? "chevron-right" : "bot", add: tr("bot を追加"), fold: { withAnimation(quint(0.2)) { window.fold("bots") } }) {
                    m.act("new_bot") { m.naming = $0.selfID }
                }
                if !folded && spaces.count < first {
                    branch { ForEach(bots.prefix(first - spaces.count), id: \.selfID) { bot in
                        BotRow(m: m, window: window, bot: bot, on: place.kind == "bot" && m.bot(place.id)?.selfID == bot.selfID)
                    } }
                }
            }
            .wide()
            .padding(s(3))
            .animation(quint(0.2), value: (m.shell.rows("workspaces") + bots).map(\.selfID))
        }
        .task {
            try? await Task.sleep(nanoseconds: 350_000_000)
            whole = true
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("menu-page")
    }

    private func pinning(_ stop: Stop) -> (CGRect) -> Void { { m.layers.menu($0, [m.pinChoice(stop)], .free) } }

    private var open: [Record] {
        var hidden = Set<String>()
        return m.shell.rows("workspaces").filter { space in
            let buried = hidden.contains(space.text("parent"))
            if buried || window.folded.contains(space.selfID) { hidden.insert(space.selfID) }
            return !buried
        }
    }

    private func branch<V: View>(@ViewBuilder _ content: () -> V) -> some View {
        VStack(alignment: .leading, spacing: s(0.5)) { content() }.wide().padding(.leading, s(2)).leftLine().padding(.leading, s(5))
    }
}

private struct Heading: View {
    let name: String
    let icon: String
    var add = ""
    var fold: (() -> Void)? = nil
    var run: () -> Void = {}
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            if let fold { label.press("group:\(name)", run: fold) } else { label }
            if !add.isEmpty { Btn(icon: "plus", fill: .ghost, size: .s, tip: add, run: run) }
        }
        .padding(.horizontal, s(3)).padding(.top, s(3))
    }

    private var label: some View {
        HStack(spacing: s(2)) {
            Icon(icon, size: rem(0.75), tint: C.mutedText)
            Quiet(name, lines: 1).wide()
        }
        .frame(minHeight: u(20))
    }
}

private struct TreeRow<Inside: View>: View {
    @ObservedObject var m: Mobile
    let id: String
    let tag: String
    let more: String
    let on: Bool
    var tight = u(3.2)
    let menu: (CGRect) -> Void
    let go: () -> Void
    @ViewBuilder let inside: () -> Inside
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let naming = m.naming == id
        let lit = on || naming
        HStack(spacing: s(2)) { inside() }
            .ink(lit ? C.accentText : C.foreground)
            .wide()
            .padding(.leading, s(3)).padding(.trailing, naming ? s(3) : TOUCH).padding(.vertical, naming ? tight : s(2))
            .frame(minHeight: TOUCH)
            .press(tag, base: lit ? C.accent : .clear, active: C.sidebarAccent, corner: Round.md, on: on, hold: menu, run: go)
            .overlay(alignment: .trailing) {
                if !naming { Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: tr("メニュー"), tag: more, place: menu) }
            }
    }
}

private struct WindowRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let index: Int
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let on = index == m.active
        let spot = m.spot(window)
        let title = window.name.isEmpty ? spot.title : window.name
        let under = m.whereabouts(window)
        let closes = m.windows.count > 1
        HStack(spacing: s(2)) {
            SpotIcon(spot, u(18))
            VStack(alignment: .leading, spacing: 0) {
                Name(m, "row:" + window.key, title, blank: true) {
                    window.name = $0 == spot.title ? "" : $0
                    m.saveWindows()
                }
                if !under.isEmpty { Quiet(under, lines: 1) }
            }
            .wide()
        }
        .ink(on ? C.accentText : C.foreground)
        .padding(.leading, s(3)).padding(.trailing, closes ? TOUCH : s(3)).padding(.vertical, s(1))
        .frame(minHeight: 44)
        .press("window:\(index)", base: on ? C.accent : .clear, active: C.sidebarAccent, corner: Round.md, on: on, hold: { m.layers.menu($0, menu(closes), .free) }) {
            m.window.menu = false
            m.select(index)
        }
        .overlay(alignment: .trailing) {
            if closes { RemoveX(tr("{title} を閉じる", ["title": title]), tag: "window-close:\(index)", run: close) }
        }
    }

    private func close() {
        let open = m.window.menu
        withAnimation(index == m.active ? nil : quint(0.2)) { m.closeWindow(index) }
        m.window.menu = open
    }

    private func menu(_ closes: Bool) -> [Choice] {
        var items = [
            Choice(tr("複製"), "copy") {
                m.window.menu = false
                m.copyWindow(index)
            },
            Choice(tr("名前を変更"), "pencil") { m.naming = "row:" + window.key },
            m.pinChoice(window),
        ]
        if index > 0 { items.append(Choice(tr("上へ移動"), "arrow-up") { withAnimation(quint(0.2)) { m.moveWindow(index, index - 1) } }) }
        if index < m.windows.count - 1 { items.append(Choice(tr("下へ移動"), "arrow-down") { withAnimation(quint(0.2)) { m.moveWindow(index, index + 1) } }) }
        if closes { items += [.line, Choice(tr("閉じる"), "x", run: close)] }
        return items
    }
}

private struct BotRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let bot: Record
    let on: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = bot.selfID
        TreeRow(m: m, id: id, tag: "bot:\(id)", more: "bot-menu:\(id)", on: on, tight: u(5.2), menu: { m.menuOf($0, "bot", ["id": id], more: [m.pinChoice(.bot(id))]) }, go: { window.go(Place("bot", id)) }) {
            Face(bot, u(24), busy: m.talks.values.contains { $0.bot == id && $0.running }, round: false)
            Name(m, id, bot.text("name"), boxed: true) { m.act("rename_bot", ["id": id, "text": $0]) }.wide()
        }
        .padding(.leading, s(4))
    }
}

private struct SpaceRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let space: Record
    let on: Bool
    let folded: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = space.selfID
        HStack(spacing: 0) {
            ZStack { if space.flag("children") { caret } }.frame(maxHeight: .infinity).frame(width: u(14), alignment: .trailing)
            TreeRow(
                m: m, id: id, tag: "space:\(id)", more: "space-menu:\(id)", on: on, menu: { m.menuOf($0, "workspace", ["id": id], more: [m.pinChoice(.place(Place("list", id)))]) },
                go: { window.go(Place("list", id)) }
            ) {
                Tinted(icon: space.text("icon"), tint: space.text("tint"), size: u(14))
                Name(m, id, space.text("name"), boxed: true) { m.act("rename_workspace", ["id": id, "text": $0]) }.wide()
                if m.naming != id { SpaceMark(m: m, accounts: m.accounts, space: space) }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.leading, u(12) * CGFloat(space.int("depth")))
    }

    private var caret: some View {
        Icon(folded ? "chevron-right" : "chevron-down", size: rem(0.75), tint: C.mutedText)
            .frame(width: u(22)).frame(maxHeight: .infinity)
            .press("fold:\(space.selfID)", label: folded ? tr("開く") : tr("折りたたむ"), active: C.muted, corner: Round.md) { withAnimation(quint(0.2)) { window.fold(space.selfID) } }
    }
}

private struct Tinted: View {
    let icon: String
    let tint: String
    let size: CGFloat
    @Environment(\.ink) private var ink

    var body: some View { Icon(icon, size: size, tint: hue(tint, ink ?? C.foreground)) }
}

struct Name: View {
    @Environment(\.leaving) private var leaving
    @ObservedObject private var m: Mobile
    private let id: String
    private let name: String
    private let size: CGFloat
    private let bold: Bool
    private let blank: Bool
    private let boxed: Bool
    private let lines: Int?
    private let save: (String) -> Void

    init(
        _ m: Mobile, _ id: String, _ name: String, size: CGFloat = Size.SM, bold: Bool = false, blank: Bool = false, boxed: Bool = false,
        lines: Int? = 1, save: @escaping (String) -> Void
    ) {
        self.m = m
        self.id = id
        self.name = name
        self.size = size
        self.bold = bold
        self.blank = blank
        self.boxed = boxed
        self.lines = lines
        self.save = save
    }

    var body: some View {
        if m.naming == id && !id.isEmpty && !leaving { Naming(m: m, id: id, name: name, size: size, bold: bold, blank: blank, boxed: boxed, save: save) }
        else { Txt(name, size: size, bold: bold, lines: lines) }
    }
}

private struct Naming: View {
    let m: Mobile
    let id: String
    let name: String
    let size: CGFloat
    let bold: Bool
    let blank: Bool
    let boxed: Bool
    let save: (String) -> Void
    @State private var text: String
    @State private var focus = Focus()

    init(m: Mobile, id: String, name: String, size: CGFloat, bold: Bool, blank: Bool, boxed: Bool, save: @escaping (String) -> Void) {
        self.m = m
        self.id = id
        self.name = name
        self.size = size
        self.bold = bold
        self.blank = blank
        self.boxed = boxed
        self.save = save
        _text = State(initialValue: name)
    }

    var body: some View {
        Entry(text, tip: tr("名前"), tag: "name", focus: focus, all: true, bare: !boxed, size: size, bold: bold, leave: done, done: send) { text = $0 }
            .bleed(boxed ? u(8) : 0)
            .onAppear { focus.request() }
    }

    private func send() {
        dismissKeyboard()
        done()
    }

    private func done() {
        guard m.naming == id else { return }
        m.naming = ""
        let next = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if (blank || !next.isEmpty) && next != name { save(next) }
    }
}

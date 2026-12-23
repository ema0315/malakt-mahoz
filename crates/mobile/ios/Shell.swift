import SwiftUI
import UIKit

struct App: View {
    @ObservedObject var m: Mobile
    @Environment(\.colorScheme) private var scheme
    @Environment(\.dynamicTypeSize) private var letters
    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.accessibilityReduceTransparency) private var solid

    var body: some View {
        let _ = prepare()
        ZStack {
            KeyCommands(m: m)
            if Look.ready { Shown(m: m) } else { hex(scheme == .dark ? "#09090b" : "#f4f3f4").ignoresSafeArea() }
        }
        .environment(\.look, Look.signature)
        .onChange(of: Look.signature) { _ in m.stage?.rootViewController?.setNeedsStatusBarAppearanceUpdate() }
        .onChange(of: scheme) { _ in m.objectWillChange.send() }
        .onChange(of: letters) { _ in m.objectWillChange.send() }
        .onChange(of: still) { _ in m.objectWillChange.send() }
        .onChange(of: solid) { _ in m.objectWillChange.send() }
        .background(GeometryReader { room in Color.clear.onChange(of: room.size) { _ in m.objectWillChange.send() } }.ignoresSafeArea())
    }

    private func prepare() {
        switch Look.data.text("theme") {
        case "dark": Look.dark = true
        case "light": Look.dark = false
        default: Look.dark = scheme == .dark
        }
        Look.system = UIFontMetrics.default.scaledValue(for: 17) / 17
        Look.still = still
        Look.solid = solid
        let room = m.stage?.bounds.size ?? UIScreen.main.bounds.size
        (Look.wide, Look.tall) = (room.width, max(room.width, room.height))
    }
}

private struct Shown: View {
    @ObservedObject var m: Mobile
    @State private var ground: Double = 0
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Host(m.layers) {
            ZStack {
                C.background.ignoresSafeArea()
                Backdrop().ignoresSafeArea()
                if m.locked || m.pcUnguarded { LockScreen(m: m).transition(.identity) } else { shell.transition(.identity) }
            }
            .environment(\.floor, 0)
        }
        .environment(\.floor, m.locked || m.pcUnguarded ? 0 : ground)
        .environment(\.colorScheme, C.deep ? .dark : .light)
    }

    private var shell: some View {
        Page(m: m, window: m.window, ground: ground).id(m.window.key).frame(maxWidth: .infinity, maxHeight: .infinity)
            .onPreferenceChange(Ground.self) { ground = $0 }
            .bar(.bottom) { Dock(m: m, window: m.window) }
            .bar(.top) {
                VStack(spacing: 0) {
                    HeaderBar(m: m, window: m.window)
                    Tabs(m: m)
                    MirrorChip(m: m)
                }
                .environment(\.floor, ground)
            }
    }
}

extension Mobile {
    func edgeBack(_ across: CGFloat, _ speed: CGFloat) {
        guard across > 80 || (across > 0 && speed > 500) else { return }
        back(revealMenu: true)
    }

    func back(revealMenu: Bool = false) {
        if layers.back() || locked { return }
        if window.menu { window.menu = false }
        else if !window.task.isEmpty { window.task = "" }
        else if !window.move(true) && revealMenu { window.menu = true }
    }
}

struct LockScreen: View {
    @ObservedObject var m: Mobile

    var body: some View {
        VStack(spacing: s(3)) {
            AppMark(size: Size.LG)
            if !m.locked { PcNeedsLock() } else if m.lockEnabled {
                Txt("ロックされています", size: Size.XL)
                Btn("パスキーで解除", "fingerprint-pattern", fill: .primary, tag: "unlock") { m.authenticate() }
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
    }
}

private struct AppMark: View {
    let size: CGFloat
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let icon = Look.data.text("appIcon")
        let name = Look.data.flag("appNamed") ? Look.data.text("appName") : ""
        if !icon.isEmpty || !name.isEmpty {
            HStack(spacing: s(2)) {
                if !icon.isEmpty { Icon(icon, size: rem(1.25), tint: hue(Look.data.text("appTint"), C.foreground)) }
                if !name.isEmpty { Txt(name, size: size, lines: 1).accessibilityIdentifier("app-mark") }
            }
        }
    }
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
        case "home": return Spot("ホーム", "house")
        case "list":
            if place.id == "all" { return Spot("すべてのタスク", "list-todo") }
            if place.id == "unfiled" { return Spot("未所属のタスク", "inbox") }
            guard let row = space(place.id) else { return Spot("ワークスペース", "folder") }
            return Spot(row.text("name"), row.text("icon"), hue(row.text("tint"), C.foreground))
        case "bot":
            guard let row = bot(place.id) else { return Spot("bot", "bot") }
            return Spot(row.text("name"), face: row)
        case "artifact": return Spot(window.title.isEmpty ? "アーティファクト" : window.title, "panels-top-left")
        case "terminal": return Spot("ターミナル", "square-terminal")
        case "browser": return Spot(window.title.isEmpty ? "ブラウザ" : window.title, "globe")
        case "timer": return Spot("タイマー", "alarm-clock")
        case "pomodoro": return Spot("ポモドーロ", "timer")
        default: return Spot("会話の一覧", "history")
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

private struct HeaderBar: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: 0) {
            title
                .padding(.leading, Capped.buttons).padding(.trailing, Capped.words(BAR))
                .frame(height: BAR)
                .background(Touch(tag: "header", hold: { m.headerMenu($0) }) { _ in })
                .pane(BAR / 2, thick: .menu, inset: false)
            Spacer(minLength: 6)
            Limit(max: Look.wide * 0.52) {
                ViewThatFits(in: .horizontal) {
                    buttons
                    Side { buttons }
                }
            }
            .frame(height: BAR)
            .background(Touch { _ in })
            .pane(BAR / 2, thick: .menu, inset: false)
            .layoutPriority(1)
        }
        .padding(.horizontal, 6)
        .frame(height: HEADER)
    }

    private var buttons: some View {
        HStack(spacing: 1) {
            Btn(icon: themes.first { $0.0 == theme }?.2 ?? "monitor", fill: .ghost, size: .s, tip: "配色", place: { rect in
                m.layers.menu(rect, themes.map { id, name, icon in Choice(name, icon, theme == id) { m.act("theme", ["value": id]) } }, .topRight)
            })
            Btn(icon: "columns-2", fill: .ghost, size: .s, tip: "タブを追加", run: { m.pickPane() })
            Btn(icon: "bot", fill: .ghost, size: .s, tip: "bots", busy: busy) { m.toggleBot() }
            Btn(icon: "bell", fill: .ghost, size: .s, tip: "通知") { m.notices() }
                .overlay(alignment: .topTrailing) { Count(m.shell.int("unread"), small: true).offset(x: 5, y: -5) }
            Btn(icon: "user", fill: .ghost, size: .s, tip: "プロファイル", place: { m.profileMenu($0) })
            Btn(icon: "settings", fill: .ghost, size: .s, tip: "設定") { m.settings() }
        }
        .padding(.horizontal, Capped.buttons)
    }

    private var title: some View {
        let spot = m.spot(window)
        return HStack(spacing: s(2)) {
            Btn(icon: "menu", fill: .ghost, size: .s, tip: "メニュー", on: window.menu) { window.menu.toggle() }.padding(.trailing, -s(1))
            MainStar()
            if spot.tint != nil || spot.face != nil { SpotIcon(spot, u(18)) }
            Txt(spot.title, size: Size.BASE, bold: true, lines: 1).accessibilityIdentifier("title").accessibilityAddTraits(.isHeader)
        }
    }

    private var theme: String { Look.data.text("theme") }
    private var busy: Bool { m.talks.values.contains { $0.running } || m.arranging.values.contains("") }
    private var themes: [(String, String, String)] {
        [("light", "ライト", "sun"), ("dark", "ダーク", "moon"), ("system", "システムに合わせる", "monitor")]
    }
}

extension Mobile {
    func headerMenu(_ rect: CGRect) {
        var items: [Choice] = []
        if lockEnabled { items.append(Choice("ロックする", "lock") { [self] in lock() }) }
        items.append(Choice("元に戻す", "undo-2") { [self] in undo() })
        if !window.ahead.isEmpty { items.append(Choice("進む", "arrow-right") { [self] in window.move(false) }) }
        items.append(Choice("新しいウィンドウ", "app-window") { [self] in pickPane() })
        items.append(Choice("設定", "settings") { [self] in settings() })
        items.append(Choice("キー操作", "keyboard") { [self] in keys() })
        layers.menu(rect, items)
    }

    func toggleBot() {
        window.menu = false
        if window.place.kind == "bot" {
            if !window.move(true) { window.go(Place()) }
        } else { window.go(Place("bot", base.text("mainBotId"))) }
    }

    func pickPane() {
        let items = panes()
        layers.dialog("新しいウィンドウ", tall: true, bare: true) { [self] layer in
            PanePicker(items: items.map(\.0)) { index, here in
                self.layers.close(layer)
                self.window.menu = false
                if here { self.window.go(items[index].1) } else { self.addWindow(items[index].1) }
            }
        }
    }

    private func panes() -> [(Choice, Place)] {
        func open(_ name: String, _ icon: String, _ place: Place, tint: Color? = nil, face: Record? = nil) -> (Choice, Place) {
            (Choice(name, icon, kind: place.preview, tint: tint, face: face) {}, place)
        }
        var items = [
            open("ホーム", "house", Place()), open("すべてのタスク", "list-todo", Place("list", "all")), open("未所属", "inbox", Place("list", "unfiled")),
        ]
        for space in shell.rows("workspaces") {
            items.append(open(space.text("name"), space.text("icon"), Place("list", space.selfID), tint: hue(space.text("tint"), C.foreground)))
        }
        for bot in shell.rows("bots") { items.append(open(bot.text("name"), "", Place("bot", bot.selfID), face: bot)) }
        items.append(open("ターミナル", "square-terminal", Place("terminal")))
        items.append(open("ブラウザ", "globe", Place("browser")))
        items.append(open("会話の一覧", "history", Place("chats")))
        items.append(open("タイマー", "alarm-clock", Place("timer")))
        items.append(open("ポモドーロ", "timer", Place("pomodoro")))
        return items
    }
}

private extension Place {
    var preview: String {
        switch kind {
        case "list": return "タスク一覧・検索・絞り込み"
        case "bot": return "bot との会話・履歴"
        case "terminal": return "端末内のコマンド・PC 接続"
        case "browser": return "Web ページ・ダウンロード"
        case "chats": return "会話を探して開く"
        case "timer": return "カウントダウン・ストップウォッチ"
        case "pomodoro": return "集中と休憩の繰り返し"
        default: return "期限が近いタスク・ワークスペース"
        }
    }
}

private struct PanePicker: View {
    let items: [Choice]
    let open: (Int, Bool) -> Void
    @State private var query = ""
    @State private var selection: Int?

    var body: some View {
        let word = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let rows = items.indices.filter { word.isEmpty || (items[$0].label + items[$0].kind).localizedCaseInsensitiveContains(word) }
        let current = selection.flatMap { rows.contains($0) ? $0 : nil } ?? rows.first
        VStack(spacing: s(2)) {
            Scroll(fill: true) {
                VStack(spacing: s(1)) {
                    ForEach(rows, id: \.self) { index in
                        row(index, current == index)
                    }
                    if rows.isEmpty { Quiet("一致する候補がありません") }
                }.wide()
            }
            if let current {
                let item = items[current]
                HStack(spacing: s(2)) {
                    icon(item, rem(1.6))
                    VStack(alignment: .leading, spacing: s(1)) {
                        Txt(item.label, bold: true, lines: 1).wide().accessibilityIdentifier("pane-preview")
                        Quiet(item.kind, lines: 2)
                    }
                }.padding(s(2)).pane()
            }
            HStack(spacing: s(2)) {
                Entry(query, hint: "カラムを検索", tag: "pane-search", icon: "search", clear: true) { query = $0 }
                Btn(icon: "replace", tip: "今のウィンドウで開く", tag: "pane-here", enabled: current != nil) {
                    if let current { open(current, true) }
                }
                Btn("開く", fill: .primary, tag: "pane-open", enabled: current != nil) {
                    if let current { open(current, false) }
                }
            }
        }.padding(.horizontal, s(4))
    }

    private func row(_ index: Int, _ on: Bool) -> some View {
        let item = items[index]
        return HStack(spacing: s(2)) {
            icon(item, rem(1.1))
            Txt(item.label, lines: 1).wide()
            if on { Icon("check", size: rem(1), tint: C.primary) }
        }
        .padding(.horizontal, s(2)).frame(minHeight: 44)
        .press("menu:" + item.label, label: item.label, base: on ? C.accent : .clear, active: C.pressed, corner: Round.md, on: on) { selection = index }
    }

    @ViewBuilder private func icon(_ item: Choice, _ size: CGFloat) -> some View {
        if let face = item.face { Face(face, size) }
        else { Icon(item.icon, size: size, tint: item.tint ?? C.foreground) }
    }
}

private struct Tabs: View {
    static var height: CGFloat { max(32, rem(1.8)) }

    @ObservedObject var m: Mobile

    var body: some View {
        if m.windows.count > 1 {
            Side {
                HStack(spacing: 0) {
                    ForEach(Array(m.windows.enumerated()), id: \.element.key) { index, window in TabLabel(m: m, window: window, index: index) }
                    Btn(icon: "plus", fill: .ghost, size: .s, tip: "タブを追加", tag: "tab-add", run: { m.pickPane() }).padding(.horizontal, s(1))
                }
                .padding(4)
            }
            .frame(height: Tabs.height + 8)
            .background(Touch { _ in })
            .pane(Tabs.height / 2 + 4, thick: .menu, inset: false)
            .padding(.horizontal, 6).padding(.bottom, 6)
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
            RemoveX("\(title) を閉じる", tag: "tab-close:\(index)") { m.closeWindow(index) }
        }
        .ink(on ? C.accentText : C.mutedText)
        .padding(.leading, s(3)).padding(.trailing, s(1))
        .frame(height: Tabs.height)
        .press("tab:\(index)", base: on ? C.accent : .clear, active: C.accent, corner: Tabs.height / 2, on: on, hold: { m.layers.menu($0, menu(), .free) }) { m.select(index) }
    }

    private func menu() -> [Choice] {
        var items = [
            Choice("複製", "copy") { m.copyWindow(index) },
            Choice("名前を変更", "pencil") { m.naming = window.key },
        ]
        if index > 0 { items.append(Choice("左へ移動", "arrow-left") { m.moveWindow(index, index - 1) }) }
        if index < m.windows.count - 1 { items.append(Choice("右へ移動", "arrow-right") { m.moveWindow(index, index + 1) }) }
        return items + [.line, Choice("閉じる", "x") { m.closeWindow(index) }]
    }
}

private struct Page: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let ground: Double
    @State private var slide: CGFloat = 0
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let place = window.place
        let beside = Look.beside && place.kind == "list" && Look.wide >= 700
        ZStack {
            HStack(spacing: 0) {
                if beside && Look.columns == 3 { MenuPage(m: m, window: window).frame(width: rem(15)) }
                ZStack {
                    inside(place).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).id(place).transition(entering)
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
                sheet(window.task).offset(x: slide).transition(sliding)
            }
            if window.menu || (slide > 0 && canReveal) {
                shade
                drawer.environment(\.floor, ground)
            }
        }
        .animation(Look.still ? nil : quint(0.2), value: window.menu)
        .animation(quint(window.task.isEmpty ? 0.15 : 0.2), value: window.task.isEmpty)
        .background(EdgePan(edge: .left, drag: drag, release: release))
        .background(EdgePan(edge: .right) { across, speed in
            if m.layers.quiet && window.task.isEmpty && !window.menu && !turning(false) && (across < -80 || speed < -500) { window.move(false) }
        })
    }

    private func turning(_ backward: Bool) -> Bool { window.place.kind == "browser" && (backward ? window.browser.back : window.browser.forward) }

    private var canReveal: Bool { window.task.isEmpty && window.back.isEmpty && !window.menu && m.layers.quiet }

    private func drawn(_ wide: CGFloat) -> CGFloat { min(rem(21), wide * 0.87) }

    private var shade: some View {
        C.overlay.opacity(window.menu ? 1 : min(1, slide / max(drawn(Look.wide), 1)))
            .contentShape(Rectangle()).onTapGesture { window.menu = false }
            .ignoresSafeArea()
            .transition(.opacity)
    }

    private var drawer: some View {
        let width = drawn(Look.wide)
        return MenuPage(m: m, window: window)
            .frame(width: width)
            .background(Touch { _ in }.accessibilityHidden(true))
            .pane(Round.sheet, thick: .menu, scrolls: true, inset: false)
            .padding(s(2))
            .offset(x: window.menu ? 0 : min(0, slide - width - s(4)))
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

    private func drag(_ across: CGFloat) {
        if turning(true) && window.task.isEmpty && !window.menu && m.layers.quiet { return }
        if m.layers.quiet && (!window.task.isEmpty || (canReveal && !Look.still)) { slide = max(0, across) }
    }

    private func release(_ across: CGFloat, _ speed: CGFloat) {
        if turning(true) && window.task.isEmpty && !window.menu && m.layers.quiet { return }
        withAnimation(Look.still ? nil : quint(0.2)) {
            m.edgeBack(across, speed)
            slide = 0
        }
    }

    @ViewBuilder private func inside(_ place: Place) -> some View {
        switch place.kind {
        case "list": ListPage(m: m, window: window, scope: place.id)
        case "bot": BotPage(m: m, window: window, place: place)
        case "artifact": ArtifactPage(m: m, window: window, id: place.id)
        case "terminal": TerminalPage(m: m, window: window)
        case "browser": BrowserPage(m: m, window: window)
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
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let place = window.place
        Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(1)) {
                AppMark(size: Size.BASE).padding(.horizontal, s(3)).padding(.vertical, s(1))
                NavLink("ホーム", "house", place.kind == "home") { window.go(Place()) }
                NavLink("通知", "bell", count: m.shell.int("unread")) { m.notices() }
                NavLink("アーティファクト", "panels-top-left") { m.artifacts() }
                if !m.drafts.left.isEmpty { NavLink("書きかけ", "pen", count: m.drafts.left.count) { m.unfinished() } }
                NavLink("すべてのタスク", "list-todo", place == Place("list", "all")) { window.go(Place("list", "all")) }
                NavLink("未所属", "inbox", place == Place("list", "unfiled")) { window.go(Place("list", "unfiled")) }
                Heading(name: "ワークスペース", icon: "layers", add: "ワークスペースを追加") { m.act("new_workspace") { m.naming = $0.selfID } }
                let spaces = open
                if !spaces.isEmpty {
                    branch { ForEach(spaces, id: \.selfID) { space in
                        SpaceRow(m: m, window: window, space: space, on: place == Place("list", space.selfID), folded: window.folded.contains(space.selfID))
                    } }
                }
                let folded = window.folded.contains("bots")
                Heading(name: "bots", icon: folded ? "chevron-right" : "bot", add: "bot を追加", fold: { window.fold("bots") }) {
                    m.act("new_bot") { m.naming = $0.selfID }
                }
                if !folded {
                    branch { ForEach(m.shell.rows("bots"), id: \.selfID) { bot in
                        BotRow(m: m, window: window, bot: bot, on: place.kind == "bot" && m.bot(place.id)?.selfID == bot.selfID)
                    } }
                }
            }
            .wide()
            .padding(s(3))
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("menu-page")
    }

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
    let add: String
    var fold: (() -> Void)? = nil
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            if let fold { label.press("group:\(name)", run: fold) } else { label }
            Btn(icon: "plus", fill: .ghost, size: .s, tip: add, run: run)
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
            .padding(.leading, s(3)).padding(.trailing, naming ? s(3) : u(32)).padding(.vertical, naming ? tight : s(2))
            .press(tag, base: lit ? C.accent : .clear, active: C.sidebarAccent, corner: Round.md, on: on, hold: menu, run: go)
            .overlay(alignment: .trailing) {
                if !naming { Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: "メニュー", tag: more, place: menu).padding(.trailing, u(4)) }
            }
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
        TreeRow(m: m, id: id, tag: "bot:\(id)", more: "bot-menu:\(id)", on: on, tight: u(5.2), menu: { m.menuOf($0, "bot", ["id": id]) }, go: { window.go(Place("bot", id)) }) {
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
                m: m, id: id, tag: "space:\(id)", more: "space-menu:\(id)", on: on, menu: { m.menuOf($0, "workspace", ["id": id]) },
                go: { window.go(Place("list", id)) }
            ) {
                Tinted(icon: space.text("icon"), tint: space.text("tint"), size: u(14))
                Name(m, id, space.text("name"), boxed: true) { m.act("rename_workspace", ["id": id, "text": $0]) }.wide()
                if m.naming != id && !space.isNull("synced") { Icon("refresh-cw", size: s(3.5), tint: C.mutedText) }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.leading, u(12) * CGFloat(space.int("depth")))
    }

    private var caret: some View {
        Icon(folded ? "chevron-right" : "chevron-down", size: rem(0.75), tint: C.mutedText)
            .frame(width: u(22)).frame(maxHeight: .infinity)
            .press("fold:\(space.selfID)", label: folded ? "開く" : "折りたたむ", active: C.muted, corner: Round.md) { window.fold(space.selfID) }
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
    @ObservedObject private var m: Mobile
    private let id: String
    private let name: String
    private let size: CGFloat
    private let bold: Bool
    private let blank: Bool
    private let boxed: Bool
    private let save: (String) -> Void

    init(
        _ m: Mobile, _ id: String, _ name: String, size: CGFloat = Size.SM, bold: Bool = false, blank: Bool = false, boxed: Bool = false,
        save: @escaping (String) -> Void
    ) {
        self.m = m
        self.id = id
        self.name = name
        self.size = size
        self.bold = bold
        self.blank = blank
        self.boxed = boxed
        self.save = save
    }

    var body: some View {
        if m.naming == id && !id.isEmpty { Naming(m: m, id: id, name: name, size: size, bold: bold, blank: blank, boxed: boxed, save: save) }
        else { Txt(name, size: size, bold: bold, lines: 1) }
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
        Entry(text, tip: "名前", tag: "name", focus: focus, all: true, bare: !boxed, size: size, bold: bold, leave: done, done: done) { text = $0 }
            .bleed(boxed ? u(8) : 0)
            .onAppear { focus.request() }
    }

    private func done() {
        guard m.naming == id else { return }
        m.naming = ""
        let next = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if (blank || !next.isEmpty) && next != name { save(next) }
    }
}

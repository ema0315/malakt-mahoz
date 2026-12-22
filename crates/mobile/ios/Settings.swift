import SwiftUI
import UIKit
import WebKit

var CONTROL: CGFloat { u(220) }
private var PAGES: CGFloat { u(760) }
private let unnamed: Set<String> = ["themes", "layouts", "people", "keys", "plugins"]
private let broad: Set<String> = [
    "bots", "service", "custom", "server", "model", "agent", "rule", "routine", "schedule", "catch", "caught",
    "keyless", "http", "devices", "calendar", "reminders", "caldav", "area", "pattern",
]
private let gathered: Set<String> = ["AlertTimed", "AlertDate", "AlertHour"]
private let android: Set<String> = ["resident", "boot_alerts"]
private let owned = ["AiCatchOs": "ほかのアプリの通知を貼り付けて取り込む"]

extension Mobile {
    func settings(_ section: String = "", _ about: String = "") {
        layers.dialog("設定", width: u(860), tall: true, bare: true) { [self] layer in
            SettingsFrame(m: self, section: section, about: about) { [self] in layers.close(layer) }
        }
    }

    fileprivate func fits(_ row: Record, _ served: Served) -> Bool {
        let kind = served.kind
        let look = row.text("look")
        if android.contains(look) { return false }
        switch look {
        case "lock_now": return lockEnabled
        case "custom": return kind == "custom"
        case "server": return kind == "local"
        case "plan": return kind == "plan"
        case "key": return ["api", "custom", "local"].contains(kind)
        case "agent": return agents.contains(kind)
        case "effort": return served.row.flag("effort") || listed(served.own)?.efforts.isEmpty == false
        case "coordinator": return !agents.contains(kind)
        default: break
        }
        switch row.selfID {
        case "AutoLock", "LockedNotices": return lockEnabled
        case "AiUsageShell": return kind == "plan"
        default: return true
        }
    }

    fileprivate func pagesOf(_ shown: Record, _ seat: Seat) -> [Record] {
        let served = seat.served()
        return shown.rows("pages").compactMap { page in
            let sections = page.rows("sections").compactMap { section -> Record? in
                let rows = section.rows("rows").filter { fits($0, served) }
                return rows.isEmpty ? nil : section.with(["rows": rows])
            }
            return sections.isEmpty ? nil : page.with(["sections": sections])
        }
    }

    func put(_ row: Record, _ value: Any?, then: @escaping (Record) -> Void = { _ in }) {
        let put = row.obj("put")
        let key = row.text("field").isEmpty ? row.selfID : row.text("field")
        act("put", ["kind": put.text("kind"), "id": put.text("id"), "key": key, "value": value], then: then)
    }
}

private struct Slot: Identifiable {
    enum Kind { case page, section, card }

    let kind: Kind
    let row: Record
    let page: Int
    let first: Bool

    var id: String {
        switch kind {
        case .page: return "page:\(row.selfID)"
        case .section: return "section:\(row.selfID)"
        case .card: return "card:\(row.selfID)"
        }
    }
}

private func slots(_ pages: [Record], titled: Bool = true) -> [Slot] {
    var made: [Slot] = []
    for (index, page) in pages.enumerated() {
        let sections = page.rows("sections")
        if titled { made.append(Slot(kind: .page, row: page, page: index, first: index == 0)) }
        for section in sections {
            if sections.count > 1 || section.text("name") != page.text("name") { made.append(Slot(kind: .section, row: section, page: index, first: false)) }
            made.append(Slot(kind: .card, row: section, page: index, first: false))
        }
    }
    return made
}

private struct SettingsFrame: View {
    @ObservedObject var m: Mobile
    let section: String
    let about: String
    let close: () -> Void
    @State private var find = ""

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { all in
            Reading(m, screen("settings", ["q": find.trimmingCharacters(in: .whitespacesAndNewlines)])) { shown in
                SettingsBody(m: m, all: all, shown: shown, about: about, close: close, find: $find, aimed: section)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

private final class Spots {
    var rects: [String: CGRect] = [:]
    var goal = ""
    var until = Date.distantPast
}

private struct SettingsBody: View {
    @ObservedObject var m: Mobile
    let all: Record
    let shown: Record
    let about: String
    let close: () -> Void
    @Binding var find: String
    @State var aimed: String
    @State private var page = 0
    @State private var spots = Spots()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let seat = Seat(m: m)
        let pages = m.pagesOf(shown, seat)
        let slots = slots(pages)
        GeometryReader { room in
            let wide = room.size.width >= PAGES
            ScrollViewReader { reader in
                HStack(spacing: 0) {
                    rail(pages, wide) { jump(reader, "page:\($0)") }.frame(width: (wide ? u(180) : u(36)) + s(6))
                    VStack(alignment: .leading, spacing: 0) {
                        Entry(find, hint: "設定を検索", icon: "search", clear: true) { find = $0 }
                            .padding(EdgeInsets(top: 0, leading: s(5), bottom: s(2), trailing: s(4)))
                        list(reader, seat, slots, room.size.height)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .leftLine()
                }
                .task(id: slots.count) { aim(reader, slots) }
            }
        }
    }

    private func rail(_ pages: [Record], _ wide: Bool, _ go: @escaping (String) -> Void) -> some View {
        let now = pages.indices.contains(page) ? pages[page].selfID : ""
        return Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(1)) {
                ForEach(all.rows("pages"), id: \.selfID) { row in
                    let id = row.selfID
                    let hit = pages.contains { $0.selfID == id }
                    PageLink(row: row, on: now == id, hit: hit, wide: wide) { if hit { go(id) } }
                }
            }
            .padding(.leading, s(4)).padding(.trailing, s(2))
        }
    }

    private func list(_ reader: ScrollViewProxy, _ seat: Seat, _ slots: [Slot], _ high: CGFloat) -> some View {
        Scroll(fill: true) {
            LazyVStack(alignment: .leading, spacing: 0) {
                if slots.isEmpty { Quiet("見つかりません。", size: Size.SM) }
                ForEach(slots) { slot in
                    SlotView(m: m, seat: seat, slot: slot, about: about, close: close)
                        .background(GeometryReader { spot in follow(reader, slot, spot.frame(in: .named("settings")), slots, high) })
                        .id(slot.id)
                }
            }
            .padding(EdgeInsets(top: 0, leading: s(5), bottom: s(4), trailing: s(4)))
        }
        .coordinateSpace(name: "settings")
        .simultaneousGesture(DragGesture(minimumDistance: 4).onChanged { _ in spots.goal = "" })
        .accessibilityIdentifier("settings")
    }

    private func follow(_ reader: ScrollViewProxy, _ slot: Slot, _ rect: CGRect, _ slots: [Slot], _ high: CGFloat) -> some View {
        Color.clear
            .onAppear { note(reader, slot, rect, slots, high) }
            .onChange(of: rect) { note(reader, slot, $0, slots, high) }
            .onDisappear { spots.rects[slot.id] = nil }
    }

    private func note(_ reader: ScrollViewProxy, _ slot: Slot, _ rect: CGRect, _ slots: [Slot], _ high: CGFloat) {
        spots.rects[slot.id] = rect
        guard let last = slots.last else { return }
        if !spots.goal.isEmpty { reach(reader, last, high) }
        let ended = (spots.rects[last.id]?.maxY ?? .infinity) <= high - rem(2)
        let top = slots.first { (spots.rects[$0.id]?.maxY ?? -1) > 8 }
        let next = ended ? last.page : top?.page ?? 0
        if next != page { page = next }
    }

    private func reach(_ reader: ScrollViewProxy, _ last: Slot, _ high: CGFloat) {
        guard Date() < spots.until else {
            spots.goal = ""
            return
        }
        let top = spots.rects[spots.goal]?.minY ?? .infinity
        let bottom = spots.rects[last.id]?.maxY ?? .infinity
        guard top < -8 || (top > 8 && bottom > high) else { return }
        let goal = spots.goal
        DispatchQueue.main.async { if spots.goal == goal { reader.scrollTo(goal, anchor: .top) } }
    }

    private func jump(_ reader: ScrollViewProxy, _ key: String) {
        spots.goal = key
        spots.until = Date(timeIntervalSinceNow: 3)
        reader.scrollTo(key, anchor: .top)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { if spots.goal == key { reader.scrollTo(key, anchor: .top) } }
    }

    private func aim(_ reader: ScrollViewProxy, _ slots: [Slot]) {
        guard !aimed.isEmpty, let slot = slots.first(where: { ["page:\(aimed)", "section:\(aimed)", "card:\(aimed)"].contains($0.id) }) else { return }
        aimed = ""
        jump(reader, slot.id)
    }
}

private struct PageLink: View {
    let row: Record
    let on: Bool
    let hit: Bool
    let wide: Bool
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let tag = "page-nav:\(row.selfID)"
        ZStack {
            if wide { NavLink(row.text("name"), row.text("icon"), on, tag: tag, run: run) } else {
                Icon(row.text("icon"), size: u(14), tint: on ? C.accentText : C.foreground).frame(width: u(36), height: u(36))
                    .press(tag, label: row.text("name"), enabled: hit, base: on ? C.accent : .clear, active: C.accent, corner: Round.md, on: on, run: run)
            }
        }
        .opacity(hit ? 1 : 0.4)
    }
}

private struct SlotView: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let slot: Slot
    let about: String
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let name = slot.row.text("name")
        switch slot.kind {
        case .page:
            Txt(name, size: Size.XL).accessibilityAddTraits(.isHeader)
                .padding(EdgeInsets(top: slot.first ? 0 : s(2), leading: s(1), bottom: s(3), trailing: s(1)))
        case .section:
            HStack(spacing: s(2)) {
                Icon(slot.row.text("icon"), size: rem(0.875), tint: C.mutedText)
                Quiet(name, size: Size.BASE, lines: 1)
            }
            .padding(.horizontal, s(1)).padding(.bottom, s(2))
        case .card:
            let rows = slot.row.rows("rows")
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.selfID) { at, row in
                    SettingRow(m: m, seat: seat, row: row, first: at == 0, about: about, close: close)
                }
            }
            .padding(.horizontal, s(4))
            .panel(glass(C.popover), C.border.opacity(0.6), Round.lg)
            .padding(.bottom, s(6))
        }
    }
}

struct SettingsPanel: View {
    @ObservedObject var m: Mobile
    let page: String
    let seat: Seat

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { shown in
            Scroll(fill: true) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(slots(m.pagesOf(shown, seat).filter { $0.selfID == page }, titled: false)) { slot in
                        SlotView(m: m, seat: seat, slot: slot, about: "", close: {})
                    }
                }
                .padding(s(3))
            }
            .accessibilityIdentifier("settings")
        }
    }
}

private struct SettingRow: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record
    let first: Bool
    let about: String
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let kind = row.text("look")
        let id = row.selfID
        ZStack(alignment: .topLeading) {
            if unnamed.contains(kind) { control.wide() }
            else if broad.contains(kind) || gathered.contains(id) {
                VStack(alignment: .leading, spacing: s(3)) {
                    HStack(spacing: s(2)) {
                        label.wide()
                        if gathered.contains(id) && row.flag("changed") { Reset { m.put(row, row.text("standard")) } }
                    }
                    control.wide()
                }
            } else { Split { label } control: { control } }
        }
        .padding(.vertical, s(4))
        .padding(.leading, row.flag("nested") ? s(6) : 0)
        .wide()
        .overlay(alignment: .top) { if !first { Rule(color: C.border.opacity(0.6)) } }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("setting:\(id)")
    }

    private var label: some View {
        let note = owned[row.selfID] ?? row.text("note")
        return VStack(alignment: .leading, spacing: s(0.5)) {
            Txt(row.text("name"))
            if !note.isEmpty { Quiet(note) }
        }
    }

    private var control: some View { Control(m: m, seat: seat, row: row, about: about, close: close) }
}

struct Split<Label: View, Side: View>: View {
    private let label: Label
    private let control: Side

    init(@ViewBuilder label: () -> Label, @ViewBuilder control: () -> Side) {
        self.label = label()
        self.control = control()
    }

    var body: some View {
        Parted {
            ZStack(alignment: .leading) { label }
            ZStack(alignment: .trailing) { control }
        }
    }
}

private struct Parted: Layout {
    private struct Plan {
        let left: CGSize
        let right: CGSize
        let beside: Bool
        var high: CGFloat { beside ? max(left.height, right.height) : left.height + s(2) + right.height }
    }

    private func plan(_ wide: CGFloat, _ items: Subviews) -> Plan {
        let gap = s(4)
        let right = items[1].sizeThatFits(ProposedViewSize(width: wide, height: nil))
        let natural = items[0].sizeThatFits(.unspecified).width
        let roomy = wide >= PAGES / 2 && wide - gap - right.width >= u(160)
        let beside = natural + gap + right.width <= wide || roomy
        let left = items[0].sizeThatFits(ProposedViewSize(width: beside ? wide - gap - right.width : wide, height: nil))
        return Plan(left: left, right: right, beside: beside)
    }

    private func width(_ proposal: ProposedViewSize, _ items: Subviews) -> CGFloat {
        if let wide = proposal.width, wide.isFinite { return wide }
        return items[0].sizeThatFits(.unspecified).width + s(4) + items[1].sizeThatFits(.unspecified).width
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard subviews.count == 2 else { return .zero }
        let wide = width(proposal, subviews)
        return CGSize(width: wide, height: plan(wide, subviews).high)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let plan = plan(bounds.width, subviews)
        let left = plan.beside ? (bounds.height - plan.left.height) / 2 : 0
        let right = plan.beside ? (bounds.height - plan.right.height) / 2 : plan.left.height + s(2)
        subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.minY + left), anchor: .topLeading, proposal: ProposedViewSize(plan.left))
        subviews[1].place(at: CGPoint(x: bounds.maxX - plan.right.width, y: bounds.minY + right), anchor: .topLeading, proposal: ProposedViewSize(plan.right))
    }
}

struct Reset: View {
    let run: () -> Void
    init(run: @escaping () -> Void) { self.run = run }
    var body: some View { Btn(icon: "rotate-ccw", fill: .ghost, size: .s, tip: "標準に戻す", run: run) }
}

private struct Control: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record
    let about: String
    let close: () -> Void

    private var id: String { row.selfID }
    private var value: String { row.text("value") }

    @ViewBuilder private var reset: some View { if row.flag("changed") { Reset { m.put(row, row.text("standard")) } } }

    var body: some View {
        switch row.text("look") {
        case "chips": Picks(m: m, row: row, end: !gathered.contains(id))
        case "switch", "catch_os":
            if id == "AiCatchOs" { CatchOs(m: m, row: row) } else { OnOff(value == "true", tip: row.text("name"), tag: "switch:\(id)") { m.put(row, $0) } }
        case "slider": slider
        case "zoom": Zoom(m: m, row: row)
        case "color": color
        case "text": TextSetting(m: m, row: row)
        case "area": AreaSetting(m: m, row: row)
        case "themes": Themes(m: m, row: row)
        case "layouts": Layouts(m: m, row: row)
        case "menu":
            Limit(max: CONTROL) {
                Select(row.text("text"), tag: "menu:\(id)", tip: row.text("name"), icon: row.text("icon"), small: true) { m.setMenu($0, row.rows("menu")) { _ in } }
            }
        default: Openers(m: m, row: row, close: close, rest: Devicely(m: m, seat: seat, row: row, about: about))
        }
    }

    private var slider: some View {
        HStack(spacing: s(1)) {
            Slider(Int(value) ?? 0, id == "Clear" ? 0...70 : 0...100, tip: row.text("name")) { m.put(row, String($0)) }.frame(maxWidth: CONTROL)
            reset
        }
    }

    private var color: some View {
        HStack(spacing: s(1)) {
            ColorWell(row.text("shown"), row.rows("choices").map { $0.text("name") }, row.text("name"), "color:\(id)") { m.put(row, $0) }
            reset
        }
    }
}

private struct Openers<Rest: View>: View {
    @ObservedObject var m: Mobile
    let row: Record
    let close: () -> Void
    let rest: Rest

    private var id: String { row.selfID }

    @ViewBuilder private var reset: some View { if row.flag("changed") { Reset { m.put(row, row.text("standard")) } } }

    private func opener(_ icon: String, _ tag: String, _ run: @escaping () -> Void) -> some View {
        Opener(row.text("text"), icon, tag: tag, run: run).frame(maxWidth: CONTROL)
    }

    var body: some View {
        switch row.text("look") {
        case "app_icon":
            HStack(spacing: s(1)) {
                opener(row.text("value").isEmpty ? "star" : row.text("value"), "app-icon", icon)
                reset
            }
        case "font":
            HStack(spacing: s(1)) {
                opener("type", "font:\(id)") { m.pickFont(row) }
                reset
            }
        case "scene": opener("image", "scene") { m.pickScene(row) }
        case "place":
            HStack(spacing: s(1)) {
                opener("folder", "place") { m.pickPlace(row) }
                reset
            }
        case "workspace": opener("folder", "workspace") { m.pickSpace() }
        case "except": opener(id == "DonePeople" ? "users" : "folders", "except:\(id)") { m.pickExcept(id) }
        case "open": Btn("開く", id == "NewWindow" ? "app-window" : id == "Pomodoro" ? "timer" : "alarm-clock", size: .s, tag: "open:\(id)", run: open)
        case "shortcuts": Btn("開く", "keyboard", size: .s, tag: "open:\(id)") { m.keys() }
        default: rest
        }
    }

    private func icon() {
        let name = palette.first { $0.1 == row.text("tint") }?.0 ?? ""
        m.iconDialog("アプリのアイコン", row.text("value"), name) { icon, color in m.act("app_icon", ["icon": icon, "color": color.isEmpty ? nil : color]) }
    }

    private func open() {
        close()
        switch id {
        case "NewWindow": m.addWindow()
        case "Pomodoro": m.window.go(Place("pomodoro"))
        default: m.window.go(Place("timer"))
        }
    }
}

private struct Devicely: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record
    let about: String

    var body: some View {
        switch row.text("look") {
        case "restore": OnOff(m.resumes, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.resume($0) }
        case "background": BackgroundSetting(m: m, row: row).id(m.profile)
        case "alerts": OnOff(m.hasAlerts, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.schedule($0) }
        case "update": UpdateSetting(m: m, row: row)
        case "folder": FolderSetting(m: m)
        case "pattern": PatternSetting(m: m, row: row)
        case "erase": EraseSetting(m: m)
        case "export": Btn("エクスポート", size: .s, tag: "export") { m.export("malakt-mahoz-\(today()).zip", native("export")) }
        case "import": Btn("インポート", size: .s, tag: "import") { Picker.files(m) { urls in if let url = urls.first { m.importProfile(url) } } }
        case "lock": LockSetting(m: m)
        case "lock_now": Btn("ロック", "lock", size: .s, tag: "lock-now") { m.lock() }
        default: Editors(m: m, seat: seat, row: row, about: about)
        }
    }
}

private struct Editors: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record
    let about: String

    var body: some View {
        switch row.text("look") {
        case "service", "custom", "server", "plan", "key", "model", "effort", "coordinator", "agent": AiSetting(m: m, seat: seat, row: row)
        case "github", "watch": OnlineSetting(m: m, row: row)
        case "caught": Caught(m: m)
        case "bots": BotsEditor(m: m, about: about)
        case "people": PeopleEditor(m: m)
        case "rule", "routine", "schedule", "catch": Automation(m: m, kind: row.text("look"), workspace: "", picker: true)
        default: Links(m: m, row: row)
        }
    }

    private struct Links: View {
        @ObservedObject var m: Mobile
        let row: Record

        var body: some View {
            switch row.text("look") {
            case "keys": AccessKeys(m: m)
            case "keyless": Keyless(m: m)
            case "http": HttpSetting(m: m)
            case "devices": Devices(m: m, sync: m.sync)
            case "calendar": CalendarSetting(m: m, kind: .event)
            case "reminders": CalendarSetting(m: m, kind: .reminder)
            case "caldav": CalDav(m: m)
            case "plugins": Plugins(m: m)
            default: EmptyView()
            }
        }
    }
}

private struct Picks: View {
    @ObservedObject var m: Mobile
    let row: Record
    let end: Bool

    var body: some View {
        let id = row.selfID
        let value = row.text("value")
        let many = row.flag("multi")
        let chosen = many ? value.split(separator: ",").map(String.init) : [value]
        Wrap(gap: s(1), end: end) {
            ForEach(row.rows("choices"), id: \.selfID) { choice in
                let own = choice.selfID
                Chip(choice.text("name"), chosen.contains(own), tag: "choice:\(id):\(own)", tip: choice.text("tip"), hint: choice.text("tip")) {
                    m.put(row, many ? turned(chosen, own) : own)
                }
            }
            if end && row.flag("changed") { Reset { m.put(row, row.text("standard")) } }
        }
    }

    private func turned(_ chosen: [String], _ own: String) -> String {
        row.rows("choices").map(\.selfID).filter { $0 == own ? !chosen.contains($0) : chosen.contains($0) }.joined(separator: ",")
    }
}

private struct Zoom: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let choices = row.rows("choices")
        let at = choices.firstIndex { $0.selfID == row.text("value") } ?? -1
        HStack(spacing: s(1)) {
            if row.flag("changed") { Reset { m.put(row, row.text("standard")) } }
            Btn(icon: "minus", size: .s, tip: "縮小", enabled: at > 0) { m.put(row, choices[at - 1].selfID) }
            Txt(at < 0 ? "\(row.text("value"))%" : choices[at].text("name"), mono: true, lines: 1, align: .center).frame(minWidth: u(52))
            Btn(icon: "plus", size: .s, tip: "拡大", enabled: at >= 0 && at < choices.count - 1) { m.put(row, choices[at + 1].selfID) }
        }
    }
}

private struct TextSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let id = row.selfID
        Typed(row.text("value"), hint: id == "AppName" ? "Malakt Mahoz" : "sh -lc", tip: row.text("name"), tag: "text:\(id)", small: false) { m.put(row, $0) }
            .frame(maxWidth: CONTROL)
    }
}

private struct AreaSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        Typed(row.text("value"), hint: row.text("hint"), tip: row.text("name"), tag: "area:\(row.selfID)", lines: 3, small: false) { m.put(row, $0) }
    }
}

private struct BackgroundSetting: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var on: Bool
    @State private var checking = false
    @State private var runs: [(name: String, ok: Bool, at: Date)]
    @Environment(\.look) private var look

    init(m: Mobile, row: Record) {
        self.m = m
        self.row = row
        _on = State(initialValue: BackgroundWork.enabled(m.profile))
        _runs = State(initialValue: BackgroundWork.history(m.profile))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .trailing, spacing: s(1)) {
            HStack(spacing: s(1)) {
                if on && !m.lockEnabled { Btn(icon: "play", fill: .ghost, size: .s, tip: "今すぐ実行", tag: "background-now", busy: checking, run: check) }
                OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)", change: turn)
            }
            if on && m.lockEnabled { Quiet("ロックの設定中は休止") } else if on { told }
        }
    }

    @ViewBuilder private var told: some View {
        let failed = runs.filter { !$0.ok }.map(\.name)
        if !failed.isEmpty { Txt("失敗: " + failed.joined(separator: "・"), size: Size.XS, color: C.danger) }
        if let last = runs.map(\.at).max() { Quiet("前回 \(clockText(last))") }
    }

    private func check() {
        checking = true
        m.run {
            defer { checking = false }
            _ = await BackgroundWork.perform(manual: true)
            runs = BackgroundWork.history(m.profile)
            try await m.load()
        }
    }

    private func turn(_ next: Bool) {
        on = next
        m.prefs.set(next, forKey: "background.\(m.profile)")
        if !BackgroundWork.schedule() && next { m.fail("バックグラウンドの実行を予約できませんでした") }
        m.refresh()
    }
}

func clockText(_ date: Date) -> String {
    let maker = DateFormatter()
    maker.locale = Locale(identifier: "ja_JP")
    maker.dateFormat = Calendar.current.isDateInToday(date) ? "H:mm" : "M/d H:mm"
    return maker.string(from: date)
}

private struct UpdateSetting: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var busy = false

    var body: some View {
        HStack(spacing: s(1)) {
            Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: "今すぐ確認", tag: "update-now", busy: busy, run: check)
            OnOff(m.base.obj("jobs").flag("refresh"), tip: row.text("name"), tag: "switch:\(row.selfID)") { on in
                m.run {
                    _ = try await m.send(native("job", ["command": "release_auto", "values": ["enabled": String(on)] as Record]))
                    try await m.load()
                }
            }
        }
    }

    private func check() {
        busy = true
        m.run {
            defer { busy = false }
            let done = try await m.send(native("job", ["command": "release", "values": Record()]))
            let first = done.rows("rows").first
            let url = first?.text("url") ?? ""
            if done.flag("changed") || first != nil { m.browse(url.isEmpty ? m.base.obj("jobs").text("releases") : url) }
            m.say(done.text("message"))
        }
    }
}

private struct FolderSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        let name = m.prefs.string(forKey: "downloads.\(m.profile).name") ?? ""
        HStack(spacing: s(1)) {
            Limit(max: 320) { Btn(name.isEmpty ? "毎回選ぶ" : name, "folder", size: .s, tip: "保存先", tag: "download-folder", run: pick) }
            if !name.isEmpty { Reset { keep(nil, "") } }
        }
    }

    private func pick() {
        Picker.files(m, folder: true) { urls in
            guard let url = urls.first else { return }
            m.attempt {
                let open = url.startAccessingSecurityScopedResource()
                defer { if open { url.stopAccessingSecurityScopedResource() } }
                keep(try url.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil), url.lastPathComponent)
            }
        }
    }

    private func keep(_ data: Data?, _ name: String) {
        m.prefs.set(data, forKey: "downloads.\(m.profile)")
        m.prefs.set(data == nil ? nil : name, forKey: "downloads.\(m.profile).name")
        m.objectWillChange.send()
    }
}

private struct PatternSetting: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var text: String

    init(m: Mobile, row: Record) {
        self.m = m
        self.row = row
        _text = State(initialValue: PatternSetting.shown(row.text("value")))
    }

    private static func shown(_ value: String) -> String { value.isEmpty ? "yyyy-mm-dd" : value }

    var body: some View {
        let value = row.text("value")
        let on = !value.isEmpty
        VStack(alignment: .leading, spacing: s(1)) {
            HStack(spacing: s(2)) {
                OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.put(row, $0 ? "yyyy-mm-dd" : "") }
                Entry(text, hint: "yyyy-mm-dd", tip: row.text("name"), tag: "pattern", enabled: on, kind: .asciiCapable, leave: save, done: save) { text = $0 }
                    .frame(maxWidth: CONTROL)
            }
            if on { Dated(m: m, text: text) }
        }
        .onChange(of: value) { text = PatternSetting.shown($0) }
    }

    private func save() {
        let value = row.text("value")
        if !value.isEmpty && text != value { m.put(row, text.trimmingCharacters(in: .whitespacesAndNewlines)) }
    }
}

private struct Dated: View {
    let m: Mobile
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("dated", ["text": text])) { shown in
            if shown.isNull("fault") { Quiet(shown.text("text")) } else { Txt(shown.text("fault"), size: Size.XS, color: C.danger) }
        }
    }
}

private struct EraseSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Btn("消す", fill: .dangerFramed, size: .s, tag: "browser-erase") {
            m.layers.confirm("ブラウザのデータを消す", "アプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。", "消す") {
                let store = WKWebsiteDataStore.default()
                store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) { m.say("ブラウザのデータを消しました") }
            }
        }
    }
}

private struct LockSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Wrap(gap: s(1), end: true) {
            Chip("なし", !m.lockEnabled, tag: "lock:off") { if m.lockEnabled { m.authenticate(false) } }
            Chip("パスキー", m.lockEnabled, tag: "lock:on") { if !m.lockEnabled { m.authenticate(true) } }
        }
    }
}

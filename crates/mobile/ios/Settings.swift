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
private let gathered: Set<String> = ["AlertTimed", "AlertDate"]
private let folded: Set<String> = ["DoneWhen", "AutoLock", "LockedNotices", "AiShell", "AiUsageShell", "AiAgentShell", "AiCoordinator"]
private let roomed: Set<String> = [
    "Scene", "Clear", "Blur", "Font", "MonoFont", "Accent", "Light", "Dark", "TextZoom", "Density", "Feel", "Cards", "Float", "AppNameShown", "AppName", "AppIcon",
    "TaskStatus", "TaskPriority", "TaskAssignee", "TaskDue", "TaskWorkspace", "TaskRemember", "TaskAllDone", "DueFormat", "TimeBasis", "StatsPeriod", "StatsWeek",
    "WorkspaceFirst", "WorkspaceAiIcon", "WorkspaceSettings", "AlertHour", "DoneRoles", "DonePeople", "DoneWorkspaces",
]
private let android: Set<String> = ["resident", "boot_alerts"]
private let owned = ["AiCatchOs": "ほかのアプリの通知を貼り付けて取り込む"]

extension Mobile {
    func settings(_ section: String = "", _ about: String = "") {
        layers.dialog("設定", width: u(860), tall: true, bare: true) { [self] layer in
            SettingsFrame(m: self, section: section, about: about) { [self] in layers.close(layer) }
        }
    }

    fileprivate func fits(_ row: Record, _ served: Served, _ caught: Bool) -> Bool {
        let kind = served.kind
        let look = row.text("look")
        if android.contains(look) { return false }
        switch look {
        case "custom" where mirrored, "plan" where mirrored, "key" where mirrored: return true
        case "lock_now": return lockEnabled
        case "caught": return caught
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
        default: return true
        }
    }

    fileprivate func pagesOf(_ shown: Record, _ seat: Seat, _ caught: Bool) -> [Record] {
        let served = seat.served()
        return shown.rows("pages").compactMap { page in
            let sections = page.rows("sections").compactMap { section -> Record? in
                let rows = section.rows("rows").filter { fits($0, served, caught) }
                return rows.isEmpty ? nil : section.with(["rows": rows])
            }
            return sections.isEmpty ? nil : page.with(["sections": sections])
        }
    }

    fileprivate func backOf(_ row: Record) -> (() -> Void)? {
        let choices = row.rows("choices")
        switch row.selfID {
        case "Scene": return row.text("value").isEmpty ? nil : { [self] in put(row, "") }
        case "DoneRoles":
            let all = choices.map(\.selfID)
            return row.text("value").split(separator: ",").count == all.count ? nil : { [self] in put(row, all.joined(separator: ",")) }
        case "DonePeople", "DoneWorkspaces":
            let off = choices.filter { !$0.flag("on") }
            let command = row.selfID == "DonePeople" ? "except_person" : "except_workspace"
            return off.isEmpty ? nil : { [self] in for one in off { act(command, ["id": one.selfID]) } }
        default: return row.flag("changed") ? { [self] in put(row, row.text("standard")) } : nil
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
    @StateObject private var access = Access()

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { all in
            Reading(m, screen("settings", ["q": find.trimmingCharacters(in: .whitespacesAndNewlines)])) { shown in
                Reading(m, screen("caught")) { caught in
                    SettingsBody(m: m, all: all, shown: shown, caught: !caught.rows("rows").isEmpty, about: about, close: close, find: $find, aimed: section)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .environmentObject(access)
        .knowsMind(m, m.mindKey())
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
    let caught: Bool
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
        let pages = m.pagesOf(shown, seat, caught)
        let slots = slots(pages)
        GeometryReader { room in
            let wide = room.size.width >= PAGES
            ScrollViewReader { reader in
                HStack(spacing: 0) {
                    rail(pages, wide) { jump(reader, "page:\($0)") }.frame(width: (wide ? u(180) : u(36)) + s(6))
                    VStack(alignment: .leading, spacing: 0) {
                        Entry(find, hint: "設定を検索", icon: "search", clear: true) { find = $0 }
                            .padding(EdgeInsets(top: 0, leading: s(5), bottom: s(4), trailing: s(4)))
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
                if slots.isEmpty { Quiet("見つかりません。", size: Size.SM).padding(.horizontal, s(1)) }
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
                .padding(EdgeInsets(top: 0, leading: s(1), bottom: s(4), trailing: s(1)))
        case .section:
            HStack(spacing: s(2)) {
                Icon(slot.row.text("icon"), size: rem(0.875), tint: C.mutedText)
                Quiet(name, size: Size.BASE, lines: 1)
            }
            .padding(.horizontal, s(1)).padding(.bottom, s(3))
        case .card:
            let rows = slot.row.rows("rows")
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.selfID) { at, row in
                    SettingRow(m: m, seat: seat, row: row, first: at == 0, about: about, close: close)
                }
            }
            .padding(.horizontal, s(1))
            .padding(.bottom, s(8))
        }
    }
}

struct SettingsPanel: View {
    @ObservedObject var m: Mobile
    let page: String
    let seat: Seat

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { shown in
            Reading(m, screen("caught")) { caught in
                Scroll(fill: true) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(slots(m.pagesOf(shown, seat, !caught.rows("rows").isEmpty).filter { $0.selfID == page }, titled: false)) { slot in
                            SlotView(m: m, seat: seat, slot: slot, about: "", close: {})
                        }
                    }
                    .padding(EdgeInsets(top: s(3), leading: s(3), bottom: 0, trailing: s(3)))
                    .pane(long: true)
                    .padding(s(3))
                }
                .accessibilityIdentifier("settings")
            }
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
            else if kind == "http" { HttpSetting(m: m) { label } }
            else if kind == "devices" { Devices(m: m, sync: m.sync) { label } }
            else if kind == "pcs" { Pcs(m: m, remote: m.remote) { label } }
            else if gathered.contains(id) {
                VStack(alignment: .leading, spacing: s(2)) {
                    HStack(spacing: 0) {
                        label.wide()
                        if row.flag("changed") { Reset { m.put(row, row.text("standard")) } }
                    }
                    .frame(minHeight: s(6))
                    control.wide()
                }
            } else if broad.contains(kind) || id == "AlertHour" {
                VStack(alignment: .leading, spacing: s(3)) {
                    label.wide()
                    control.wide()
                }
            } else { Split(wraps: kind == "chips" && !folded.contains(id) || kind == "effort", start: kind == "effort") { label } control: { control } }
        }
        .padding(.vertical, unnamed.contains(kind) || kind == "http" ? s(3) : s(4))
        .wide()
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule(color: C.border.opacity(0.6)) } }
        .padding(.leading, row.flag("nested") ? s(6) : 0)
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
    private let wraps: Bool
    private let start: Bool
    private let below: CGFloat
    private let label: Label
    private let control: Side

    init(wraps: Bool = false, start: Bool = false, below: CGFloat = s(2), @ViewBuilder label: () -> Label, @ViewBuilder control: () -> Side) {
        self.wraps = wraps
        self.start = start
        self.below = below
        self.label = label()
        self.control = control()
    }

    var body: some View {
        Parted(wraps: wraps, start: start, below: below) {
            ZStack(alignment: .leading) { label }
            ZStack(alignment: .trailing) { control }
        }
    }
}

private struct Parted: Layout {
    let wraps: Bool
    let start: Bool
    let below: CGFloat

    private struct Plan {
        let left: CGSize
        let right: CGSize
        let beside: Bool
        let below: CGFloat
        var high: CGFloat { beside ? max(left.height, right.height) : left.height + below + right.height }
    }

    private func plan(_ wide: CGFloat, _ items: Subviews) -> Plan {
        let gap = s(4)
        let right = items[1].sizeThatFits(ProposedViewSize(width: wide, height: nil))
        let natural = items[0].sizeThatFits(.unspecified).width
        let roomy = wide >= PAGES / 2 && wide - gap - right.width >= u(160)
        let whole = wraps ? items[1].sizeThatFits(.unspecified).width : right.width
        let beside = natural + gap + whole <= wide || roomy
        let left = items[0].sizeThatFits(ProposedViewSize(width: beside ? wide - gap - right.width : wide, height: nil))
        return Plan(left: left, right: right, beside: beside, below: below)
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
        let right = plan.beside ? (bounds.height - plan.right.height) / 2 : plan.left.height + below
        subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.minY + left), anchor: .topLeading, proposal: ProposedViewSize(plan.left))
        subviews[1].place(at: CGPoint(x: start && !plan.beside ? bounds.minX : bounds.maxX - plan.right.width, y: bounds.minY + right), anchor: .topLeading, proposal: ProposedViewSize(plan.right))
    }
}

struct Reset: View {
    let run: () -> Void
    init(run: @escaping () -> Void) { self.run = run }
    var body: some View { Btn(icon: "rotate-ccw", fill: .ghost, size: .s, tip: "標準に戻す", run: run) }
}

struct Plain: View {
    private let label: String
    private let icon: String
    private let tag: String
    private let tip: String
    private let enabled: Bool
    private let wide: Bool
    private let more: Bool
    private let soft: Bool
    private let tall: Bool
    private let whole: Bool
    private let open: (CGRect) -> Void
    @Environment(\.look) private var look

    init(
        _ label: String, _ icon: String = "", tag: String? = nil, tip: String = "", enabled: Bool = true, wide: Bool = false, more: Bool = false,
        soft: Bool = false, tall: Bool = false, whole: Bool = false, open: @escaping (CGRect) -> Void
    ) {
        self.label = label
        self.icon = icon
        self.tag = tag ?? label
        self.tip = tip
        self.enabled = enabled
        self.wide = wide
        self.more = more
        self.soft = soft
        self.tall = tall
        self.whole = whole
        self.open = open
    }

    var body: some View {
        let _ = look
        let quiet = soft ? C.mutedText : C.foreground
        HStack(spacing: s(soft || tall ? 2 : 1)) {
            if !icon.isEmpty { Icon(icon, size: rem(tall ? 1 : 0.875), tint: quiet) }
            Txt(label, lines: whole ? nil : 1, leading: 1.25).padding(.vertical, whole ? s(0.5) : 0)
            if wide, more { Spacer(minLength: 0) }
            if more { Icon("chevron-down", size: rem(soft ? 0.875 : 0.75), tint: quiet) }
        }
        .padding(.horizontal, s(tall ? 2.5 : 2) + 1)
        .frame(maxWidth: wide ? .infinity : nil, minHeight: s(tall ? 8 : 6))
        .press(tag, label: tip.isEmpty ? "" : "\(tip) \(label)", enabled: enabled, base: C.raised, active: C.pressed, corner: Round.md, at: open)
        .overlay(Frame(color: C.input, corner: Round.md))
        .opacity(enabled ? 1 : 0.5)
    }
}

struct Central: View {
    private let label: String
    private let tag: String
    private let tip: String
    private let wide: Bool
    private let open: (CGRect) -> Void
    @Environment(\.look) private var look

    init(_ label: String, tag: String, tip: String, wide: Bool = false, open: @escaping (CGRect) -> Void) {
        self.label = label
        self.tag = tag
        self.tip = tip
        self.wide = wide
        self.open = open
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(label, lines: 1, leading: 1.25)
            Icon("chevron-down", size: rem(0.875), tint: C.mutedText)
        }
        .padding(.horizontal, s(2.5) + 1)
        .frame(maxWidth: wide ? CONTROL : nil, minHeight: s(8))
        .press(tag, label: "\(tip) \(label)", base: C.raised, active: C.pressed, corner: Round.md, at: open)
        .overlay(Frame(color: C.input, corner: Round.md))
    }
}

struct AppFace: View {
    let icon: String
    let color: String
    var side = u(22)
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            if icon.isEmpty { if let picture = UIImage(named: "icon") { Image(uiImage: picture).resizable().interpolation(.high) } } else if icon.hasPrefix("custom") { Icon(icon, size: side) } else {
                RoundedRectangle(cornerRadius: side * 0.22, style: .circular).fill(hue(color, NAVY))
                Icon(icon, size: side * 0.6, tint: .white)
            }
        }
        .frame(width: side, height: side)
    }
}

private struct Kept<Content: View>: View {
    @ObservedObject private var m: Mobile
    private let row: Record
    private let content: Content

    init(_ m: Mobile, _ row: Record, @ViewBuilder content: () -> Content) {
        self.m = m
        self.row = row
        self.content = content()
    }

    var body: some View {
        HStack(spacing: s(1)) {
            content
            Back(m: m, row: row)
        }
    }
}

private struct Back: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        if let back = m.backOf(row) { Reset(run: back) } else if roomed.contains(row.selfID) { Color.clear.frame(width: s(6), height: s(6)) }
    }
}

private struct Control: View {
    @ObservedObject var m: Mobile
    let seat: Seat
    let row: Record
    let about: String
    let close: () -> Void

    private var id: String { row.selfID }
    private var value: String { row.text("value") }

    var body: some View {
        switch row.text("look") {
        case "chips": if folded.contains(id) { choice } else { Picks(m: m, row: row, end: !gathered.contains(id) && id != "AlertHour", kept: !gathered.contains(id)) }
        case "switch", "catch_os":
            if id == "AiCatchOs" { CatchOs(m: m, row: row) } else { Kept(m, row) { OnOff(value == "true", tip: row.text("name"), tag: "switch:\(id)") { m.put(row, $0) } } }
        case "slider": slider
        case "zoom": Zoom(m: m, row: row)
        case "color": color
        case "text": TextSetting(m: m, row: row)
        case "area": AreaSetting(m: m, row: row)
        case "shell": ShellSetting(m: m, row: row)
        case "themes": Themes(m: m, row: row)
        case "layouts": Layouts(m: m, row: row)
        case "menu":
            Kept(m, row) {
                Limit(max: CONTROL) {
                    Select(row.text("text"), tag: "menu:\(id)", tip: row.text("name"), icon: row.text("icon"), small: true) { m.setMenu($0, row.rows("menu")) { _ in } }
                }
            }
        default: Openers(m: m, row: row, close: close, rest: Devicely(m: m, seat: seat, row: row, about: about))
        }
    }

    private var choice: some View {
        let choices = row.rows("choices")
        return Kept(m, row) {
            Central(choices.first { $0.selfID == value }?.text("name") ?? "", tag: "menu:\(id)", tip: row.text("name"), wide: true) { rect in
                m.layers.menu(rect, choices.map { one in Choice(one.text("name"), "", one.selfID == value) { m.put(row, one.selfID) } })
            }
        }
    }

    private var slider: some View {
        Kept(m, row) {
            Slider(Int(value) ?? 0, id == "Clear" ? 0...70 : 0...100, tip: row.text("name")) { m.put(row, String($0)) }.frame(maxWidth: CONTROL)
        }
    }

    private var color: some View {
        Kept(m, row) {
            ColorWell(row.text("shown"), row.rows("choices").map { $0.text("name") }, row.text("name"), "color:\(id)") { m.put(row, $0) }
        }
    }
}

private struct Openers<Rest: View>: View {
    @ObservedObject var m: Mobile
    let row: Record
    let close: () -> Void
    let rest: Rest

    private var id: String { row.selfID }

    private func opener(_ tag: String, _ run: @escaping () -> Void) -> some View {
        Kept(m, row) { Opener(row.text("text"), "", tag: tag, run: run).frame(maxWidth: CONTROL) }
    }

    var body: some View {
        switch row.text("look") {
        case "app_icon":
            Kept(m, row) {
                Opener(row.text("text"), "", tag: "app-icon", run: { m.pickAppIcon(row) }) { AppFace(icon: row.text("value"), color: row.text("tint")) }.frame(maxWidth: CONTROL)
            }
        case "font": opener("font:\(id)") { m.pickFont(row) }
        case "scene": opener("scene") { m.pickScene(row) }
        case "place": opener("place") { m.pickPlace(row) }
        case "workspace": opener("workspace") { m.pickSpace(row.text("name")) }
        case "except": opener("except:\(id)") { m.pickExcept(id) }
        case "open": Plain("開く", id == "NewWindow" ? "app-window" : id == "Pomodoro" ? "timer" : "alarm-clock", tag: "open:\(id)") { _ in open() }
        case "shortcuts": Plain("開く", "keyboard", tag: "open:\(id)") { _ in m.keys() }
        default: rest
        }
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
        case "wipe": WipeSetting(m: m, row: row)
        case "export": Plain("エクスポート", tag: "export") { _ in m.export("malakt-mahoz-\(today()).zip", native("export")) }
        case "import": Plain("インポート", tag: "import") { _ in Picker.files(m) { urls in if let url = urls.first { m.importProfile(url) } } }
        case "lock": LockSetting(m: m)
        case "lock_now": Plain("ロック", "lock", tag: "lock-now") { _ in m.lock() }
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
        case "account": AccountSetting(m: m, row: row)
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
    let kept: Bool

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
            if kept { Back(m: m, row: row) }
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
        let zoom = Int(row.text("value")) ?? 100
        let at = choices.first { $0.selfID == String(zoom) }
        let less = choices.last { (Int($0.selfID) ?? 0) < zoom }
        let more = choices.first { (Int($0.selfID) ?? 0) > zoom }
        Kept(m, row) {
            Btn(icon: "minus", size: .s, tip: "縮小", enabled: less != nil) { if let less { m.put(row, less.selfID) } }
            Txt(at?.text("name") ?? "\(zoom)%", mono: true, lines: 1, align: .center).frame(minWidth: u(52))
            Btn(icon: "plus", size: .s, tip: "拡大", enabled: more != nil) { if let more { m.put(row, more.selfID) } }
        }
    }
}

private struct TextSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let id = row.selfID
        Kept(m, row) {
            Typed(row.text("value"), hint: id == "AppName" ? "Malakt Mahoz" : id == "AiServer" ? "http://" : row.text("hint").isEmpty ? "sh -lc" : row.text("hint"), tip: row.text("name"), tag: "text:\(id)", small: false) { m.put(row, $0) }
                .frame(maxWidth: CONTROL)
        }
    }
}

private struct AreaSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        HStack(alignment: .bottom, spacing: s(1)) {
            Typed(row.text("value"), hint: row.text("hint"), tip: row.text("name"), tag: "area:\(row.selfID)", lines: 2, small: false, high: u(72)) { m.put(row, $0) }
            Btn(icon: "check", fill: .ghost, size: .s, tip: "保存", tag: "area-save:\(row.selfID)") { dismissKeyboard() }
        }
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
        ForEach(runs, id: \.name) { run in
            HStack(spacing: s(1)) {
                Icon(run.ok ? "circle-check" : "circle-x", size: s(3), tint: run.ok ? C.success : C.danger)
                Quiet("\(run.name) \(clockText(run.at)) \(run.ok ? "成功" : "失敗")", lines: 1).accessibilityIdentifier("ran:\(run.name)")
            }
        }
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
            Quiet(m.base.obj("jobs").text("version"), lines: 1).accessibilityIdentifier("app-version")
            Btn(icon: "external-link", fill: .ghost, size: .s, tip: "配布ページを開く", tag: "releases") { m.browse(m.base.obj("jobs").text("releases")) }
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
            Limit(max: 320) { Plain(name.isEmpty ? "毎回選ぶ" : name, "folder", tag: "download-folder", tip: "保存先") { _ in pick() } }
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

private struct WipeSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        HStack(spacing: s(2)) {
            Quiet(row.text("text"), size: Size.SM, lines: 1)
            Plain("消す", tag: "wipe:\(row.selfID)") { _ in
                m.layers.confirm("PC のブラウザのデータを消す", "PC のアプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。", "消す") {
                    m.put(row, "") { _ in m.say("ブラウザのデータを消しました") }
                }
            }
        }
    }
}

private struct EraseSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Plain("消す", tag: "browser-erase") { _ in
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

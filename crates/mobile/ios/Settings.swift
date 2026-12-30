import SwiftUI
import UIKit
import WebKit

var CONTROL: CGFloat { u(220) }
private var PAGES: CGFloat { u(760) }
private let unnamed: Set<String> = ["themes", "layouts", "people", "keys", "plugins", "language", "bots"]
private let pictured: Set<String> = ["themes", "layouts"]
private let broad: Set<String> = [
    "bots", "service", "custom", "server", "model", "rule", "routine", "schedule", "catch", "caught",
    "keyless", "http", "devices", "calendar", "reminders", "caldav", "area", "pattern", "autonomy",
]
private let gathered: Set<String> = ["AlertTimed", "AlertDate"]
private let folded: Set<String> = ["DoneWhen", "AutoLock", "LockedNotices", "AiShell", "AiAcpShell", "AiUsageShell", "AiAgentShell", "AiCoordinator"]

extension Mobile {
    var settingsShown: String {
        guard let sheet = SettingsSheet.current, sheet.pages.indices.contains(sheet.here.page) else { return "" }
        return sheet.pages[sheet.here.page].selfID
    }

    func settings(_ section: String = "", _ about: String = "", fitting: String = "") {
        self.fitting = fitting
        layers.dialog(tr("設定"), width: u(860), tall: true, bare: true) { [self] layer in
            SettingsFrame(m: self, section: section, about: about) { [self] in layers.close(layer) }
        }
    }

    func settingsSection(_ id: String, _ title: String) {
        layers.dialog(title) { [self] layer in
            SectionSettings(m: self, id: id) { [self] in layers.close(layer) }
        }
    }

    fileprivate func fits(_ row: Record, _ served: Served, _ caught: Bool) -> Bool {
        let kind = served.kind
        let look = row.text("look")
        switch look {
        case "custom" where mirrored, "server" where mirrored, "plan" where mirrored, "key" where mirrored: return true
        case "catch_os": return false
        case "language": return !Words.languages.isEmpty
        case "lock_now": return lockEnabled
        case "caught": return caught
        case "custom": return kind == "custom"
        case "server": return kind == "local"
        case "plan": return kind == "plan"
        case "key": return ["api", "custom", "local"].contains(kind)
        case "effort": return tuned(served) != nil
        case "coordinator": return kind != "agent"
        default: break
        }
        switch row.selfID {
        case "AutoLock", "LockedNotices", "LockBot": return lockEnabled
        case "AiBrowserLinks", "AiSlackBrowser": return mirrored
        default: return true
        }
    }

    fileprivate func wanting(_ shown: Record, _ seat: Seat) -> [Record] {
        let asked: Set = ["custom", "server", "plan", "key"]
        return pagesOf(shown, seat, false).flatMap { $0.rows("sections") }.flatMap { $0.rows("rows") }.filter { asked.contains($0.text("look")) }
    }

    fileprivate func stance(_ seat: Seat) -> String {
        let served = seat.served()
        return line([
            "service": served.id, "model": served.model, "effort": served.effort, "depths": depths(served).map(\.0), "knobs": knobs(served), "lock": lockEnabled,
        ] as Record)
    }

    fileprivate func pagesOf(_ shown: Record, _ seat: Seat, _ caught: Bool) -> [Record] {
        let served = seat.served()
        return shown.rows("pages").compactMap { page in
            let sections = page.rows("sections").compactMap { section -> Record? in
                let rows = section.rows("rows").compactMap { seated($0, served) }.filter { fits($0, served, caught) }.map(spoken)
                return rows.isEmpty ? nil : section.with(["rows": rows])
            }
            return sections.isEmpty ? nil : page.with(["sections": sections])
        }
    }

    private func spoken(_ row: Record) -> Record {
        if row.text("look") == "buttons" {
            return row.with([
                "look": "chips", "value": String(Buttons.chosen), "choices": Buttons.choices, "standard": String(Buttons.standard), "changed": Buttons.chosen != Buttons.standard,
            ])
        }
        guard row.text("look") == "language" else { return row }
        let system: Record = ["id": "", "name": tr("システムに合わせる")]
        return row.with(["value": Words.chosen, "choices": [system] + Words.languages])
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
        if row.selfID == "Language" { return speak(value as? String ?? "") }
        if row.selfID == "ButtonSize" { return resize(Int(value as? String ?? "") ?? Buttons.standard) }
        let put = row.obj("put")
        let key = row.text("field").isEmpty ? row.selfID : row.text("field")
        act("put", ["kind": put.text("kind"), "id": put.text("id"), "key": key, "value": value]) { [self] done in
            let place = put.text("id")
            if place.contains("/") { askMind(place) }
            if place.hasPrefix(fitKey("")) { askMind(mindKey()) }
            then(done)
        }
    }
}

private struct Slot: Identifiable {
    enum Kind { case page, section, more, row }

    let kind: Kind
    let id: String
    let row: Record
    let page: Int
    var first = false
    var last = false
    var open = false
}

private func arranged(_ all: Record) -> String {
    let rows = all.rows("pages").flatMap { $0.rows("sections") }.flatMap { $0.rows("rows") }
    return rows.first { $0.selfID == "SettingsArrange" }?.text("value") ?? "columns"
}

private func slots(_ pages: [Record], titled: Bool = true, folding: Bool = false, opened: Set<String> = []) -> [Slot] {
    var made: [Slot] = []
    for (index, page) in pages.enumerated() {
        let sections = page.rows("sections")
        if titled { made.append(Slot(kind: .page, id: "page:\(page.selfID)", row: page, page: index)) }
        for section in sections {
            if sections.count > 1 || section.text("name") != page.text("name") { made.append(Slot(kind: .section, id: "section:\(section.selfID)", row: section, page: index)) }
            let all = section.rows("rows")
            let more = folding ? all.filter { $0.flag("folds") } : []
            let usual = folding ? all.filter { !$0.flag("folds") } : all
            let open = opened.contains(section.selfID)
            var card: [(Slot.Kind, String, Record)] = usual.map { (.row, "row:\(section.selfID):\($0.selfID)", $0) }
            if !more.isEmpty {
                card.append((.more, "more:\(section.selfID)", section.with(["names": more.map { $0.text("name") }.joined(separator: tr("・"))])))
                if open { card += more.map { (.row, "row:\(section.selfID):\($0.selfID)", $0) } }
            }
            for (at, (kind, id, row)) in card.enumerated() {
                made.append(Slot(kind: kind, id: at == 0 ? "card:\(section.selfID)" : id, row: row, page: index, first: at == 0, last: at == card.count - 1, open: open))
            }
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
    @StateObject private var unsent = Unsent()
    @State private var answers = Answers()

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { all in
            Reading(m, screen("settings", ["q": find.trimmingCharacters(in: .whitespacesAndNewlines)]), kept: .constant(all)) { shown in
                Reading(m, screen("caught")) { caught in
                    SettingsBody(m: m, all: all, shown: shown, caught: !caught.rows("rows").isEmpty, about: about, close: close, find: $find, aimed: section)
                        .environment(\.answers, answers)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .environment(\.glides, true)
        .task(id: "\(m.stamp)|\(m.profile)") {
            await m.prime(answers)
            await m.primeLists(answers)
        }
        .environmentObject(access)
        .environmentObject(unsent)
        .knowsMind(m, m.mindKey())
        .knowsMind(m, m.fitKey(m.fitting), when: !m.fitting.isEmpty)
        .onDisappear { m.chooseSetUp() }
    }
}

@MainActor private final class Here: ObservableObject {
    @Published var page = 0
    @Published var landed = false
}

private struct Landing: View {
    @ObservedObject var here: Here
    let aimed: Bool

    var body: some View { Color.clear.modifier(Awaited(ready: !aimed || here.landed)) }
}

private final class Spots {
    var rects: [String: CGRect] = [:]
    var pages: [String: Int] = [:]
    var goal = ""
    var until = Date.distantPast
    var whole = CGRect.zero
    var seen = ""
    var seenTop: CGFloat = 0
    var tries = 0
    var watching = false
    var aimed = false

    func inSight(_ high: CGFloat) -> Bool { rects.values.contains { $0.maxY > 0 && $0.minY < high } }
}

@MainActor private final class Folds: ObservableObject {
    @Published var opened: Set<String> = []
}

@MainActor private final class SettingsSheet {
    static weak var current: SettingsSheet?
    private var mark = ""
    private var edition = 0
    var seat: Seat?
    var rail: [Record] = []
    var pages: [Record] = []
    var arrange = ""
    var about = ""
    var find = ""
    var section = ""
    var seek: (String) -> Void = { _ in }
    var close: () -> Void = {}
    let here = Here()
    let spots = Spots()
    let folds = Folds()

    func stamped(_ now: String) -> Int {
        if now != mark {
            mark = now
            edition += 1
        }
        return edition
    }
}

private struct SettingsBody: View {
    @ObservedObject var m: Mobile
    let all: Record
    let shown: Record
    let caught: Bool
    let about: String
    let close: () -> Void
    @Binding var find: String
    let aimed: String
    @State private var sheet = SettingsSheet()
    @Environment(\.look) private var look

    var body: some View {
        let seat = Seat(m: m, fit: m.fitting)
        let pages = m.pagesOf(shown, seat, caught)
        let rail = all.rows("pages").map { ["id": $0.selfID, "name": $0.text("name"), "icon": $0.text("icon")] as Record }
        let arrange = arranged(all)
        let mark = line(["rail": rail, "pages": pages, "fit": m.fitting, "about": about, "find": find, "arrange": arrange, "look": look] as Record)
        #if NAVIGATION_TEST
        let _ = Drawn.marked("settings", mark)
        #endif
        let _ = SettingsSheet.current = sheet
        let _ = (sheet.seat, sheet.rail, sheet.pages, sheet.arrange) = (seat, rail, pages, arrange)
        let _ = (sheet.about, sheet.find, sheet.section, sheet.close) = (about, find, aimed, close)
        let _ = sheet.seek = { [find = $find] in find.wrappedValue = $0 }
        SettingsList(m: m, sheet: sheet, folds: sheet.folds, edition: sheet.stamped(mark)).equatable()
            .animation(quint(0.2), value: m.stance(seat))
    }
}

private struct SettingsList: View {
    let m: Mobile
    let sheet: SettingsSheet
    @ObservedObject var folds: Folds
    let edition: Int

    private var here: Here { sheet.here }
    private var spots: Spots { sheet.spots }

    var body: some View {
        #if NAVIGATION_TEST
        let _ = Drawn.count("settings")
        let _ = Drawn.marked("bytes of the settings list", withUnsafeBytes(of: self) { $0.map { String($0, radix: 16) }.joined(separator: " ") })
        let _ = Self._printChanges()
        #endif
        let slots = slots(sheet.pages, folding: sheet.arrange == "fold" && sheet.find.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, opened: folds.opened)
        GeometryReader { room in
            let wide = room.size.width >= PAGES
            ScrollViewReader { reader in
                HStack(spacing: 0) {
                    PageRail(here: here, rows: sheet.rail, pages: sheet.pages.map(\.selfID), wide: wide) { jump(reader, "page:\($0)", slots, room.size.height) }.frame(width: wide ? u(180) + s(6) : u(36) + EDGE * 2)
                    VStack(alignment: .leading, spacing: 0) {
                        Entry(sheet.find, hint: tr("設定を検索"), icon: "search", clear: true) { sheet.seek($0) }
                            .padding(EdgeInsets(top: 0, leading: wide ? s(5) : EDGE, bottom: s(4), trailing: wide ? s(4) : EDGE))
                        if let seat = sheet.seat { list(reader, seat, slots, room.size.height, wide) }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .leftLine()
                }
                .background(Landing(here: here, aimed: !sheet.section.isEmpty))
                .task(id: slots.count) { aim(reader, slots, room.size.height) }
            }
        }
    }

    private func list(_ reader: ScrollViewProxy, _ seat: Seat, _ slots: [Slot], _ high: CGFloat, _ wide: Bool) -> some View {
        Scroll(fill: true) {
            LazyVStack(alignment: .leading, spacing: 0) {
                if slots.isEmpty { Quiet(tr("見つかりません。"), size: Size.SM).padding(EdgeInsets(top: 0, leading: s(6), bottom: 0, trailing: s(5))) }
                ForEach(slots) { slot in
                    SlotView(m: m, seat: seat, slot: slot, compact: sheet.arrange == "columns", about: sheet.about, close: sheet.close) { folds.opened.formSymmetricDifference([$0]) }
                        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                        .padding(EdgeInsets(top: 0, leading: wide ? s(5) : EDGE, bottom: 0, trailing: wide ? s(4) : EDGE))
                        .background(GeometryReader { spot in follow(reader, slot, spot.frame(in: .named("settings")), slots, high) })
                        .id(slot.id)
                }
            }
            .padding(.bottom, s(4))
            .background(GeometryReader { spot in
                Color.clear.onChange(of: spot.frame(in: .named("settings"))) {
                    spots.whole = $0
                    watch(reader, slots, high)
                }
            })
        }
        .coordinateSpace(name: "settings")
        .simultaneousGesture(DragGesture(minimumDistance: 4).onChanged { _ in spots.goal = "" })
        .onReceive(NotificationCenter.default.publisher(for: TouchView.fired)) { _ in spots.goal = "" }
        .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidBeginEditingNotification)) { _ in spots.goal = "" }
        .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidBeginEditingNotification)) { _ in spots.goal = "" }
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
        spots.pages[slot.id] = slot.page
        guard let last = slots.last else { return }
        if !spots.goal.isEmpty { reach(reader, last, high) }
        let top = spots.rects.filter { $0.value.maxY > 8 }.min { $0.value.minY < $1.value.minY }
        if let top, top.value.minY < high {
            spots.seen = top.key
            spots.seenTop = spots.whole.minY
        }
        let ended = (spots.rects[last.id]?.maxY ?? .infinity) <= high - rem(2)
        let next = ended ? last.page : top.flatMap { spots.pages[$0.key] } ?? 0
        if next != here.page { here.page = next }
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

    private func jump(_ reader: ScrollViewProxy, _ key: String, _ slots: [Slot], _ high: CGFloat) {
        spots.goal = key
        spots.until = Date(timeIntervalSinceNow: 3)
        spots.tries = 0
        reader.scrollTo(key, anchor: .top)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { if spots.goal == key { reader.scrollTo(key, anchor: .top) } }
        watch(reader, slots, high)
    }

    private func watch(_ reader: ScrollViewProxy, _ slots: [Slot], _ high: CGFloat) {
        guard !spots.watching, !slots.isEmpty else { return }
        spots.watching = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            spots.watching = false
            let goal = spots.goal
            let lost = !goal.isEmpty && Date() < spots.until && spots.rects[goal] == nil
            guard lost || !spots.inSight(high) else {
                spots.tries = 0
                return
            }
            guard spots.tries < 12 else { return }
            spots.tries += 1
            guard spots.tries > 1 else { return watch(reader, slots, high) }
            let part = spots.whole.height > 0 ? min(max(-spots.whole.minY / spots.whole.height, 0), 1) : 0
            let near = goal.isEmpty ? slots[place(part, slots)].id : goal
            if spots.tries % 3 == 0 {
                reader.scrollTo(slots[0].id, anchor: .top)
                if !goal.isEmpty {
                    spots.until = Date(timeIntervalSinceNow: 3)
                    return watch(reader, slots, high)
                }
            }
            DispatchQueue.main.async { reader.scrollTo(near, anchor: .top) }
            watch(reader, slots, high)
        }
    }

    private func place(_ part: CGFloat, _ slots: [Slot]) -> Int {
        let guess = min(Int(part * CGFloat(slots.count)), slots.count - 1)
        guard let seen = slots.firstIndex(where: { $0.id == spots.seen }) else { return guess }
        return spots.whole.minY <= spots.seenTop ? max(guess, seen) : min(guess, seen)
    }

    private func aim(_ reader: ScrollViewProxy, _ slots: [Slot], _ high: CGFloat) {
        let section = sheet.section
        guard !spots.aimed, !section.isEmpty, let slot = slots.first(where: { ["page:\(section)", "section:\(section)", "card:\(section)"].contains($0.id) }) else {
            here.landed = true
            return
        }
        spots.aimed = true
        jump(reader, slot.id, slots, high)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { here.landed = true }
    }
}

extension SettingsList: Equatable {
    nonisolated static func == (a: SettingsList, b: SettingsList) -> Bool {
        #if NAVIGATION_TEST
        print("settings lists compared: \(a.edition) and \(b.edition)")
        #endif
        return a.edition == b.edition
    }
}

private struct PageRail: View {
    @ObservedObject var here: Here
    let rows: [Record]
    let pages: [String]
    let wide: Bool
    let go: (String) -> Void

    var body: some View {
        let now = pages.indices.contains(here.page) ? pages[here.page] : ""
        Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(1)) {
                ForEach(rows, id: \.selfID) { row in
                    let id = row.selfID
                    let hit = pages.contains(id)
                    PageLink(row: row, on: now == id, hit: hit, wide: wide) { if hit { go(id) } }
                }
            }
            .padding(.leading, wide ? s(4) : EDGE).padding(.trailing, wide ? s(2) : EDGE)
        }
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
    let m: Mobile
    let seat: Seat
    let slot: Slot
    let compact: Bool
    let about: String
    let close: () -> Void
    let unfold: (String) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let name = slot.row.text("name")
        switch slot.kind {
        case .page:
            Txt(name, size: Size.LG).accessibilityAddTraits(.isHeader)
                .padding(EdgeInsets(top: 0, leading: s(1), bottom: s(4), trailing: s(1)))
        case .section:
            HStack(spacing: s(2)) {
                Icon(slot.row.text("icon"), size: rem(0.875), tint: C.mutedText)
                Quiet(name, size: Size.BASE, lines: 1).accessibilityAddTraits(.isHeader)
            }
            .padding(.horizontal, s(1)).padding(.bottom, s(3))
        case .row:
            SettingRow(m: m, seat: seat, row: slot.row, first: slot.first, compact: compact, about: about, close: close)
                .padding(.horizontal, s(1))
                .padding(.bottom, slot.last ? s(8) : 0)
        case .more:
            HStack(spacing: s(2)) {
                Icon(slot.open ? "chevron-down" : "chevron-right", size: rem(0.875))
                Txt(tr("詳細"))
                Quiet(slot.row.text("names"), lines: 1)
                Spacer(minLength: 0)
            }
            .frame(minHeight: TOUCH)
            .press("more:\(slot.row.selfID)", label: tr("詳細"), corner: Round.md) { unfold(slot.row.selfID) }
            .overlay(alignment: .top) { if !slot.first { Rule(color: C.border.opacity(0.6)) } }
            .padding(.horizontal, s(1))
            .padding(.bottom, slot.last ? s(8) : 0)
        }
    }
}

struct SettingsPanel: View {
    @ObservedObject var m: Mobile
    let page: String
    let seat: Seat
    var about = ""
    @StateObject private var unsent = Unsent()
    @State private var opened: Set<String> = []

    var body: some View {
        Reading(m, screen("settings", ["q": ""])) { shown in
            Reading(m, screen("caught")) { caught in
                Scroll(fill: true) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        let arrange = arranged(shown)
                        ForEach(slots(m.pagesOf(shown, seat, !caught.rows("rows").isEmpty).filter { $0.selfID == page }, titled: false, folding: arrange == "fold", opened: opened)) { slot in
                            SlotView(m: m, seat: seat, slot: slot, compact: arrange == "columns", about: about, close: {}) { opened.formSymmetricDifference([$0]) }
                        }
                    }
                    .padding(EdgeInsets(top: s(3), leading: s(3), bottom: 0, trailing: s(3)))
                    .pane(long: true)
                    .padding(s(3))
                }
                .accessibilityIdentifier("settings")
            }
        }
        .environment(\.glides, true)
        .environmentObject(unsent)
    }
}

struct ServiceSetup: View {
    @ObservedObject var m: Mobile
    let id: String
    @StateObject private var unsent = Unsent()

    var body: some View {
        let seat = Seat(m: m, fit: id)
        Reading(m, screen("settings", ["q": ""])) { shown in
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(m.wanting(shown, seat).enumerated()), id: \.element.selfID) { at, row in
                    SettingRow(m: m, seat: seat, row: row, first: at == 0, compact: false, about: "", close: {})
                }
            }
        }
        .environmentObject(unsent)
        .knowsMind(m, m.fitKey(id))
        .onDisappear {
            m.fitting = ""
            m.chooseSetUp()
        }
    }
}

private struct SectionSettings: View {
    @ObservedObject var m: Mobile
    let id: String
    let close: () -> Void
    @StateObject private var access = Access()
    @StateObject private var unsent = Unsent()

    var body: some View {
        let seat = Seat(m: m)
        Reading(m, screen("settings", ["q": ""])) { shown in
            let rows = m.pagesOf(shown, seat, false).flatMap { $0.rows("sections") }.filter { $0.selfID == id }.flatMap { $0.rows("rows") }
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.selfID) { at, row in
                    SettingRow(m: m, seat: seat, row: row, first: at == 0, compact: false, about: "", close: close)
                }
            }
        }
        .environmentObject(access)
        .environmentObject(unsent)
    }
}

private struct SettingRow: View {
    let m: Mobile
    let seat: Seat
    let row: Record
    let first: Bool
    let compact: Bool
    let about: String
    let close: () -> Void
    @State private var noted = false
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
            } else if broad.contains(kind) {
                VStack(alignment: .leading, spacing: s(3)) {
                    label.wide()
                    control.wide()
                }
            } else { Split(wraps: kind == "chips" && !folded.contains(id) || kind == "effort", start: kind == "effort") { label } control: { control } }
        }
        .padding(.top, pictured.contains(kind) ? 0 : compact ? s(2) : unnamed.contains(kind) || kind == "http" ? s(3) : s(4))
        .padding(.bottom, compact ? s(2) : unnamed.contains(kind) || kind == "http" ? s(3) : s(4))
        .wide()
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule(color: C.border.opacity(0.6)) } }
        .padding(.leading, row.flag("nested") ? s(6) : 0)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("setting:\(id)")
    }

    private var label: some View {
        let note = row.text("note")
        return VStack(alignment: .leading, spacing: s(0.5)) {
            if compact && !note.isEmpty {
                HStack(spacing: s(1)) {
                    Txt(row.text("name"))
                    Btn(icon: "info", fill: .ghost, size: .xs, tip: tr("説明"), tag: "note:\(row.selfID)") { noted.toggle() }
                }
                if noted { Quiet(note) }
            } else {
                Txt(row.text("name"))
                if !note.isEmpty { Quiet(note) }
            }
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
        let filled = items[1].sizeThatFits(ProposedViewSize(width: wide, height: nil))
        let natural = items[0].sizeThatFits(.unspecified).width
        let whole = wraps ? items[1].sizeThatFits(.unspecified).width : filled.width
        let fits = natural + gap + whole <= wide
        let right = fits && wraps ? items[1].sizeThatFits(ProposedViewSize(width: whole, height: nil)) : filled
        let roomy = wide >= PAGES / 2 && wide - gap - right.width >= u(160)
        let beside = fits || roomy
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
    var body: some View { Btn(icon: "rotate-ccw", fill: .ghost, size: .s, tip: tr("標準に戻す"), run: run) }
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
    private let busy: Bool
    private let mark: Badged?
    private let spoken: String
    private let open: (CGRect) -> Void
    @Environment(\.look) private var look

    init(
        _ label: String, _ icon: String = "", mark: Badged? = nil, tag: String? = nil, tip: String = "", spoken: String? = nil, enabled: Bool = true, wide: Bool = false, more: Bool = false,
        soft: Bool = false, tall: Bool = false, whole: Bool = false, busy: Bool = false, open: @escaping (CGRect) -> Void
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
        self.busy = busy
        self.mark = mark
        self.spoken = spoken ?? label
        self.open = open
    }

    var body: some View {
        let _ = look
        let quiet = soft ? C.mutedText : C.foreground
        HStack(spacing: s(soft || tall ? 2 : 1)) {
            if !icon.isEmpty { Icon(icon, size: rem(tall ? 1 : 0.875), tint: quiet) }
            Txt(label, lines: whole ? nil : 1, leading: 1.25).padding(.vertical, whole ? s(0.5) : 0)
            if let mark { Mark(mark).accessibilityHidden(true) }
            if wide, more { Spacer(minLength: 0) }
            if busy { Spinner(rem(0.75)) } else if more { Icon("chevron-down", size: rem(soft ? 0.875 : 0.75), tint: quiet) }
        }
        .padding(.horizontal, s(tall ? 2.5 : 2) + 1)
        .frame(maxWidth: wide ? .infinity : nil, minHeight: s(tall ? 8 : 6))
        .press(tag, label: tip.isEmpty ? "" : "\(tip) \(spoken)", enabled: enabled, base: C.raised, active: C.pressed, corner: Round.md, at: open)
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
        .allowsHitTesting(false)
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
            Back(m: m, row: row)
            content
        }
    }
}

private struct Back: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        if let back = m.backOf(row) { Reset(run: back) }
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
        case "chips": if folded.contains(id) { choice } else { Picks(m: m, row: row, kept: !gathered.contains(id)) }
        case "switch", "catch_os":
            Kept(m, row) { OnOff(value == "true", tip: row.text("name"), tag: "switch:\(id)") { m.put(row, $0) } }
        case "slider": slider
        case "zoom": Zoom(m: m, row: row)
        case "color": color
        case "text": TextSetting(m: m, row: row)
        case "area": AreaSetting(m: m, row: row)
        case "autonomy": AutonomySetting(m: m, row: row)
        case "shell": ShellSetting(m: m, row: row)
        case "language": Tongues(m: m, row: row)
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
            Limit(max: CONTROL) {
                Central(choices.first { $0.selfID == value }?.text("name") ?? "", tag: "menu:\(id)", tip: row.text("name")) { rect in
                    m.layers.menu(rect, choices.map { one in Choice(one.text("name"), "", one.selfID == value) { m.put(row, one.selfID) } })
                }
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
        Kept(m, row) { Limit(max: CONTROL) { Opener(row.text("text"), "", tag: tag, hug: true, run: run) } }
    }

    var body: some View {
        switch row.text("look") {
        case "app_icon":
            Kept(m, row) {
                Limit(max: CONTROL) {
                    Opener(row.text("text"), "", tag: "app-icon", hug: true, run: { m.pickAppIcon(row) }) { AppFace(icon: row.text("value"), color: row.text("tint")) }
                }
            }
        case "font": opener("font:\(id)") { m.pickFont(row) }
        case "scene": opener("scene") { m.pickScene(row) }
        case "place": opener("place") { m.pickPlace(row) }
        case "workspace": opener("workspace") { m.pickSpace(row.text("name")) }
        case "except": opener("except:\(id)") { m.pickExcept(id) }
        case "open": Plain(tr("開く"), id == "NewWindow" ? "app-window" : id == "Pomodoro" ? "timer" : "alarm-clock", tag: "open:\(id)") { _ in open() }
        case "shortcuts": Plain(tr("開く"), "keyboard", tag: "open:\(id)") { _ in m.keys() }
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
        case "alerts": OnOff(m.hasAlerts, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.schedule($0) }
        case "version": VersionSetting(m: m, row: row)
        case "update": UpdateSetting(m: m, row: row)
        case "folder": FolderSetting(m: m)
        case "pattern": PatternSetting(m: m, row: row)
        case "erase": EraseSetting(m: m)
        case "wipe": WipeSetting(m: m, row: row)
        case "export": Plain(tr("エクスポート"), tag: "export") { _ in m.export("malakt-mahoz-\(today()).zip", native("export")) }
        case "import": Plain(tr("インポート"), tag: "import") { _ in Picker.files(m) { urls in if let url = urls.first { m.importProfile(url) } } }
        case "lock": LockSetting(m: m)
        case "lock_now": Plain(tr("ロック"), "lock", tag: "lock-now") { _ in m.lock() }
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
        case "service", "custom", "server", "plan", "key", "model", "effort", "coordinator": AiSetting(m: m, seat: seat, row: row)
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
    let kept: Bool

    var body: some View {
        let id = row.selfID
        let value = row.text("value")
        let many = row.flag("multi")
        let chosen = many ? value.split(separator: ",").map(String.init) : [value]
        Wrap(gap: s(1), end: true) {
            if kept { Back(m: m, row: row) }
            ForEach(row.rows("choices"), id: \.selfID) { choice in
                let own = choice.selfID
                Chip(choice.text("name"), chosen.contains(own), tag: "choice:\(id):\(own)", tip: choice.text("tip"), hint: choice.text("tip")) {
                    m.put(row, many ? turned(chosen, own) : own)
                }
            }
        }
    }

    private func turned(_ chosen: [String], _ own: String) -> String {
        row.rows("choices").map(\.selfID).filter { $0 == own ? !chosen.contains($0) : chosen.contains($0) }.joined(separator: ",")
    }
}

private struct Tongues: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var find = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let query = Words.grown ? find.trimmingCharacters(in: .whitespaces) : ""
        let found = row.rows("choices").filter { query.isEmpty || $0.text("name").localizedCaseInsensitiveContains(query) }
        VStack(alignment: .leading, spacing: 0) {
            if Words.grown {
                Entry(find, hint: tr("検索"), tag: "language-search", icon: "search", clear: true) { find = $0 }
                    .padding(.bottom, s(2))
            }
            ForEach(Array(found.enumerated()), id: \.element.selfID) { at, choice in
                let own = choice.selfID
                let on = row.text("value") == own
                if at > 0 { Rule(color: C.border.opacity(0.6)) }
                HStack(spacing: s(2)) {
                    Txt(choice.text("name"), color: on ? C.accentText : C.foreground)
                    Spacer(minLength: 0)
                    if on { Icon("check", size: rem(1), tint: C.accentText) }
                }
                .padding(.horizontal, s(2.5))
                .frame(minHeight: TOUCH)
                .press("choice:Language:\(own)", label: choice.text("name"), base: on ? C.accent : .clear, active: C.pressed, corner: Round.md, on: on) { m.put(row, own) }
            }
        }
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
            Btn(icon: "minus", size: .s, tip: tr("縮小"), enabled: less != nil) { if let less { m.put(row, less.selfID) } }
            Txt(at?.text("name") ?? "\(zoom)%", mono: true, lines: 1, align: .center).frame(minWidth: u(52))
            Btn(icon: "plus", size: .s, tip: tr("拡大"), enabled: more != nil) { if let more { m.put(row, more.selfID) } }
        }
    }
}

private struct TextSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let id = row.selfID
        Kept(m, row) {
            Typed(row.text("value"), hint: id == "AppName" ? "Malakt Mahoz" : row.text("hint").isEmpty ? "sh -lc" : row.text("hint"), tip: row.text("name"), tag: "text:\(id)", small: false) { m.put(row, $0) }
                .frame(maxWidth: CONTROL)
        }
    }
}

private struct AutonomySetting: View {
    @ObservedObject var m: Mobile
    let row: Record
    @State private var open = false

    var body: some View {
        let rules = parsed
        let levels = rules["levels"] as? [[String: String]] ?? []
        let commands = rules["commands"] as? [[String: String]] ?? []
        let operations = rules["operations"] as? [[String: String]] ?? []
        VStack(alignment: .leading, spacing: s(2)) {
            Btn(icon: open ? "chevron-down" : "chevron-right", fill: .ghost, size: .s, tip: row.text("name"), tag: "autonomy") { open.toggle() }
            if open {
                ForEach(commands, id: \.self) { command in
                    let prefix = command["prefix"] ?? ""
                    HStack(spacing: s(1)) {
                        Text(prefix).monospaced().wide()
                        Btn(icon: "x", fill: .ghost, size: .s, tip: tr("削除"), tag: "rule-remove:\(prefix)") { change("command", prefix, "standard") }
                    }
                    picks(levels.filter { $0["id"] != "standard" }, command["level"], "command", prefix)
                }
                Typed("", hint: tr("コマンドの先頭"), tip: tr("コマンドの先頭"), tag: "rule-input", small: false) { typed in
                    let prefix = typed.trimmingCharacters(in: .whitespaces)
                    if !prefix.isEmpty { change("command", prefix, "ask") }
                }
                .id(commands.count)
                ForEach(operations, id: \.self) { operation in
                    let id = operation["id"] ?? ""
                    Text(operation["name"] ?? "").wide()
                    picks(levels, operation["level"], "operation", id)
                }
            }
        }
    }

    private var parsed: [String: Any] {
        let data = Data(row.text("value").utf8)
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    }

    private func picks(_ levels: [[String: String]], _ now: String?, _ kind: String, _ target: String) -> some View {
        Wrap(gap: s(1), end: true) {
            ForEach(levels, id: \.self) { level in
                let own = level["id"] ?? ""
                Chip(level["name"] ?? "", now == own, tag: "rule:\(target):\(own)", tip: "", hint: "") { change(kind, target, own) }
            }
        }
    }

    private func change(_ kind: String, _ target: String, _ level: String) {
        guard let data = try? JSONSerialization.data(withJSONObject: [kind: target, "level": level]),
            let text = String(data: data, encoding: .utf8)
        else { return }
        m.put(row, text)
    }
}

private struct AreaSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        HStack(alignment: .bottom, spacing: s(1)) {
            Typed(row.text("value"), hint: row.text("hint"), tip: row.text("name"), tag: "area:\(row.selfID)", lines: 2, small: false, high: u(72)) { m.put(row, $0) }
            Btn(icon: "check", fill: .ghost, size: .s, tip: tr("保存"), tag: "area-save:\(row.selfID)") { dismissKeyboard() }
        }
    }
}

private struct VersionSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let commit = row.text("commit")
        let newer = row.obj("newer")
        VStack(alignment: .trailing, spacing: s(1)) {
            HStack(spacing: 0) {
                Quiet(Mobile.version, lines: 1).accessibilityIdentifier("app-version")
                if !commit.isEmpty {
                    Quiet("+", lines: 1)
                    Btn(commit, fill: .ghost, size: .s, tag: "version-commit") { m.browse(row.text("page")) }
                }
            }
            if newer.text("from") == Mobile.version {
                HStack(spacing: s(2)) {
                    Quiet(newer.text("name"), lines: 1)
                    Plain(tr("ダウンロード", of: "save"), "download", tag: "update-download") { _ in m.browse(newer.text("url")) }
                }
            }
        }
    }
}

private struct UpdateSetting: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        OnOff(m.base.obj("jobs").flag("refresh"), tip: row.text("name"), tag: "switch:\(row.selfID)") { on in
            m.run {
                _ = try await m.send(native("job", ["command": "release_auto", "values": ["enabled": String(on)] as Record]))
                try await m.load()
            }
        }
    }
}

private struct FolderSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        let name = m.prefs.string(forKey: "downloads.\(m.profile).name") ?? ""
        HStack(spacing: s(1)) {
            Limit(max: 320) { Plain(name.isEmpty ? tr("毎回選ぶ") : name, "folder", tag: "download-folder", tip: tr("保存先")) { _ in pick() } }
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
            Plain(tr("消す"), tag: "wipe:\(row.selfID)") { _ in
                m.layers.confirm(tr("PC のブラウザのデータを消す"), tr("PC のアプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。"), tr("消す")) {
                    m.put(row, "")
                }
            }
        }
    }
}

private struct EraseSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Plain(tr("消す"), tag: "browser-erase") { _ in
            m.layers.confirm(tr("ブラウザのデータを消す"), tr("アプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。"), tr("消す")) {
                let store = Cookies.store(m.profile)
                store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) {}
            }
        }
    }
}

private struct LockSetting: View {
    @ObservedObject var m: Mobile

    var body: some View {
        Wrap(gap: s(1), end: true) {
            Chip(tr("なし"), !m.lockEnabled, tag: "lock:off") { if m.lockEnabled { m.authenticate(false) } }
            Chip(tr("パスキー"), m.lockEnabled, tag: "lock:on") { if !m.lockEnabled { m.authenticate(true) } }
        }
    }
}

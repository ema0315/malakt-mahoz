import EventKit
import SwiftUI

private func parsedDate(_ raw: String) -> Date? {
    let format = DateFormatter()
    format.locale = Locale(identifier: "en_US_POSIX")
    format.dateFormat = raw.count == 10 ? "yyyy-MM-dd" : "yyyy-MM-dd HH:mm"
    return format.date(from: raw.replacingOccurrences(of: "T", with: " "))
}

private func dated(_ date: Date?, day: Bool) -> String {
    guard let date else { return "" }
    let format = DateFormatter()
    format.locale = Locale(identifier: "en_US_POSIX")
    format.dateFormat = day ? "yyyy-MM-dd" : "yyyy-MM-dd HH:mm"
    return format.string(from: date)
}

private extension EKCalendarItem {
    var linkKey: String {
        guard let event = self as? EKEvent, event.hasRecurrenceRules || event.isDetached else { return calendarItemIdentifier }
        return "occurrence.\(Int64((event.occurrenceDate ?? event.startDate).timeIntervalSince1970)).\(calendarItemIdentifier)"
    }

    var rings: [Int] {
        let from = (self as? EKEvent)?.startDate ?? (self as? EKReminder)?.dueDateComponents.flatMap { Calendar.current.date(from: $0) }
        let before = (alarms ?? []).compactMap { alarm in alarm.absoluteDate.map { at in from.map { $0.timeIntervalSince(at) } } ?? -alarm.relativeOffset }
        return before.filter { $0 >= 0 && $0 <= 28 * 86_400 }.map { Int($0 / 60) }
    }

    var entry: Record {
        var made: Record = ["id": linkKey, "alarms": rings, "title": title ?? "", "description": notes ?? ""]
        if let event = self as? EKEvent {
            let start = event.startDate ?? Date()
            let end = event.endDate ?? start
            made["start"] = dated(start, day: event.isAllDay)
            made["due"] = dated(event.isAllDay ? max(start, end.addingTimeInterval(-1)) : end, day: event.isAllDay)
        } else if let reminder = self as? EKReminder {
            let parts = reminder.dueDateComponents
            made["due"] = dated(parts.flatMap { Calendar.current.date(from: $0) }, day: parts?.hour == nil)
            made["done"] = reminder.isCompleted
        }
        return made
    }
}

struct CalendarPair: Codable, Equatable {
    var calendar: String
    var space: String
}

@MainActor private final class CalendarPlan: ObservableObject {
    let m: Mobile
    let kind: EKEntityType
    @Published private(set) var pairs: [CalendarPair] = []
    @Published private(set) var calendars: [EKCalendar] = []
    @Published private(set) var places: [Record] = []
    @Published private(set) var busy = false
    @Published private(set) var fault = ""
    private var store = EKEventStore()
    private var profile = ""

    init(_ m: Mobile, _ kind: EKEntityType) {
        self.m = m
        self.kind = kind
        profile = m.profile
        pairs = kept(kind)
    }

    private var reminders: Bool { kind == .reminder }
    var free: [EKCalendar] { calendars.filter { place in !pairs.contains { $0.calendar == place.calendarIdentifier } } }
    var ready: Bool { pairs.contains { calendar($0) != nil && !space($0).isEmpty } }

    func calendar(_ pair: CalendarPair) -> EKCalendar? { calendars.first { $0.calendarIdentifier == pair.calendar } }
    func space(_ pair: CalendarPair) -> String { places.first { $0.selfID == pair.space }?.text("name") ?? "" }

    private func shelf(_ kind: EKEntityType) -> String { "agenda.\(profile).\(kind == .reminder ? "reminders" : "calendar")" }
    private func kept(_ kind: EKEntityType) -> [CalendarPair] {
        m.prefs.data(forKey: shelf(kind)).flatMap { try? JSONDecoder().decode([CalendarPair].self, from: $0) } ?? []
    }
    private func keep(_ next: [CalendarPair]) {
        guard let data = try? JSONEncoder().encode(next) else { return }
        withAnimation(quint(0.2)) { pairs = next }
        m.prefs.set(data, forKey: shelf(kind))
    }
    private func ties(_ calendar: String) -> String { "calendar.\(profile).\(calendar)" }
    private func links(_ calendar: String) -> [String: String] { m.prefs.dictionary(forKey: ties(calendar)) as? [String: String] ?? [:] }

    var allowed: Bool {
        let state = EKEventStore.authorizationStatus(for: kind)
        if #available(iOS 17.0, *) { return state == .fullAccess }
        return state == .authorized
    }

    func turn() {
        guard !busy else { return }
        profile = m.profile
        pairs = kept(kind)
        fault = ""
        if allowed && !pairs.isEmpty { run { [self] in try await look() } }
    }

    func add() {
        run { [self] in
            if !allowed {
                let given: Bool
                if #available(iOS 17.0, *) {
                    given = reminders ? try await store.requestFullAccessToReminders() : try await store.requestFullAccessToEvents()
                } else { given = try await store.requestAccess(to: kind) }
                guard given else { throw Failure(reminders ? tr("リマインダーへのアクセスを許可してください") : tr("カレンダーへのアクセスを許可してください")) }
                store = EKEventStore()
            }
            try await look()
            if calendars.isEmpty { throw Failure(reminders ? tr("リマインダーのリストがありません") : tr("カレンダーがありません")) }
            guard let next = free.first(where: \.allowsContentModifications) ?? free.first else { return }
            keep(pairs + [CalendarPair(calendar: next.calendarIdentifier, space: "")])
        }
    }

    func put(_ pair: CalendarPair, calendar: String? = nil, space: String? = nil) {
        guard !busy, let at = pairs.firstIndex(of: pair) else { return }
        var next = pairs
        next[at] = CalendarPair(calendar: calendar ?? pair.calendar, space: space ?? pair.space)
        keep(next)
    }

    func remove(_ pair: CalendarPair) {
        guard !busy else { return }
        keep(pairs.filter { $0 != pair })
        fault = ""
    }

    private func look() async throws {
        let asked = profile
        let found = try await m.send(native("agenda_places"), asked).rows("places")
        guard asked == profile else { return }
        places = found
        calendars = store.calendars(for: kind)
    }

    private func alive(_ key: String) -> Bool {
        let id = key.hasPrefix("occurrence.") ? key.split(separator: ".", maxSplits: 2).last.map(String.init) ?? key : key
        return store.calendarItem(withIdentifier: id) != nil
    }

    private func items(_ calendar: EKCalendar, _ links: [String: String]) async -> [String: EKCalendarItem] {
        let store = store
        var made: [String: EKCalendarItem] = [:]
        if reminders {
            let found: [EKReminder] = await withCheckedContinuation { done in
                store.fetchReminders(matching: store.predicateForReminders(in: [calendar])) { found in done.resume(returning: found ?? []) }
            }
            for item in found { made[item.linkKey] = item }
            return made
        }
        let today = Calendar.current.startOfDay(for: Date())
        let last = Calendar.current.date(byAdding: .year, value: 4, to: today) ?? today
        let old = links.keys.filter { $0.hasPrefix("occurrence.") }.compactMap { TimeInterval($0.split(separator: ".")[1]) }.min()
        let first = old.map { Date(timeIntervalSince1970: $0 - 86_400) } ?? today
        let (past, coming) = await Task.detached { () -> ([EKEvent], [EKEvent]) in
            let read = { (from: Date, to: Date) in store.events(matching: store.predicateForEvents(withStart: from, end: to, calendars: [calendar])) }
            return (first < today ? read(first, today) : [], read(today, last).sorted { $0.startDate < $1.startDate })
        }.value
        for event in past where links[event.linkKey] != nil { made[event.linkKey] = event }
        var series = Set<String>()
        for event in coming where event.startDate >= today || links[event.linkKey] != nil {
            let name = (event.calendarItemExternalIdentifier ?? event.calendarItemIdentifier).components(separatedBy: "/RID=")[0]
            let next = event.startDate >= today && (!(event.hasRecurrenceRules || event.isDetached) || series.insert(name).inserted)
            if next || links[event.linkKey] != nil { made[event.linkKey] = event }
        }
        for key in links.keys where made[key] == nil {
            guard let item = store.calendarItem(withIdentifier: key) as? EKEvent, item.calendar?.calendarIdentifier == calendar.calendarIdentifier,
                  !item.hasRecurrenceRules, !item.isDetached else { continue }
            made[key] = item
        }
        return made
    }

    func sync() {
        run { [self] in
            try await look()
            store.refreshSourcesIfNecessary()
            defer { m.run { try await self.m.load() } }
            var added = 0
            var updated = 0
            for pair in pairs {
                guard let calendar = calendar(pair), !space(pair).isEmpty else { continue }
                guard profile == m.profile, !m.locked else { return }
                let made = try await sync(pair, calendar)
                added += made.added
                updated += made.updated
            }
            var told: [String] = []
            if added > 0 { told.append(tr("追加 {n} 件", ["n": added])) }
            if updated > 0 { told.append(tr("更新 {n} 件", ["n": updated])) }
            m.layers.inform(told.isEmpty ? tr("変更なし") : told.joined(separator: "　"))
        }
    }

    private func sync(_ pair: CalendarPair, _ calendar: EKCalendar) async throws -> (added: Int, updated: Int) {
        let asked = profile
        var links = links(pair.calendar)
        let others = (kept(.event) + kept(.reminder)).map(\.calendar).filter { $0 != pair.calendar }
        let elsewhere = others.flatMap { self.links($0).filter { alive($0.key) }.map(\.value) }
        let found = await items(calendar, links)
        guard asked == m.profile, !m.locked else { throw CancellationError() }
        let made = try await m.send(native("agenda", [
            "kind": reminders ? "reminder" : "event", "workspace": pair.space, "writable": calendar.allowsContentModifications,
            "items": found.values.map(\.entry).sorted { $0.text("start") < $1.text("start") }, "links": links, "elsewhere": elsewhere,
        ]), asked)
        links.merge(made.obj("links").compactMapValues { $0 as? String }) { _, new in new }
        m.prefs.set(links, forKey: ties(pair.calendar))
        for write in made.rows("writes") {
            let entry = write.obj("entry")
            let rings = write["alarms"] as? [Int] ?? []
            let old = write.selfID.isEmpty ? nil : found[write.selfID]
            if !write.selfID.isEmpty && old == nil { continue }
            let key = reminders ? try remind(entry, old as? EKReminder, calendar, rings) : try event(entry, old as? EKEvent, calendar, rings)
            links[key] = write.text("link")
            if !write.selfID.isEmpty && key != write.selfID { links[write.selfID] = write.text("link") }
            m.prefs.set(links, forKey: ties(pair.calendar))
        }
        return (made["added"] as? Int ?? 0, made["updated"] as? Int ?? 0)
    }

    private func remind(_ entry: Record, _ old: EKReminder?, _ place: EKCalendar, _ rings: [Int]) throws -> String {
        let made = old ?? EKReminder(eventStore: store)
        let parts: Set<Calendar.Component> = entry.text("due").count == 10 ? [.year, .month, .day] : [.year, .month, .day, .hour, .minute]
        made.calendar = place
        made.title = entry.text("title")
        made.notes = entry.text("description")
        made.isCompleted = entry.flag("done")
        made.dueDateComponents = parsedDate(entry.text("due")).map { Calendar.current.dateComponents(parts, from: $0) }
        if let due = parsedDate(entry.text("due")) { for before in rings { made.addAlarm(EKAlarm(absoluteDate: due.addingTimeInterval(Double(-before * 60)))) } }
        try store.save(made, commit: true)
        return made.linkKey
    }

    private func event(_ entry: Record, _ old: EKEvent?, _ place: EKCalendar, _ rings: [Int]) throws -> String {
        guard let start = parsedDate(entry.text("start")), let end = parsedDate(entry.text("due")) else { throw Failure(tr("「{title}」の日時を読めませんでした", ["title": entry.text("title")])) }
        let day = entry.text("start").count == 10
        let made = old ?? EKEvent(eventStore: store)
        made.calendar = place
        made.title = entry.text("title")
        made.notes = entry.text("description")
        made.isAllDay = day
        made.startDate = start
        made.endDate = day ? Calendar.current.date(bySettingHour: 23, minute: 59, second: 59, of: end) ?? end : end
        for before in rings { made.addAlarm(EKAlarm(relativeOffset: Double(-before * 60))) }
        try store.save(made, span: .thisEvent, commit: true)
        return made.linkKey
    }

    private func run(_ block: @escaping @MainActor () async throws -> Void) {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        Task {
            defer {
                busy = false
                if profile != m.profile { turn() }
            }
            do { try await block() } catch is CancellationError {} catch { fault = error.localizedDescription }
        }
    }
}

struct CalendarSetting: View {
    @ObservedObject var m: Mobile
    let kind: EKEntityType
    @StateObject private var plan: CalendarPlan

    init(m: Mobile, kind: EKEntityType) {
        self.m = m
        self.kind = kind
        _plan = StateObject(wrappedValue: CalendarPlan(m, kind))
    }

    private var tag: String { kind == .reminder ? "reminders" : "calendar" }
    private var name: String { kind == .reminder ? tr("リスト") : tr("カレンダー") }
    private var icon: String { kind == .reminder ? "list-todo" : "calendar" }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            ForEach(plan.pairs, id: \.calendar) { pair in row(pair) }
            Wrap {
                if !plan.pairs.isEmpty {
                    Btn(tr("同期する"), "refresh-cw", size: .s, tag: "\(tag)-sync", enabled: plan.ready, busy: plan.busy) { plan.sync() }
                }
                Btn(plan.pairs.isEmpty ? tr("連携", of: "button") : tr("追加"), plan.pairs.isEmpty ? "calendar-sync" : "plus", fill: plan.pairs.isEmpty ? .framed : .ghost, size: .s, tag: "\(tag)-start", enabled: !plan.busy && (plan.calendars.isEmpty || !plan.free.isEmpty)) { plan.add() }
            }
            if !plan.fault.isEmpty { Txt(plan.fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task { plan.turn() }
        .onChange(of: m.profile) { _ in plan.turn() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(tag)
    }

    private func row(_ pair: CalendarPair) -> some View {
        let shown = plan.calendar(pair)?.title ?? tr("未選択")
        let space = plan.space(pair)
        return VStack(alignment: .leading, spacing: s(1.5)) {
            HStack(spacing: s(2)) {
                Select(shown, tag: "\(tag)-list:\(pair.calendar)", tip: name, icon: icon, small: true, enabled: !plan.busy, open: { rect in
                    m.layers.menu(rect, plan.calendars.map { one in
                        let mine = one.calendarIdentifier == pair.calendar
                        return Choice(one.title, "", mine, off: !mine && !plan.free.contains(one)) { plan.put(pair, calendar: one.calendarIdentifier) }
                    })
                })
                Spacer(minLength: 0)
                Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("連携を外す"), tag: "\(tag)-remove:\(pair.calendar)", enabled: !plan.busy) { leave(pair, shown) }
            }
            HStack(spacing: s(2)) {
                Icon("arrow-up-down", size: rem(0.875), tint: C.mutedText)
                Select(space.isEmpty ? tr("ワークスペース") : space, tag: "\(tag)-space:\(pair.calendar)", tip: tr("ワークスペース"), icon: "folder", small: true, enabled: !plan.busy, open: { rect in
                    m.layers.menu(rect, plan.places.map { one in Choice(one.text("name"), "", one.selfID == pair.space) { plan.put(pair, space: one.selfID) } })
                })
            }
        }
    }

    private func leave(_ pair: CalendarPair, _ shown: String) {
        m.layers.dialog(tr("連携を外す"), width: 440) { layer in
            Quiet(
                kind == .reminder
                    ? tr("「{name}」の連携を外していいですか？タスクとリマインダーは残ります。", ["name": shown])
                    : tr("「{name}」の連携を外していいですか？タスクと予定は残ります。", ["name": shown]),
                size: Size.SM
            )
            Foot {
                Btn(tr("キャンセル"), fill: .ghost, tag: "\(tag)-no") { m.layers.close(layer) }
                Btn(tr("外す"), fill: .danger, tag: "confirm") {
                    m.layers.close(layer)
                    plan.remove(pair)
                }
            }
        }
    }
}

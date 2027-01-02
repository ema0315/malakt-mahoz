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

private let ownName = "malakt-mahoz"
private let everywhere = "all"
private let unfiled = "unfiled"

struct CalendarPair: Codable, Equatable {
    var calendar: String
    var spaces: [String]
    var into: String

    private enum Field: String, CodingKey { case calendar, spaces, into, space }

    init(calendar: String, spaces: [String], into: String) {
        self.calendar = calendar
        self.spaces = spaces
        self.into = into
    }

    init(from decoder: Decoder) throws {
        let saved = try decoder.container(keyedBy: Field.self)
        let one = try saved.decodeIfPresent(String.self, forKey: .space) ?? ""
        calendar = try saved.decode(String.self, forKey: .calendar)
        spaces = try saved.decodeIfPresent([String].self, forKey: .spaces) ?? (one.isEmpty ? [] : [one])
        into = try saved.decodeIfPresent(String.self, forKey: .into) ?? (one.isEmpty ? unfiled : one)
    }

    func encode(to encoder: Encoder) throws {
        var saved = encoder.container(keyedBy: Field.self)
        try saved.encode(calendar, forKey: .calendar)
        try saved.encode(spaces, forKey: .spaces)
        try saved.encode(into, forKey: .into)
    }
}

private let settle: UInt64 = 1_500_000_000

@MainActor final class Agenda {
    private unowned let m: Mobile
    private var waiting: Task<Void, Never>?
    private var last: Task<Void, Never>?
    private var plans: [EKEntityType: CalendarPlan] = [:]
    private var told = ""

    init(_ m: Mobile) {
        self.m = m
        NotificationCenter.default.addObserver(forName: .EKEventStoreChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in self?.soon() }
        }
    }

    func soon() {
        waiting?.cancel()
        waiting = Task { [weak self] in
            try? await Task.sleep(nanoseconds: settle)
            guard !Task.isCancelled else { return }
            self?.start()
        }
    }

    func take(_ work: @escaping @MainActor () async throws -> Void) async throws {
        let before = last
        let next = Task {
            await before?.value
            try await work()
        }
        last = Task { _ = await next.result }
        try await next.value
    }

    private func start() {
        Task {
            do {
                try await take { [self] in try await pass() }
                told = ""
            } catch is CancellationError {
            } catch {
                guard told != error.localizedDescription else { return }
                told = error.localizedDescription
                m.fail(error)
            }
        }
    }

    private func pass() async throws {
        var changed = 0
        for kind in [EKEntityType.event, .reminder] {
            guard !m.locked, CalendarPlan.wants(m, kind) else { continue }
            let plan = plans[kind] ?? CalendarPlan(m, kind)
            plans[kind] = plan
            changed += try await plan.follow()
        }
        if changed > 0, !m.locked { try await m.load() }
    }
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
    var ready: Bool { pairs.contains { !$0.spaces.isEmpty } }

    func calendar(_ pair: CalendarPair) -> EKCalendar? { calendars.first { $0.calendarIdentifier == pair.calendar } }
    func checked(_ pair: CalendarPair, _ place: Record) -> Bool {
        pair.spaces.contains { $0 == everywhere || $0 == place.selfID || (place["within"] as? [String] ?? []).contains($0) }
    }
    func spaces(_ pair: CalendarPair) -> String {
        if pair.spaces.contains(everywhere) { return tr("すべて") }
        let chosen = places.filter { checked(pair, $0) }
        if chosen.count > 1 { return tr("{n} 件", ["n": chosen.count]) }
        return chosen.first?.text("name") ?? tr("ワークスペース")
    }
    func into(_ pair: CalendarPair) -> String { (places.first { $0.selfID == pair.into } ?? places.first { $0.selfID == unfiled })?.text("name") ?? "" }

    private static func shelf(_ profile: String, _ kind: EKEntityType) -> String { "agenda.\(profile).\(kind == .reminder ? "reminders" : "calendar")" }
    private static func kept(_ m: Mobile, _ profile: String, _ kind: EKEntityType) -> [CalendarPair] {
        m.prefs.data(forKey: shelf(profile, kind)).flatMap { try? JSONDecoder().decode([CalendarPair].self, from: $0) } ?? []
    }
    private static func ties(_ profile: String, _ calendar: String) -> String { "calendar.\(profile).\(calendar)" }
    private static func held(_ profile: String, _ calendar: String) -> String { "held.\(profile).\(calendar)" }
    private static func armed(_ profile: String, _ calendar: String) -> String { "armed.\(profile).\(calendar)" }
    private var own: String { "own.\(shelf(kind))" }
    private static func synced(_ m: Mobile, _ profile: String, _ kind: EKEntityType) -> [CalendarPair] {
        kept(m, profile, kind).filter { !$0.spaces.isEmpty && !m.prefs.bool(forKey: held(profile, $0.calendar)) }
    }
    private static func allowed(_ kind: EKEntityType) -> Bool {
        let state = EKEventStore.authorizationStatus(for: kind)
        if #available(iOS 17.0, *) { return state == .fullAccess }
        return state == .authorized
    }
    static func wants(_ m: Mobile, _ kind: EKEntityType) -> Bool { allowed(kind) && !synced(m, m.profile, kind).isEmpty }

    private func shelf(_ kind: EKEntityType) -> String { Self.shelf(profile, kind) }
    private func kept(_ kind: EKEntityType) -> [CalendarPair] { Self.kept(m, profile, kind) }
    private func keep(_ next: [CalendarPair]) {
        guard let data = try? JSONEncoder().encode(next) else { return }
        withAnimation(quint(0.2)) { pairs = next }
        m.prefs.set(data, forKey: shelf(kind))
    }
    private func ties(_ calendar: String) -> String { Self.ties(profile, calendar) }
    private func links(_ calendar: String) -> [String: String] { m.prefs.dictionary(forKey: ties(calendar)) as? [String: String] ?? [:] }

    var allowed: Bool { Self.allowed(kind) }

    func turn() {
        guard !busy else { return }
        profile = m.profile
        pairs = kept(kind)
        fault = ""
        if allowed && !pairs.isEmpty { run { [self] in try await look() } }
    }

    func unhold() {
        for pair in pairs { m.prefs.removeObject(forKey: Self.held(profile, pair.calendar)) }
        m.agenda.soon()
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
            guard let place = try dedicated(create: true) else { return }
            calendars = store.calendars(for: kind)
            m.prefs.set(true, forKey: Self.held(profile, place.calendarIdentifier))
            m.prefs.removeObject(forKey: Self.armed(profile, place.calendarIdentifier))
            keep([CalendarPair(calendar: place.calendarIdentifier, spaces: [everywhere], into: unfiled)])
        }
    }

    private func dedicated(create: Bool) throws -> EKCalendar? {
        let saved = m.prefs.string(forKey: own)
        let all = store.calendars(for: kind)
        if let found = all.first(where: { $0.calendarIdentifier == saved }) { return found }
        if let found = all.first(where: { $0.title == ownName && $0.allowsContentModifications }) {
            use(found)
            return found
        }
        guard create else { return nil }
        let usual = reminders ? store.defaultCalendarForNewReminders()?.source : store.defaultCalendarForNewEvents?.source
        let cloud = store.sources.filter { $0.sourceType == .calDAV && $0.title == "iCloud" }
        for source in cloud + [usual].compactMap({ $0 }) + store.sources.filter({ $0.sourceType == .local }) {
            let made = EKCalendar(for: kind, eventStore: store)
            made.title = ownName
            made.source = source
            do { try store.saveCalendar(made, commit: true) } catch {
                store.reset()
                continue
            }
            use(made)
            return made
        }
        throw Failure(reminders ? tr("専用のリストを作れませんでした") : tr("専用のカレンダーを作れませんでした"))
    }

    private func use(_ place: EKCalendar) {
        m.prefs.set(place.calendarIdentifier, forKey: own)
        m.prefs.removeObject(forKey: Self.armed(profile, place.calendarIdentifier))
    }

    private func settled(asked: Bool) async throws -> EKCalendar? {
        guard !pairs.isEmpty, let place = try dedicated(create: asked || m.prefs.string(forKey: own) == nil) else { return nil }
        calendars = store.calendars(for: kind)
        let id = place.calendarIdentifier
        let old = pairs.filter { $0.calendar != id }
        guard !old.isEmpty else { return place }
        let owner = profile
        var failed: Error?
        for pair in old {
            if let error = try await move(pair.calendar, to: place) { failed = error }
            guard owner == m.profile, !m.locked else { throw CancellationError() }
        }
        pairs = kept(kind)
        guard !pairs.isEmpty else { return nil }
        if let failed { throw failed }
        var seen = Set<String>()
        let spaces = pairs.flatMap(\.spaces).filter { seen.insert($0).inserted }
        if pairs.allSatisfy({ m.prefs.bool(forKey: Self.held(profile, $0.calendar)) }) { m.prefs.set(true, forKey: Self.held(profile, id)) }
        m.prefs.removeObject(forKey: Self.armed(profile, id))
        keep([CalendarPair(calendar: id, spaces: spaces.contains(everywhere) ? [everywhere] : spaces, into: pairs[0].into)])
        return place
    }

    private func move(_ from: String, to place: EKCalendar) async throws -> Error? {
        var left = links(from)
        let found = left.keys.reduce(into: [String: EKCalendarItem]()) { items, key in
            guard let item = store.calendarItem(withIdentifier: key), item.calendar?.calendarIdentifier == from,
                  item.calendar?.allowsContentModifications == true, !item.hasRecurrenceRules else { return }
            items[key] = item
        }
        let made = found.compactMapValues { $0.creationDate.map { Int($0.timeIntervalSince1970) } }
        let moves = try await m.send(native("agenda_moves", ["links": left, "made": made]), profile)["moves"] as? [String] ?? []
        guard kept(kind).contains(where: { $0.calendar == from }) else { return nil }
        var moved = links(place.calendarIdentifier)
        var failed: Error?
        for key in moves {
            guard let item = found[key] else { continue }
            item.calendar = place
            do {
                if let event = item as? EKEvent { try store.save(event, span: .thisEvent, commit: true) }
                if let reminder = item as? EKReminder { try store.save(reminder, commit: true) }
            } catch {
                item.reset()
                failed = error
                continue
            }
            moved[item.linkKey] = left[key]
            left[key] = nil
            m.prefs.set(moved, forKey: ties(place.calendarIdentifier))
            m.prefs.set(left, forKey: ties(from))
        }
        if failed == nil { m.prefs.removeObject(forKey: ties(from)) }
        return failed
    }

    func put(_ pair: CalendarPair, spaces: [String]? = nil, into: String? = nil) {
        guard let at = pairs.firstIndex(of: pair) else { return }
        if spaces?.isEmpty == true { m.prefs.removeObject(forKey: Self.armed(profile, pair.calendar)) }
        var next = pairs
        next[at] = CalendarPair(calendar: pair.calendar, spaces: spaces ?? pair.spaces, into: into ?? pair.into)
        keep(next)
    }

    func toggle(_ pair: CalendarPair, _ place: String) {
        run { [self] in
            let asked = profile
            let made = try await m.send(native("agenda_toggle", ["chosen": pair.spaces, "place": place]), asked)
            guard asked == profile else { return }
            put(pair, spaces: made["chosen"] as? [String] ?? [])
        }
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

    private func items(_ calendar: EKCalendar, _ links: [String: String]) async throws -> [String: EKCalendarItem] {
        let store = store
        var made: [String: EKCalendarItem] = [:]
        if reminders {
            let fetched: [EKReminder]? = await withCheckedContinuation { done in
                store.fetchReminders(matching: store.predicateForReminders(in: [calendar])) { found in done.resume(returning: found) }
            }
            guard let found = fetched else { throw Failure(tr("同期できませんでした")) }
            for item in found { made[item.linkKey] = item }
            return made
        }
        let today = Calendar.current.startOfDay(for: Date())
        let last = Calendar.current.date(byAdding: .year, value: 4, to: today) ?? today
        let old = links.keys.filter { $0.hasPrefix("occurrence.") }.compactMap { TimeInterval($0.split(separator: ".")[1]) }.min()
        let longest = Calendar.current.date(byAdding: .year, value: -4, to: today) ?? today
        let first = old.map { min(Date(timeIntervalSince1970: $0 - 86_400), longest) } ?? today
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
            try await m.agenda.take { [self] in
                guard let place = try await settled(asked: true) else { return }
                for pair in pairs {
                    guard let calendar = calendar(pair), calendar.calendarIdentifier == place.calendarIdentifier, !pair.spaces.isEmpty else { continue }
                    guard profile == m.profile, !m.locked else { return }
                    _ = try await sync(pair, calendar)
                }
            }
        }
    }

    func follow() async throws -> Int {
        profile = m.profile
        pairs = kept(kind)
        calendars = store.calendars(for: kind)
        var changed = 0
        guard try await settled(asked: false) != nil else { return 0 }
        for pair in Self.synced(m, profile, kind) {
            guard let calendar = calendar(pair) else { continue }
            guard profile == m.profile, !m.locked else { break }
            changed += try await sync(pair, calendar)
        }
        return changed
    }

    private func sync(_ pair: CalendarPair, _ calendar: EKCalendar) async throws -> Int {
        guard allowed else { throw Failure(reminders ? tr("リマインダーへのアクセスを許可してください") : tr("カレンダーへのアクセスを許可してください")) }
        let asked = profile
        var links = links(pair.calendar)
        let claims = pairs.filter { $0.calendar != pair.calendar && self.calendar($0)?.allowsContentModifications == true }.map(\.spaces)
        let others = (kept(.event) + kept(.reminder)).map(\.calendar).filter { $0 != pair.calendar }
        let elsewhere = others.flatMap { self.links($0).filter { alive($0.key) }.map(\.value) }
        let found = try await items(calendar, links)
        let gone = links.keys.filter { found[$0] == nil && !alive($0) }
        guard asked == m.profile, !m.locked else { throw CancellationError() }
        let made = try await m.send(native("agenda", [
            "kind": reminders ? "reminder" : "event", "workspaces": pair.spaces, "into": pair.into, "others": claims, "writable": calendar.allowsContentModifications,
            "items": found.values.map(\.entry).sorted { $0.text("start") < $1.text("start") }, "links": links, "elsewhere": elsewhere,
            "gone": gone, "fresh": !m.prefs.bool(forKey: Self.armed(asked, pair.calendar)),
        ]), asked)
        links.merge(made.obj("links").compactMapValues { $0 as? String }) { _, new in new }
        for key in made["dropped"] as? [String] ?? [] { links[key] = nil }
        m.prefs.set(links, forKey: ties(pair.calendar))
        for id in made["removes"] as? [String] ?? [] {
            if let event = found[id] as? EKEvent { try store.remove(event, span: .thisEvent, commit: true) }
            if let reminder = found[id] as? EKReminder { try store.remove(reminder, commit: true) }
            links[id] = nil
            m.prefs.set(links, forKey: ties(pair.calendar))
        }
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
        m.prefs.set(true, forKey: Self.armed(asked, pair.calendar))
        return ["added", "updated", "removed"].reduce(0) { $0 + (made[$1] as? Int ?? 0) }
    }

    private func remind(_ entry: Record, _ old: EKReminder?, _ place: EKCalendar, _ rings: [Int]) throws -> String {
        let made = old ?? EKReminder(eventStore: store)
        let parts: Set<Calendar.Component> = entry.text("due").count == 10 ? [.year, .month, .day] : [.year, .month, .day, .hour, .minute]
        made.calendar = place
        made.title = entry.text("title")
        made.notes = entry.text("description")
        made.isCompleted = entry.flag("done")
        let before = made.dueDateComponents.flatMap { Calendar.current.date(from: $0) }
        made.dueDateComponents = parsedDate(entry.text("due")).map { Calendar.current.dateComponents(parts, from: $0) }
        if let before, let due = made.dueDateComponents.flatMap({ Calendar.current.date(from: $0) }), due != before {
            made.alarms = made.alarms?.map { alarm in
                alarm.absoluteDate.map { EKAlarm(absoluteDate: $0.addingTimeInterval(due.timeIntervalSince(before))) } ?? alarm
            }
        }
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
    private var icon: String { kind == .reminder ? "list-todo" : "calendar" }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            ForEach(plan.pairs, id: \.calendar) { pair in card(pair) }
            Wrap {
                if !plan.pairs.isEmpty {
                    Btn(tr("同期する"), "refresh-cw", size: .s, tag: "\(tag)-sync", enabled: plan.ready, busy: plan.busy) { plan.sync() }
                }
                if plan.pairs.isEmpty {
                    Btn(tr("連携", of: "button"), "calendar-sync", fill: .framed, size: .s, tag: "\(tag)-start", enabled: !plan.busy) { plan.add() }
                }
            }
            if !plan.fault.isEmpty { Txt(plan.fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task { plan.turn() }
        .onDisappear { plan.unhold() }
        .onChange(of: m.profile) { _ in plan.turn() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(tag)
    }

    private func card(_ pair: CalendarPair) -> some View {
        let place = plan.calendar(pair)
        return VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: 0) {
                HStack(spacing: s(2)) {
                    if let place { Circle().fill(Color(cgColor: place.cgColor)).frame(width: s(2.5), height: s(2.5)) }
                    named(pair.calendar, place?.source.title ?? "").wide()
                }
                Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("連携を外す"), tag: "\(tag)-remove:\(pair.calendar)", enabled: !plan.busy) { leave(pair, ownName) }
            }
            line(tr("ワークスペース"), plan.spaces(pair), "layers", "\(tag)-space:\(pair.calendar)") { pick(.spaces, pair.calendar) }
            if kind == .event { line(tr("追加先"), plan.into(pair), "inbox", "\(tag)-into:\(pair.calendar)") { pick(.into, pair.calendar) } }
        }
        .padding(s(3))
        .pane(Round.lg)
    }

    private func named(_ calendar: String, _ account: String) -> some View {
        let name = Txt(ownName, lines: 1).accessibilityIdentifier("\(tag)-list:\(calendar)")
        let owner = Quiet(account, size: Size.SM, lines: 1)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: s(2)) {
                name
                owner
            }
            VStack(alignment: .leading, spacing: s(1)) {
                name
                owner
            }
        }
    }

    private func line(_ label: String, _ value: String, _ icon: String, _ tag: String, open: @escaping () -> Void) -> some View {
        let name = Quiet(label, size: Size.SM)
        let select = Select(value, tag: tag, tip: label, icon: icon, small: true, enabled: !plan.busy, open: { _ in open() })
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: s(2)) {
                name
                Spacer(minLength: 0)
                select
            }
            VStack(alignment: .leading, spacing: s(1)) {
                name
                select.frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }

    private func pick(_ what: CalendarPick.What, _ calendar: String) {
        let title = switch what {
        case .spaces: tr("ワークスペース")
        case .into: tr("追加先")
        }
        guard let at = plan.pairs.firstIndex(where: { $0.calendar == calendar }) else { return }
        m.layers.sheet(fit: true) { layer in
            CalendarPick(plan: plan, what: what, title: title, at: at, close: { m.layers.close(layer) })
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

private struct CalendarPick: View {
    enum What { case spaces, into }

    @ObservedObject var plan: CalendarPlan
    let what: What
    let title: String
    let at: Int
    let close: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: s(2)) {
            HStack(spacing: s(2)) {
                Txt(title, size: Size.LG, lines: 1).wide().accessibilityAddTraits(.isHeader)
                Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "dialog-close") { close() }
            }
            .padding(.horizontal, s(4))
            Scroll {
                VStack(alignment: .leading, spacing: s(2)) {
                    if plan.pairs.indices.contains(at) { rows(plan.pairs[at]) }
                }
                .padding(.horizontal, s(4))
                .padding(.bottom, s(6))
            }
        }
    }

    @ViewBuilder private func rows(_ pair: CalendarPair) -> some View {
        switch what {
        case .spaces:
            let every = pair.spaces.contains(everywhere)
            block { check("pick:\(everywhere)", tr("すべて"), "layers", every) { plan.toggle(pair, everywhere) } }
            block {
                ForEach(plan.places, id: \.selfID) { place in
                    check("pick:\(place.selfID)", place.text("name"), mark(place), plan.checked(pair, place)) { plan.toggle(pair, place.selfID) }
                }
            }
        case .into:
            block {
                ForEach(plan.places, id: \.selfID) { place in
                    let on = place.selfID == pair.into
                    row("pick:\(place.selfID)", place.text("name"), on, enabled: true) {
                        Icon(mark(place), size: rem(1), tint: C.mutedText)
                    } tail: {
                        if on { Icon("check", size: rem(1), tint: C.primary) }
                    } run: {
                        plan.put(pair, into: place.selfID)
                        close()
                    }
                }
            }
        }
    }

    private func mark(_ place: Record) -> String { place.selfID == unfiled ? "inbox" : "folder" }

    private func block<V: View>(@ViewBuilder _ content: () -> V) -> some View {
        VStack(spacing: 0) { content() }.wide().padding(.vertical, s(1)).pane(Round.lg)
    }

    private func check(_ tag: String, _ label: String, _ icon: String, _ on: Bool, run: @escaping () -> Void) -> some View {
        row(tag, label, on, enabled: !plan.busy) {
            Icon(icon, size: rem(1), tint: C.mutedText)
        } tail: {
            Icon(on ? "square-check" : "square", size: rem(1.25), tint: on ? C.primary : C.mutedText)
        } run: {
            run()
        }
    }

    private func row<Lead: View, Tail: View>(
        _ tag: String, _ label: String, _ on: Bool, enabled: Bool,
        @ViewBuilder lead: () -> Lead, @ViewBuilder tail: () -> Tail, run: @escaping () -> Void
    ) -> some View {
        HStack(spacing: s(2.5)) {
            lead()
            Txt(label, color: enabled ? nil : C.mutedText, lines: 1).wide()
            tail()
        }
        .padding(.horizontal, s(3))
        .frame(minHeight: TOUCH)
        .press(tag, label: label, enabled: enabled, active: C.pressed, on: on, run: run)
    }
}

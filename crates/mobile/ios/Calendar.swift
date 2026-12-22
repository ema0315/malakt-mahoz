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
    var parted: Bool { (self as? EKEvent)?.isDetached ?? false }

    var linkKey: String {
        guard let event = self as? EKEvent, event.hasRecurrenceRules || event.isDetached else { return calendarItemIdentifier }
        return "occurrence.\(Int64(event.startDate.timeIntervalSince1970)).\(calendarItemIdentifier)"
    }

    var record: Record {
        let reminder = self as? EKReminder
        let event = self as? EKEvent
        let parts = reminder?.dueDateComponents
        return json([
            "id": linkKey, "title": title ?? "", "description": notes ?? "",
            "due": dated(event?.startDate ?? parts.flatMap { Calendar.current.date(from: $0) }, day: event?.isAllDay ?? (parts?.hour == nil)),
            "status": reminder?.isCompleted == true ? "completed" : "needs_action",
            "modified": lastModifiedDate?.timeIntervalSince1970 ?? 0, "end": event?.endDate?.timeIntervalSince1970 ?? 0,
        ])
    }
}

@MainActor private final class CalendarPlan: ObservableObject {
    struct Row: Identifiable {
        let id: String
        let source: Record
        let before: Record
        let missing: Bool
        let diff: String
        var open: Bool { !missing && !diff.isEmpty }
    }

    let m: Mobile
    let kind: EKEntityType
    @Published private(set) var calendars: [EKCalendar] = []
    @Published private(set) var rows: [Row]?
    @Published private(set) var busy = false
    @Published var chosen = Set<String>()
    @Published var fault = ""
    @Published var changed = true
    @Published var selection = "" { didSet { if selection != oldValue { clear() } } }
    @Published var receiving = true { didSet { if receiving != oldValue { clear() } } }
    @Published var recurring = false { didSet { if recurring != oldValue { clear() } } }
    @Published var days = 90 { didSet { if days != oldValue { clear() } } }
    private var store = EKEventStore()
    private var profile = ""

    init(_ m: Mobile, _ kind: EKEntityType) {
        self.m = m
        self.kind = kind
    }

    private var reminders: Bool { kind == .reminder }
    var calendar: EKCalendar? { calendars.first { $0.calendarIdentifier == selection } }
    var open: [Row] { (rows ?? []).filter(\.open) }
    var missing: Int { (rows ?? []).filter(\.missing).count }
    var shown: [Row] { (rows ?? []).filter { !changed || $0.missing || !$0.diff.isEmpty } }
    private var stale: Failure { Failure("読み込んだあとで変わりました。読み込み直してください") }
    private var key: String { "calendar.\(profile).\(selection)" }
    private var links: [String: String] { m.prefs.dictionary(forKey: key) as? [String: String] ?? [:] }

    func clear() {
        rows = nil
        chosen = []
        fault = ""
    }

    var allowed: Bool {
        let state = EKEventStore.authorizationStatus(for: kind)
        if #available(iOS 17.0, *) { return state == .fullAccess }
        return state == .authorized
    }

    func start() {
        run { [self] in
            if !allowed {
                let given: Bool
                if #available(iOS 17.0, *) {
                    given = reminders ? try await store.requestFullAccessToReminders() : try await store.requestFullAccessToEvents()
                } else { given = try await store.requestAccess(to: kind) }
                guard given else { throw Failure(reminders ? "リマインダーへのアクセスを許可してください" : "カレンダーへのアクセスを許可してください") }
                store = EKEventStore()
            }
            calendars = store.calendars(for: kind)
            if calendar == nil { selection = calendars.first?.calendarIdentifier ?? "" }
            if calendars.isEmpty { throw Failure(reminders ? "リマインダーのリストがありません" : "カレンダーがありません") }
        }
    }

    private func difference(_ from: Record, _ to: Record?) -> String {
        guard let to, !to.isEmpty else { return "追加" }
        var made = [("title", "件名"), ("description", "説明"), ("due", "期限")].filter { from.text($0.0) != to.text($0.0) }.map(\.1)
        if reminders && (from.text("status") == "completed") != (to.text("status") == "completed") { made.append("完了") }
        return made.joined(separator: "・")
    }

    private func linked(_ key: String, _ store: EKEventStore) -> EKCalendarItem? {
        if key.hasPrefix("occurrence.") {
            guard receiving, recurring, !reminders, let calendar = store.calendar(withIdentifier: selection),
                  let part = key.split(separator: ".", maxSplits: 2).dropFirst().first, let seconds = TimeInterval(part) else { return nil }
            let start = Date(timeIntervalSince1970: seconds)
            let near = store.predicateForEvents(withStart: start.addingTimeInterval(-60), end: start.addingTimeInterval(60), calendars: [calendar])
            return store.events(matching: near).first { $0.linkKey == key }
        }
        guard let item = store.calendarItem(withIdentifier: key), item.calendar?.calendarIdentifier == selection,
              reminders ? item is EKReminder : item is EKEvent, !item.hasRecurrenceRules, !item.parted else { return nil }
        return item
    }

    private func items(_ calendar: EKCalendar) async -> [EKCalendarItem] {
        if reminders {
            return await withCheckedContinuation { done in
                store.fetchReminders(matching: store.predicateForReminders(in: [calendar])) { found in done.resume(returning: found ?? []) }
            }
        }
        let begin = Calendar.current.startOfDay(for: Date())
        let end = Calendar.current.date(byAdding: .day, value: days, to: begin) ?? begin
        return store.events(matching: store.predicateForEvents(withStart: begin, end: end, calendars: [calendar]))
    }

    func read() {
        run { [self] in
            guard let calendar else { return }
            clear()
            profile = m.profile
            store.refreshSourcesIfNecessary()
            let links = links
            let tasks = try await m.send(native("home"), profile).rows("tasks")
            var made: [Row] = []
            if receiving {
                let known = Dictionary(tasks.map { ($0.selfID, $0) }, uniquingKeysWith: { first, _ in first })
                var seen = Set<String>()
                for item in await items(calendar) where recurring && !reminders || !item.hasRecurrenceRules && !item.parted {
                    let row = item.record
                    guard seen.insert(row.selfID).inserted else { continue }
                    let task = links[row.selfID].flatMap { known[$0] }
                    made.append(Row(id: row.selfID, source: row, before: task ?? [:], missing: links[row.selfID] != nil && task == nil, diff: difference(row, task)))
                }
            } else {
                let back = Dictionary(links.map { ($0.value, $0.key) }, uniquingKeysWith: { first, _ in first })
                for task in tasks where reminders || parsedDate(task.text("due")) != nil {
                    let key = back[task.selfID]
                    if key?.hasPrefix("occurrence.") == true { continue }
                    let old = key.flatMap { linked($0, store) }?.record
                    made.append(Row(id: task.selfID, source: task, before: old ?? [:], missing: key != nil && old == nil, diff: difference(task, old)))
                }
            }
            guard profile == m.profile, !m.locked else { return }
            rows = made
        }
    }

    func toggle(_ id: String) {
        if chosen.contains(id) { chosen.remove(id) } else { chosen.insert(id) }
    }

    func apply() {
        run { [self] in
            let picked = (rows ?? []).filter { chosen.contains($0.id) }
            defer { m.run { try await self.m.load() } }
            for row in picked {
                try await put(row)
                chosen.remove(row.id)
                rows?.removeAll { $0.id == row.id }
            }
            clear()
            m.say("\(picked.count) 件を反映しました")
        }
    }

    private func put(_ row: Row) async throws {
        guard !m.locked, m.profile == profile, row.open else { throw stale }
        var links = links
        let task = receiving ? row.before : row.source
        let outside = receiving ? row.source : row.before
        let key = outside.selfID
        let id = task.selfID
        guard (links[key] ?? "") == (key.isEmpty ? "" : id), !key.isEmpty || !links.values.contains(id) else { throw stale }
        let form = try await m.send(native("edit", id.isEmpty ? ["kind": "task"] : ["kind": "task", "id": id]), profile)
        let original = form.obj("values")
        guard !m.locked, m.profile == profile, id.isEmpty || difference(task, original).isEmpty else { throw stale }
        let fresh = EKEventStore()
        guard let place = fresh.calendar(withIdentifier: selection) else { throw stale }
        let item = key.isEmpty ? nil : linked(key, fresh)
        if !key.isEmpty {
            guard let item, NSDictionary(dictionary: item.record).isEqual(to: outside) else { throw stale }
        }
        if receiving {
            var values = original
            for field in ["title", "description", "due"] { values[field] = outside.text(field) }
            if reminders {
                if outside.text("status") == "completed" { values["status"] = "completed" } else if values.text("status") == "completed" { values["status"] = "needs_action" }
            }
            links[key] = try await m.send(native("save", ["kind": "task", "id": id.isEmpty ? nil : id, "original": original, "values": values]), profile).selfID
        } else {
            guard place.allowsContentModifications else { throw Failure("このカレンダーには書き出せません") }
            let made = reminders ? try remind(task, item as? EKReminder, place, fresh) : try event(task, item as? EKEvent, place, fresh)
            links[made] = id
        }
        m.prefs.set(links, forKey: self.key)
    }

    private func remind(_ task: Record, _ old: EKReminder?, _ place: EKCalendar, _ store: EKEventStore) throws -> String {
        let made = old ?? EKReminder(eventStore: store)
        let parts: Set<Calendar.Component> = task.text("due").count == 10 ? [.year, .month, .day] : [.year, .month, .day, .hour, .minute]
        made.calendar = place
        made.title = task.text("title")
        made.notes = task.text("description")
        made.isCompleted = task.text("status") == "completed"
        made.dueDateComponents = parsedDate(task.text("due")).map { Calendar.current.dateComponents(parts, from: $0) }
        try store.save(made, commit: true)
        return made.calendarItemIdentifier
    }

    private func event(_ task: Record, _ old: EKEvent?, _ place: EKCalendar, _ store: EKEventStore) throws -> String {
        guard let due = parsedDate(task.text("due")) else { throw stale }
        let day = task.text("due").count == 10
        let long = old.flatMap { $0.isAllDay ? nil : $0.endDate.timeIntervalSince($0.startDate) } ?? 3600
        let span = old.map { $0.isAllDay ? max(1, Calendar.current.dateComponents([.day], from: $0.startDate, to: $0.endDate).day ?? 1) : 1 } ?? 1
        let made = old ?? EKEvent(eventStore: store)
        made.calendar = place
        made.title = task.text("title")
        made.notes = task.text("description")
        made.isAllDay = day
        made.startDate = due
        made.endDate = day ? Calendar.current.date(byAdding: .day, value: span, to: due) : due.addingTimeInterval(long)
        try store.save(made, span: .thisEvent, commit: true)
        return made.calendarItemIdentifier
    }

    private func run(_ block: @escaping @MainActor () async throws -> Void) {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        Task {
            defer { busy = false }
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
        VStack(alignment: .leading, spacing: s(2)) {
            if plan.calendars.isEmpty {
                Btn("連携", "calendar-sync", size: .s, tag: "\(tag)-start", busy: plan.busy) { plan.start() }
            } else {
                choices
                if let rows = plan.rows { list(rows) }
            }
            if !plan.fault.isEmpty { Txt(plan.fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task { if plan.allowed && plan.calendars.isEmpty { plan.start() } }
        .onChange(of: m.profile) { _ in plan.clear() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(tag)
    }

    private var choices: some View {
        Wrap {
            Select(plan.calendar?.title ?? "未選択", tag: "\(tag)-list", tip: kind == .reminder ? "リスト" : "カレンダー", icon: icon, small: true, enabled: !plan.busy, open: { rect in
                m.layers.menu(rect, plan.calendars.map { row in Choice(row.title, "", row.calendarIdentifier == plan.selection) { plan.selection = row.calendarIdentifier } })
            })
            HStack(spacing: s(1)) {
                Chip("取り込む", plan.receiving, icon: "download", tag: "\(tag)-in") { plan.receiving = true }
                Chip("書き出す", !plan.receiving, icon: "upload", tag: "\(tag)-out") { plan.receiving = false }
            }
            if plan.receiving && kind == .event {
                Select("\(plan.days) 日", tag: "calendar-days", tip: "期間", small: true, enabled: !plan.busy, open: { rect in
                    m.layers.menu(rect, [30, 90, 365].map { days in Choice("\(days) 日", "", days == plan.days) { plan.days = days } })
                })
                Chip("繰り返し", plan.recurring, icon: "repeat", tag: "calendar-repeat") { plan.recurring.toggle() }
            }
            Btn("読み込む", "refresh-cw", size: .s, tag: "\(tag)-read", enabled: plan.receiving || plan.calendar?.allowsContentModifications == true, busy: plan.busy) { plan.read() }
        }
    }

    private func list(_ rows: [CalendarPlan.Row]) -> some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Wrap {
                Quiet("変更 \(plan.open.count) 件" + (plan.missing > 0 ? " · 連携先なし \(plan.missing) 件" : ""))
                if rows.count > plan.open.count { Chip("変更だけ", plan.changed, tag: "\(tag)-changed") { plan.changed.toggle() } }
                if !plan.open.isEmpty {
                    Btn(plan.chosen.isEmpty ? "すべて選ぶ" : "選択を外す", fill: .ghost, size: .s, tag: "\(tag)-all") { plan.chosen = plan.chosen.isEmpty ? Set(plan.open.map(\.id)) : [] }
                }
            }
            LazyVStack(alignment: .leading, spacing: s(0.5)) { ForEach(plan.shown) { row in line(row) } }
            if !plan.chosen.isEmpty {
                HStack {
                    Spacer(minLength: 0)
                    Btn("\(plan.chosen.count) 件を反映", fill: .primary, size: .s, tag: "\(tag)-apply", busy: plan.busy) { plan.apply() }
                }
            }
        }
    }

    private func told(_ row: Record) -> String {
        [row.text("title"), row.text("due"), kind == .reminder ? (row.text("status") == "completed" ? "完了" : "未完了") : ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func line(_ row: CalendarPlan.Row) -> some View {
        let on = plan.chosen.contains(row.id)
        return HStack(alignment: .top, spacing: s(2)) {
            Check(on, tip: row.source.text("title"), tag: "\(tag)-check:\(row.id)", small: true) { if row.open { plan.toggle(row.id) } }
            VStack(alignment: .leading, spacing: s(0.5)) {
                Txt(told(row.source))
                if !row.before.isEmpty && told(row.before) != told(row.source) { Quiet("今の内容　\(told(row.before))") }
                if !row.before.isEmpty && row.before.text("description") != row.source.text("description") {
                    Quiet("説明　\(row.before.text("description")) → \(row.source.text("description"))", lines: 3)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Txt(row.missing ? "連携先なし" : row.diff.isEmpty ? "変更なし" : row.diff, size: Size.XS, color: row.missing ? C.danger : C.mutedText)
        }
        .padding(s(1))
        .opacity(row.open ? 1 : 0.6)
        .press("\(tag)-row:\(row.id)", label: told(row.source), enabled: row.open && !plan.busy, corner: Round.md, on: on) { plan.toggle(row.id) }
    }
}

import SwiftUI
import EventKit

@MainActor
struct CalendarSync: View {
    @ObservedObject var m: Mobile
    let reminders: Bool
    @State private var store = EKEventStore()
    @State private var calendars: [EKCalendar] = []
    @State private var selection = ""
    @State private var receiving = true
    @State private var records: [Record] = []
    @State private var chosen = Set<String>()
    @State private var note = ""
    @State private var busy = false
    private var kind: EKEntityType { reminders ? .reminder : .event }
    private var calendar: EKCalendar? { calendars.first(where:{$0.calendarIdentifier == selection}) }
    private var linkKey: String { "calendar."+m.profile+"."+selection }

    static func date(_ raw: String) -> Date? {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier:"en_US_POSIX")
        formatter.dateFormat = raw.count == 10 ? "yyyy-MM-dd" : "yyyy-MM-dd HH:mm"
        return formatter.date(from:raw.replacingOccurrences(of:"T",with:" "))
    }

    static func stamp(_ date: Date?, day:Bool) -> String {
        guard let date else {return ""}
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier:"en_US_POSIX")
        formatter.dateFormat = day ? "yyyy-MM-dd":"yyyy-MM-dd HH:mm"
        return formatter.string(from:date)
    }

    private func request() async throws {
        let granted:Bool
        if #available(iOS 17.0,*) {
            if reminders { granted = try await store.requestFullAccessToReminders() }
            else { granted = try await store.requestFullAccessToEvents() }
        } else {
            granted = try await store.requestAccess(to:kind)
        }
        guard granted else { throw Failure(message:"この機能には端末のアクセス許可が必要です") }
        calendars = store.calendars(for:kind)
        selection = calendars.first?.calendarIdentifier ?? ""
        note = calendars.isEmpty ? "利用できるリストがありません" : "対象と方向を選び、読み込んでください。"
    }

    private func read() async throws {
        guard let calendar else {return}
        records = []
        chosen = []
        let links = m.prefs.dictionary(forKey:linkKey) as? [String:String] ?? [:]
        let tasks = try await m.send("native",["action":"home"]).rows("tasks")
        if receiving {
            let items:[EKCalendarItem]
            if reminders {
                items = await withCheckedContinuation { done in
                    store.fetchReminders(matching:store.predicateForReminders(in:[calendar])) { list in
                        done.resume(returning:list ?? [])
                    }
                }
            } else {
                let begin = Calendar.current.startOfDay(for:Date())
                let end = Calendar.current.date(byAdding:.day,value:90,to:begin) ?? begin
                items = store.events(matching:store.predicateForEvents(withStart:begin,end:end,calendars:[calendar]))
            }
            for item in items where !item.hasRecurrenceRules && !item.isDetachedOccurrence {
                let key = item.calendarItemIdentifier
                let date = (item as? EKReminder)?.dueDateComponents
                let due = Self.stamp((item as? EKEvent)?.startDate ?? date.flatMap { Calendar.current.date(from:$0) },day:(item as? EKEvent)?.isAllDay ?? (date?.hour == nil))
                let linked = tasks.first { $0.text("id") == links[key] }
                records.append(["id":key,"target":linked?.text("id") ?? "","title":item.title ?? "","description":item.notes ?? "","due":due,"done":(item as? EKReminder)?.isCompleted ?? false,"before":linked ?? [:]])
            }
        } else {
            records = tasks.filter { reminders || Self.date($0.text("due")) != nil }
        }
        note = "\(records.count) 件。反映したい項目だけ選んでください。"
    }

    private func apply(_ row:Record) async throws {
        guard let calendar else {return}
        var links = m.prefs.dictionary(forKey:linkKey) as? [String:String] ?? [:]
        let id = row.text("id")
        if receiving {
            var request:Record = ["action":"edit","kind":"task"]
            if !row.text("target").isEmpty { request["id"] = row.text("target") }
            let f = try await m.send("native",request)
            let original = f["values"] as? [String:String] ?? [:]
            var values = original
            let before = row.record("before")
            for key in ["title","description","due"] {
                if !before.isEmpty && before.text(key) != (original[key] ?? "") { throw Failure(message:"変更がありました。読み込み直してください") }
                values[key] = row.text(key)
            }
            if reminders {
                if row.flag("done") {values["status"] = "completed"}
                else if values["status"] == "completed" {values["status"] = "needs_action"}
            }
            request["action"] = "save"
            request["original"] = original
            request["values"] = values
            let result = try await m.send("native",request)
            links[id] = result.text("id")
        } else {
            let old = links.first { $0.value == id }?.key
            let item = old.flatMap { store.calendarItem(withIdentifier:$0) }
            if old != nil && (item == nil || item?.calendar.calendarIdentifier != selection) { throw Failure(message:"連携先の変更を確認してください") }
            let due = Self.date(row.text("due"))
            if reminders {
                let r = item as? EKReminder ?? EKReminder(eventStore:store)
                r.calendar = calendar
                r.title = row.text("title")
                r.notes = row.text("description")
                r.isCompleted = row.text("status") == "completed"
                r.dueDateComponents = due.map { Calendar.current.dateComponents(row.text("due").count == 10 ? [.year,.month,.day] : [.year,.month,.day,.hour,.minute],from:$0) }
                try store.save(r,commit:true)
                links[r.calendarItemIdentifier] = id
            } else if let due {
                let event = item as? EKEvent ?? EKEvent(eventStore:store)
                let duration = (item as? EKEvent).map { $0.endDate.timeIntervalSince($0.startDate) } ?? 3600
                event.calendar = calendar
                event.title = row.text("title")
                event.notes = row.text("description")
                event.isAllDay = row.text("due").count == 10
                event.startDate = due
                event.endDate = event.isAllDay ? Calendar.current.date(byAdding:.day,value:1,to:due) : due.addingTimeInterval(duration)
                try store.save(event,span:.thisEvent,commit:true)
                links[event.calendarItemIdentifier] = id
            }
        }
        m.prefs.set(links,forKey:linkKey)
    }

    private func run(_ action:@escaping () async throws -> Void) {
        busy = true
        Task {
            defer { busy = false }
            do { try await action() } catch { note = error.localizedDescription }
        }
    }

    var body: some View {
        Form {
            Text(reminders ? "選んだリストの単発のリマインダーと、タスクのタイトル・説明・期限・完了を同期します。" : "端末に登録済みのカレンダーで、今日から 90 日間の単発の予定を読み込みます。書き出しは期限のあるタスクが対象です。")
            Text("選んだ方向にタイトル・説明・日時を反映します。連携済みの項目は上書きされます。削除は同期しません。").font(.footnote)
            if calendars.isEmpty {
                Button("アクセスを許可して一覧を開く") { run { try await request() } }
            } else {
                Picker("連携先",selection:$selection) {
                    ForEach(calendars,id:\.calendarIdentifier) { item in Text(item.title).tag(item.calendarIdentifier) }
                }.onChange(of:selection) { _ in records = []; chosen = [] }
                Picker("方向",selection:$receiving) {
                    Text("タスクへ読み込む").tag(true)
                    Text("端末に書き出す").tag(false)
                }.onChange(of:receiving) { _ in records = []; chosen = [] }
                Button("一覧を読み込む") { run {try await read()} }
                    .disabled(!receiving && calendar?.allowsContentModifications != true)
            }
            Text(note).font(.footnote)
            ForEach(records,id:\.selfID) { row in
                Button {
                    let id = row.text("id")
                    if !chosen.insert(id).inserted { chosen.remove(id) }
                } label: {
                    Label(row.text("title")+"  "+row.text("due"),systemImage:chosen.contains(row.text("id")) ? "checkmark.circle.fill" : "circle")
                }
            }
        }.navigationTitle(reminders ? "リマインダー" : "カレンダー")
        .safeAreaInset(edge:.bottom) {
            if !chosen.isEmpty {
                Button("選択した \(chosen.count) 件を反映") {
                    run {
                        for row in records where chosen.contains(row.text("id")) {
                            try await apply(row)
                            chosen.remove(row.text("id"))
                        }
                        records = []
                        note = "反映しました"
                        m.refresh()
                    }
                }.buttonStyle(.borderedProminent).padding()
            }
        }.disabled(busy)
    }
}

private extension EKCalendarItem {
    var isDetachedOccurrence: Bool { (self as? EKEvent)?.isDetached ?? false }
}

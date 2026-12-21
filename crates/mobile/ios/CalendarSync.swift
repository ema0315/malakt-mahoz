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
    @State private var days = 90
    @State private var recurring = false
    static func occurrenceKey(_ id:String,start:Date)->String {
        "occurrence."+String(Int64(start.timeIntervalSince1970))+"."+id
    }
    private func identifier(_ item:EKCalendarItem) -> String {
        if let event=item as? EKEvent,event.hasRecurrenceRules || event.isDetachedOccurrence {
            return Self.occurrenceKey(item.calendarItemIdentifier,start:event.startDate)
        }
        return item.calendarItemIdentifier
    }
    @State private var loadedProfile = ""
    @State private var changesOnly = true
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

    static func difference(_ from:Record,_ to:Record?,reminders:Bool) -> String {
        guard let to else {return "追加"}
        let fields = [("title","件名"),("description","説明"),("due","期限"),("status","完了")]
        let changed = fields.compactMap { key,label -> String? in
            if key == "status" {
                return reminders && ((from.text(key)=="completed") != (to.text(key)=="completed")) ? label : nil
            }
            return from.text(key) != to.text(key) ? label : nil
        }
        return changed.isEmpty ? "" : "更新　"+changed.joined(separator:"・")
    }

    private func record(_ item:EKCalendarItem)->Record {
        let reminder = item as? EKReminder
        let event = item as? EKEvent
        let date = reminder?.dueDateComponents
        let due = Self.stamp(event?.startDate ?? date.flatMap { Calendar.current.date(from:$0) },day:event?.isAllDay ?? (date?.hour == nil))
        return ["id":identifier(item),"title":item.title ?? "","description":item.notes ?? "","due":due,
                "status":reminder?.isCompleted == true ? "completed" : "needs_action",
                "modified":item.lastModifiedDate?.timeIntervalSince1970 ?? 0,
                "end":event?.endDate?.timeIntervalSince1970 ?? 0]
    }

    private func linked(_ key:String,using source:EKEventStore?=nil)->EKCalendarItem? {
        if key.hasPrefix("occurrence.") {
            guard receiving,recurring,!reminders,let source,
                  let calendar=source.calendar(withIdentifier:selection),
                  let part=key.split(separator:".",maxSplits:2).dropFirst().first,let seconds=TimeInterval(part) else {return nil}
            let start=Date(timeIntervalSince1970:seconds)
            let query=source.predicateForEvents(withStart:start.addingTimeInterval(-60),end:start.addingTimeInterval(60),calendars:[calendar])
            return source.events(matching:query).first(where:{identifier($0)==key})
        }
        guard let item=(source ?? store).calendarItem(withIdentifier:key),item.calendar?.calendarIdentifier==selection,
              (reminders ? item is EKReminder : item is EKEvent),!item.hasRecurrenceRules,!item.isDetachedOccurrence else {return nil}
        return item
    }

    private func read() async throws {
        guard let calendar else {return}
        records = []
        chosen = []
        loadedProfile=m.profile
        let links = m.prefs.dictionary(forKey:linkKey) as? [String:String] ?? [:]
        let tasks = try await m.send("native",["action":"home"],target:loadedProfile).rows("tasks")
        guard loadedProfile == m.profile,!m.locked else {return}
        let byID=Dictionary(uniqueKeysWithValues:tasks.map { ($0.text("id"),$0) })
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
                let end = Calendar.current.date(byAdding:.day,value:days,to:begin) ?? begin
                items = store.events(matching:store.predicateForEvents(withStart:begin,end:end,calendars:[calendar]))
            }
            var seen=Set<String>()
            for item in items where (recurring && !reminders) || (!item.hasRecurrenceRules && !item.isDetachedOccurrence) {
                let row=record(item)
                let key=identifier(item)
                guard seen.insert(key).inserted else {continue}
                let task=links[key].flatMap {byID[$0]}
                let missing=links[key] != nil && task == nil
                records.append(["id":key,"source":row,"before":task ?? [:],"missing":missing,"diff":Self.difference(row,task,reminders:reminders)])
            }
        } else {
            let reverse=Dictionary(links.map {($0.value,$0.key)},uniquingKeysWith:{first,_ in first})
            for task in tasks where reminders || Self.date(task.text("due")) != nil {
                let id=task.text("id")
                let key=reverse[id]
                if key?.hasPrefix("occurrence.")==true {continue}
                let old=key.flatMap {linked($0)}.map {record($0)}
                records.append(["id":id,"source":task,"before":old ?? [:],"missing":key != nil && old == nil,"diff":Self.difference(task,old,reminders:reminders)])
            }
        }
        note = "全"+String(records.count)+"件　変更 "+String(changes.count)+"件　要確認 "+String(records.filter{$0.flag("missing")}.count)+"件"
    }

    private var changes:[Record] { records.filter { !$0.text("diff").isEmpty && !$0.flag("missing") } }

    private func apply(_ row:Record) async throws {
        let stale = Failure(message:"読み込み後に変更がありました。一覧を読み込み直してください")
        guard calendar != nil,!m.locked,m.profile==loadedProfile,!row.flag("missing") else {throw stale}
        var links = m.prefs.dictionary(forKey:linkKey) as? [String:String] ?? [:]
        let source=row.record("source")
        let before=row.record("before")
        let task=receiving ? before : source
        let external=receiving ? source : before
        let key=external.text("id")
        let id=task.text("id")
        guard (links[key] ?? "") == (key.isEmpty ? "" : id),
              !key.isEmpty || !links.values.contains(id) else {throw stale}
        var request:Record = ["action":"edit","kind":"task"]
        if !id.isEmpty { request["id"]=id }
        let f = try await m.send("native",request,target:loadedProfile)
        let original = f["values"] as? [String:String] ?? [:]
        guard !m.locked,m.profile==loadedProfile,(!id.isEmpty ? Self.difference(task,original as Record,reminders:reminders).isEmpty : true) else {throw stale}
        let fresh=EKEventStore()
        guard let destination=fresh.calendar(withIdentifier:selection) else {throw stale}
        let item=key.isEmpty ? nil : linked(key,using:fresh)
        if !key.isEmpty {
            guard let item,NSDictionary(dictionary:record(item)).isEqual(to:external) else {throw stale}
        }
        if receiving {
            var values=original
            for field in ["title","description","due"] {values[field]=source.text(field)}
            if reminders {
                if source.text("status")=="completed" {values["status"]="completed"}
                else if values["status"]=="completed" {values["status"]="needs_action"}
            }
            request["action"]="save"
            request["original"]=original
            request["values"]=values
            let result=try await m.send("native",request,target:loadedProfile)
            links[key]=result.text("id")
        } else {
            guard destination.allowsContentModifications else {throw stale}
            let due=Self.date(task.text("due"))
            let day=task.text("due").count==10
            if reminders {
                let r=item as? EKReminder ?? EKReminder(eventStore:fresh)
                r.calendar=destination
                r.title=task.text("title")
                r.notes=task.text("description")
                r.isCompleted=task.text("status")=="completed"
                r.dueDateComponents=due.map {Calendar.current.dateComponents(day ? [.year,.month,.day] : [.year,.month,.day,.hour,.minute],from:$0)}
                try fresh.save(r,commit:true)
                links[r.calendarItemIdentifier]=id
            } else if let due {
                let event=item as? EKEvent ?? EKEvent(eventStore:fresh)
                let existing=item as? EKEvent
                let duration=existing.flatMap { $0.isAllDay ? nil : $0.endDate.timeIntervalSince($0.startDate) } ?? 3600
                let span=existing.map { $0.isAllDay ? max(1,Calendar.current.dateComponents([.day],from:$0.startDate,to:$0.endDate).day ?? 1) : 1 } ?? 1
                event.calendar=destination
                event.title=task.text("title")
                event.notes=task.text("description")
                event.isAllDay=day
                event.startDate=due
                event.endDate=day ? Calendar.current.date(byAdding:.day,value:span,to:due) : due.addingTimeInterval(duration)
                try fresh.save(event,span:.thisEvent,commit:true)
                links[event.calendarItemIdentifier]=id
            }
        }
        m.prefs.set(links,forKey:"calendar."+loadedProfile+"."+selection)
    }

    private func run(_ action:@escaping () async throws -> Void) {
        busy = true
        Task {
            defer { busy = false }
            do { try await action() } catch { note = error.localizedDescription }
        }
    }

    private func summary(_ row:Record)->String {
        let status = reminders ? (row.text("status")=="completed" ? "完了" : "未完了") : ""
        return [row.text("title"),row.text("due"),status].filter{!$0.isEmpty}.joined(separator:"　")
    }

    var body: some View {
        Form {
            Text(reminders ? "選んだリストの単発のリマインダーと、タスクのタイトル・説明・期限・完了を同期します。" : "端末に登録済みのカレンダーで、今日から指定期間の予定を読み込みます。書き出しは期限のあるタスクが対象です。")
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
                if receiving && !reminders {
                    Toggle("繰り返し予定も各回のタスクにする",isOn:$recurring)
                        .onChange(of:recurring) { _ in records=[];chosen=[] }
                    if recurring {Text("各回の開始日時で区別します。時刻を変更した回は新規となる場合があります。繰り返し予定には書き戻しません。").font(.caption)}
                    Picker("読み込み期間",selection:$days) {
                        ForEach([30,90,365],id:\.self) { n in Text("今日から "+String(n)+"日").tag(n) }
                    }.onChange(of:days) { _ in records=[];chosen=[] }
                }
                Button("一覧を読み込む") { run {try await read()} }
                    .disabled(!receiving && calendar?.allowsContentModifications != true)
            }
            Text(note).font(.footnote)
            if !records.isEmpty {
                Toggle("変更のある項目だけ表示",isOn:$changesOnly)
                Button(chosen.isEmpty ? "変更をすべて選択" : "選択を解除") {
                    chosen=chosen.isEmpty ? Set(changes.map { $0.text("id") }) : []
                }.disabled(changes.isEmpty)
            }
            ForEach(records.filter { !changesOnly || !$0.text("diff").isEmpty || $0.flag("missing") },id:\.selfID) { row in
                let source=row.record("source")
                let before=row.record("before")
                Button {
                    let id=row.text("id")
                    if !chosen.insert(id).inserted {chosen.remove(id)}
                } label: {
                    VStack(alignment:.leading,spacing:4) {
                        Label(row.flag("missing") ? "連携先を確認してください" : (row.text("diff").isEmpty ? "変更なし" : row.text("diff")),systemImage:chosen.contains(row.text("id")) ? "checkmark.circle.fill" : "circle")
                        if !before.isEmpty { Text("現在　"+summary(before)).font(.caption).foregroundStyle(.secondary) }
                        Text(summary(source))
                        if before.text("description") != source.text("description") {
                            Text("説明　"+before.text("description")+" → "+source.text("description")).font(.caption)
                        }
                    }
                }.disabled(row.flag("missing") || row.text("diff").isEmpty)
            }
        }.navigationTitle(reminders ? "リマインダー" : "カレンダー")
        .safeAreaInset(edge:.bottom) {
            if !chosen.isEmpty {
                Button("選択した \(chosen.count) 件を反映") {
                    run {
                        let selected=records.filter {chosen.contains($0.text("id"))}
                        defer {m.refresh()}
                        for row in selected {
                            try await apply(row)
                            chosen.remove(row.text("id"))
                            records.removeAll {$0.selfID == row.selfID}
                        }
                        records = []
                        note = String(selected.count)+"件を反映しました"
                    }
                }.buttonStyle(.borderedProminent).padding()
            }
        }.disabled(busy)
    }
}

private extension EKCalendarItem {
    var isDetachedOccurrence: Bool { (self as? EKEvent)?.isDetached ?? false }
}

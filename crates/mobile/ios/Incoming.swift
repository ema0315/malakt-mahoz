import SwiftUI
import UserNotifications

struct RemoveFilter:View {
    @ObservedObject var m:Mobile
    let id:String
    @State private var confirm = false
    var body:some View {
        Button("ルールを削除",role:.destructive) { confirm = true }
        .confirmationDialog("ルールを削除しますか？",isPresented:$confirm) {
            Button("削除",role:.destructive) {
                Task {
                    do {
                        _ = try await m.send("native",["action":"incoming","command":"remove","values":["id":id]])
                        m.refresh()
                    } catch { m.error = error.localizedDescription }
                }
            }
        }
    }
}

struct IncomingList:View {
    @ObservedObject var m:Mobile
    @State private var note = ""
    @State private var busy = false
    @State private var app = ""
    @State private var subject = ""
    @State private var bodyText = ""
    private func submit() async {
        let target = m.profile
        guard !m.locked,!busy else {return}
        busy = true
        defer {busy = false}
        do {
            let fields = ["source":"os","app":app,"title":subject,"body":bodyText]
            let result = try await m.send("native",["action":"incoming","command":"capture","values":fields],target:target)
            guard !m.locked,m.profile == target else {return}
            if result.flag("changed") {
                subject = ""
                bodyText = ""
                note = "ルールに一致した通知を追加しました"
                m.refresh()
            } else {note = "ルールに一致しないか、取り込み済みです"}
        } catch {note = error.localizedDescription}
    }
    private func fetch() async {
        let target = m.profile
        busy = true
        defer { busy = false }
        do {
            let alerts = await UNUserNotificationCenter.current().deliveredNotifications()
            var changes = 0
            for alert in alerts {
                guard !m.locked,m.profile == target else { return }
                let body = alert.request.content
                let fields = ["source":"os","app":"Malakt Mahoz","title":body.title,"body":body.body]
                let out = try await m.send("native",["action":"incoming","command":"capture","values":fields],target:target)
                if out.flag("changed") { changes += 1 }
            }
            note = "ルールに一致した新しい通知　\(changes) 件"
            m.refresh()
        } catch { note = error.localizedDescription }
    }
    var body:some View {
        if m.home.record("jobs").flag("os") {
            DisclosureGroup("ほかのアプリの通知を貼り付ける") {
                TextField("通知元のアプリ",text:$app)
                TextField("件名",text:$subject)
                TextField("通知本文",text:$bodyText,axis:.vertical)
                Button("ルールを照合して取り込む") {Task {await submit()}}
                    .disabled(busy || app.isEmpty || (subject.isEmpty && bodyText.isEmpty))
            }
            Button("このアプリの通知を取得") { Task { await fetch() } }.disabled(busy)
        }
        if !note.isEmpty { Text(note) }
        if m.home.rows("caught").isEmpty { Text("一致した通知はありません。外部通知のルールを追加して有効にしてください。") }
        ForEach(m.home.rows("caught"),id:\.selfID) { row in
            Section(row.text("app")+"　"+row.text("rule")) {
                Text(row.text("name")).bold()
                Text(row.text("body")).textSelection(.enabled)
                Button("メイン bot に送る下書きを開く") { m.notificationDraft(row.selfID) }
                Button("一覧から削除",role:.destructive) {
                    Task {
                        do {
                            _ = try await m.send("native",["action":"incoming","command":"dismiss","values":["id":row.selfID]])
                            m.refresh()
                        } catch { m.error = error.localizedDescription }
                    }
                }
            }
        }
    }
}

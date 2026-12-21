import SwiftUI

@MainActor
extension Mobile {
    @discardableResult func pulse(scheduled:Bool = false, manual:Bool = false,localOnly:Bool = false) async -> Bool {
        var success = true
        let target = profile
        guard BackgroundWork.begin(target) else {return false}
        defer {BackgroundWork.finish(target)}
        let jobs = home.record("jobs")
        for (command,minutes) in [("tick",1),("daily",1),("routine",1),("watch",Int(jobs.text("interval")) ?? 15),("release",1440)] {
            if Task.isCancelled || locked || busy || form != nil || target != profile || !phase.isEmpty { return false }
            if scheduled && !BackgroundWork.allowed(target) { return false }
            if localOnly && command != "tick" {continue}
            if command == "routine" && !jobs.flag("auto") { continue }
            if command == "watch" && !jobs.flag("watch") { continue }
            if command == "release" && !jobs.flag("refresh") { continue }
            let key = "last."+target+"."+command
            let now = Date().timeIntervalSince1970
            if !(manual && command=="tick") && now - prefs.double(forKey:key) < Double(minutes*60) { continue }
            prefs.set(now,forKey:key)
            let ok=await backgroundJob(command,target:target,scheduled:scheduled)
            if Task.isCancelled || target != profile || locked || (scheduled && !BackgroundWork.allowed(target)) {return false}
            BackgroundWork.record(target,command,ok)
            if !ok {
                success = false
                prefs.set(now-Double(minutes*60)+60,forKey:key)
            }
        }
        return success
    }

    @discardableResult func backgroundJob(_ command:String,target:String,id:String = "",scheduled:Bool = false) async -> Bool {
        guard !locked, target == profile, !Task.isCancelled else { return false }
        do {
            var fields = ["id":id]
            if ["watch","routine","icon","daily"].contains(command),let config = try AIConnection.read(target) {
                fields.merge(config.values) { _,new in new }
            }
            if command == "icon" && fields["endpoint"] == nil { return false }
            if command == "watch" {
                guard let account = try AIConnection.read("github."+target) else { throw Failure(message:"設定 → AI → GitHub で接続してください") }
                fields["github"] = account.token
            }
            let reply = try await send("native",["action":"job","command":command,"values":fields],target:target)
            guard !locked, profile == target, !Task.isCancelled else { return false }
            if !reply.text("message").isEmpty && (command != "release" || reply.flag("changed")) { message = reply.text("message") }
            if reply.flag("changed") && !scheduled { refresh() }
            return true
        } catch {
            if !locked && target == profile { message = error.localizedDescription }
            return false
        }
    }
}

struct OnlineSettings:View {
    @ObservedObject var m:Mobile
    let github:Bool
    @State private var enabled = false
    @State private var token = ""
    @State private var account = ""
    @State private var response:Record = [:]
    @State private var note = ""
    @State private var busy = false
    @State private var remove = false

    private func run(_ command:String) {
        guard !busy, !m.locked else { return }
        busy = true
        let target = m.profile
        let key = "github."+target
        Task {
            defer { busy = false }
            do {
                if command == "remove" {
                    try AIConnection.remove(key)
                    account = ""; token = ""; response = [:]; note = "接続を削除しました"
                    return
                }
                var values = ["enabled":String(!enabled)]
                if github {
                    let saved = try AIConnection.read(key)
                    values["github"] = token.isEmpty ? saved?.token : token
                }
                let result = try await m.send("native",["action":"job","command":command,"values":values],target:target)
                guard !m.locked, m.profile == target else { return }
                if command == "release_auto" { enabled = result.flag("refresh"); m.refresh(); return }
                if github {
                    if !token.isEmpty {
                        try AIConnection(service:"GitHub",endpoint:"https://api.github.com",model:result.text("account"),token:token).save(key)
                    }
                    account = result.text("account")
                    token = ""
                }
                response = result
                note = result.text("message")
            } catch { note = error.localizedDescription }
        }
    }

    var body:some View {
        Form {
            if github {
                Section("GitHub") {
                    Text("通知を読み取れるアクセストークンを入力してください。認証情報は端末のキーチェーンに保存し、同期しません。")
                    if !account.isEmpty { LabeledContent("アカウント",value:account) }
                    SecureField("アクセストークン",text:$token).autocorrectionDisabled().textInputAutocapitalization(.never)
                    Button(token.isEmpty ? "今すぐ確認" : "確認して保存") { run("github") }.disabled(token.isEmpty && account.isEmpty)
                    if !account.isEmpty { Button("接続を削除",role:.destructive) { remove = true } }
                }
            } else {
                Section("更新の確認") {
                    Text("アプリの使用中に1日1回、公開版を確認します。インストールには再署名が必要です。")
                    Toggle("自動で確認",isOn:Binding(get:{enabled},set:{_ in run("release_auto")}))
                    Button("今すぐ確認") { run("release") }
                    if let url = URL(string:m.home.record("jobs").text("releases")) { Link("配布ページを開く",destination:url) }
                }
            }
            if busy { ProgressView() }
            if !note.isEmpty { Text(note) }
            ForEach(response.rows("rows"),id:\.selfID) { row in
                VStack(alignment:.leading) {
                    Text(row.text("repo")).font(.caption)
                    Text(row.text("name")).textSelection(.enabled)
                }
            }
        }.disabled(busy)
        .navigationTitle(github ? "GitHub" : "アップデート")
        .confirmationDialog("接続を削除しますか？",isPresented:$remove) { Button("削除",role:.destructive) { run("remove") } }
        .onAppear {
            enabled = m.home.record("jobs").flag("refresh")
            if github { do { account = try AIConnection.read("github."+m.profile)?.model ?? "" } catch { note = error.localizedDescription } }
        }
    }
}

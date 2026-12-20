import SwiftUI

struct CalDavSettings: View {
    @ObservedObject var m: Mobile
    @State private var catalog: Record = [:]
    @State private var name = ""
    @State private var endpoint = ""
    @State private var username = ""
    @State private var password = ""
    @State private var replacement = ""
    @State private var selected = ""
    @State private var removal = ""
    @State private var status = ""
    @State private var busy = false

    private func run(_ command:String, _ account:Record = [:], calendar:String = "", workspace:String = "") {
        guard !busy, !m.locked else { return }
        busy = true
        let profile = m.profile
        let id = account.text("id")
        let prefix = "caldav."+profile+"."
        Task {
            defer { busy = false }
            do {
                var values = ["id":id,"calendar":calendar,"workspace":workspace]
                var token = ""
                if command == "add" {
                    token = password
                    values = ["name":name,"endpoint":endpoint,"model":username,"token":token]
                } else if command == "refresh" || command == "sync" {
                    let saved = try AIConnection.read(prefix+id)
                    if selected == id && !replacement.isEmpty { token = replacement }
                    else if let saved, saved.endpoint == account.text("endpoint"), saved.model == account.text("model") { token = saved.token }
                    guard !token.isEmpty else { selected = id; throw Failure(message:"パスワードを再入力してください") }
                    values["endpoint"] = account.text("endpoint")
                    values["model"] = account.text("model")
                    values["token"] = token
                }
                let result = try await m.send("native",["action":"caldav","command":command,"values":values],target:profile)
                if command == "remove" { try AIConnection.remove(prefix+id) }
                guard m.profile == profile, !m.locked else { return }
                catalog = result
                status = result.text("message")
                if !token.isEmpty && command != "sync" {
                    let savedID = command == "add" ? result.text("added") : id
                    if let row = result.rows("accounts").first(where:{ $0.text("id") == savedID }) {
                        try AIConnection(service:"CalDAV",endpoint:row.text("endpoint"),model:row.text("model"),token:token).save(prefix+savedID)
                    }
                    if command == "add" { name = ""; username = ""; password = ""; endpoint = "" }
                    selected = ""
                    replacement = ""
                }
                if command == "sync" { m.refresh() }
            } catch { status = error.localizedDescription }
        }
    }

    @ViewBuilder private func section(_ account:Record) -> some View {
        let id = account.text("id")
        Section(account.text("name")) {
            Text(account.text("endpoint")).font(.caption)
            Text(account.text("model"))
            ForEach(account.rows("calendars"),id:\.selfID) { row in
                let label = row.text("name") + (row.flag("read") ? "（読み取り専用）" : "")
                Picker(label, selection:Binding(get:{row.text("workspace")},set:{
                    run("link",account,calendar:row.text("id"),workspace:$0)
                })) {
                    Text("同期しない").tag("")
                    ForEach(catalog.rows("workspaces"),id:\.selfID) { w in Text(w.text("name")).tag(w.text("id")) }
                }
            }
            if selected == id {
                SecureField("新しいパスワード",text:$replacement)
                Button("認証して保存") { run("refresh",account) }.disabled(replacement.isEmpty)
            } else {
                Button("今すぐ同期") { run("sync",account) }
                Button("カレンダーを再取得") { run("refresh",account) }
            }
            Button(selected == id ? "変更を取り消す" : "パスワードを変更") { replacement = ""; selected = selected == id ? "" : id }
            Button("連携を解除",role:.destructive) { removal = id }
        }
    }

    var body: some View {
        Form {
            Text("接続するワークスペースを選び、今すぐ同期を押すとタスクを双方向に反映します。読み取り専用のカレンダーからは受信だけ行います。")
            ForEach(catalog.rows("accounts"),id:\.selfID) { account in section(account) }
            Section("アカウントを追加") {
                TextField("表示名",text:$name)
                TextField("サーバーの HTTPS URL",text:$endpoint).keyboardType(.URL).onChange(of:endpoint) { _ in password = "" }
                TextField("ユーザー名",text:$username)
                SecureField("パスワード",text:$password)
                Button("接続して保存") { run("add") }.disabled(endpoint.isEmpty || username.isEmpty || password.isEmpty)
                Text("パスワードはこの端末のキーチェーンに保存します。").font(.caption)
            }.autocorrectionDisabled().textInputAutocapitalization(.never)
        }
        .disabled(busy)
        .safeAreaInset(edge:.bottom) {
            if busy { ProgressView() }
            else if !status.isEmpty { Text(status).padding().background(.regularMaterial) }
        }
        .navigationTitle("CalDAV")
        .confirmationDialog("連携を解除しますか？",isPresented:Binding(get:{!removal.isEmpty},set:{if !$0 {removal = ""}})) {
            Button("解除",role:.destructive) { run("remove",["id":removal]) }
        }
        .onAppear { run("list") }
    }
}

private extension Dictionary where Key == String, Value == Any {
    var selfID: String { text("id") }
}

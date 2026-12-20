import SwiftUI
import UniformTypeIdentifiers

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
    @State private var provider = "caldav"
    @State private var destination = ""
    @State private var picking = false
    private var login:Bool { ["fastmail","nextcloud","caldav"].contains(provider) }
    private var project:Bool { ["backlog","redmine"].contains(provider) }
    private var needsServer:Bool { ["nextcloud","caldav","slack"].contains(provider) || project }
    private var canConnect:Bool { !password.isEmpty && (!login || !username.isEmpty) && (!needsServer || !endpoint.isEmpty) }

    private func run(_ command:String, _ account:Record = [:], calendar:String = "", workspace:String = "",file:URL? = nil) {
        guard !busy, !m.locked else { return }
        busy = true
        let profile = m.profile
        let id = account.text("id")
        let prefix = "caldav."+profile+"."
        Task {
            let scoped = file?.startAccessingSecurityScopedResource() == true
            defer {
                if scoped { file?.stopAccessingSecurityScopedResource() }
                busy = false
            }
            do {
                var values = ["id":id,"calendar":calendar,"workspace":workspace]
                var token = ""
                if command == "add" {
                    token = password
                    values = ["name":name,"provider":provider,"endpoint":endpoint,"model":username,"token":token]
                } else if command == "import" {
                    values = ["provider":provider,"endpoint":endpoint,"workspace":destination]
                    if let file { values["path"] = file.path }
                    else {
                        values["provider"] = endpoint.isEmpty ? "slack_reminder" : "slack_list"
                        values["token"] = password
                    }
                } else if command == "refresh" || command == "sync" {
                    let saved = try AIConnection.read(prefix+id)
                    if selected == id && !replacement.isEmpty { token = replacement }
                    else if let saved, saved.endpoint == account.text("server"), saved.model == account.text("binding") { token = saved.token }
                    guard !token.isEmpty else { selected = id; throw Failure(message:"認証情報を再入力してください") }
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
                        try AIConnection(service:row.text("service"),endpoint:row.text("server"),model:row.text("binding"),token:token).save(prefix+savedID)
                    }
                    if command == "add" { name = ""; username = ""; password = ""; endpoint = "" }
                    selected = ""
                    replacement = ""
                }
                if command == "sync" || command == "import" { m.refresh() }
            } catch { status = error.localizedDescription }
        }
    }

    @ViewBuilder private func section(_ account:Record) -> some View {
        let id = account.text("id")
        Section(account.text("name")) {
            Text(account.text("service")+" · "+account.text("server")).font(.caption)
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
                SecureField("新しいパスワード・トークン",text:$replacement)
                Button("認証して保存") { run("refresh",account) }.disabled(replacement.isEmpty)
            } else {
                Button("今すぐ同期") { run("sync",account) }
                Button("一覧を再取得") { run("refresh",account) }
            }
            Button(selected == id ? "変更を取り消す" : "認証情報を変更") { replacement = ""; selected = selected == id ? "" : id }
            Button("連携を解除",role:.destructive) { removal = id }
        }
    }

    private var addAccount:some View {
        Section("アカウントを追加") {
            Picker("サービス",selection:$provider) {
                ForEach(catalog.rows("services"),id:\.selfID) { row in Text(row.text("name")).tag(row.selfID) }
            }.onChange(of:provider) { _ in endpoint = ""; username = ""; password = ""; status = "" }
            TextField("表示名",text:$name)
            if needsServer {
                TextField(provider == "slack" ? "リストの URL または ID" : "サーバーの HTTPS URL",text:$endpoint)
                    .keyboardType(.URL).onChange(of:endpoint) { _ in password = "" }
            }
            if login { TextField("ユーザー名",text:$username) }
            SecureField(login ? "パスワード" : (project ? "API キー" : "アクセストークン"),text:$password)
            Button("接続して保存") { run("add") }.disabled(!canConnect)
            Text("認証情報はこの端末のキーチェーンに保存します。同期すると、選んだワークスペースのタスクが接続先に送られます。").font(.caption)
        }.autocorrectionDisabled().textInputAutocapitalization(.never)
    }

    private var importSection:some View {
        Section("一度だけ取り込む") {
            Picker("取り込み先",selection:$destination) {
                Text("新しいワークスペース").tag("")
                ForEach(catalog.rows("workspaces"),id:\.selfID) { row in Text(row.text("name")).tag(row.selfID) }
            }
            if provider == "slack" {
                Button(endpoint.isEmpty ? "リマインダーを取り込む" : "リストを取り込む") { run("import") }
                    .disabled(password.isEmpty)
            } else {
                Text("ファイルの取り込みに認証情報は不要です。").font(.footnote)
                Button("ファイルを選んで取り込む") { picking = true }
            }
        }
    }

    var body: some View {
        Form {
            Text("接続するワークスペースを選び、今すぐ同期を押すとタスクを双方向に反映します。読み取り専用のカレンダーからは受信だけ行います。")
            ForEach(catalog.rows("accounts"),id:\.selfID) { account in section(account) }
            addAccount
            if !login { importSection }
        }
        .disabled(busy)
        .safeAreaInset(edge:.bottom) {
            if busy { ProgressView() }
            else if !status.isEmpty { Text(status).padding().background(.regularMaterial) }
        }
        .navigationTitle("連携")
        .fileImporter(isPresented:$picking,allowedContentTypes:[.data]) { result in
            do { run("import",file:try result.get()) }
            catch { status = error.localizedDescription }
        }
        .confirmationDialog("連携を解除しますか？",isPresented:Binding(get:{!removal.isEmpty},set:{if !$0 {removal = ""}})) {
            Button("解除",role:.destructive) { run("remove",["id":removal]) }
        }
        .onAppear { run("list") }
    }
}

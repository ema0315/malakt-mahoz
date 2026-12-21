import SwiftUI
import UserNotifications
import WebKit

struct SettingsScreen: View {
    @ObservedObject var m: Mobile
    let edit: EditForm
    @Binding var values: [String:String]
    let input: (Record) -> AnyView
    @State private var query = ""
    @State private var connection = AIConnection()
    @State private var original: AIConnection?
    @State private var storageWarning = ""
    @State private var remove = false
    @State private var discard = false
    @State private var note = ""
    @State private var confirmClear = false
    @State private var removalTarget: String?
    private var removals:[String] {
        values.filter { $0.key.hasPrefix("remove.saved-") }.values.sorted()
    }
    @State private var target: String?
    private var path:[String] { m.settingsPath }
    @State private var lockEnabled = false
    @State private var scheduled = false
    private let icons = ["paintpalette","gearshape","checkmark.square","folder","bubble.left.and.bubble.right","bell","person.2","arrow.triangle.2.circlepath","lock.shield","keyboard","puzzlepiece.extension"]
    private var pages: [Record] { edit.source.rows("pages") }
    private var groups: [Record] { pages.flatMap { $0.rows("sections") } }
    private var changed: Bool { values != edit.values || connection != (original ?? AIConnection()) }

    private func save(_ action:String? = nil, approvedRemoval:Bool = false) {
        if !approvedRemoval && !removals.isEmpty {
            removalTarget = action ?? ""
            return
        }
        do {
            if connection != (original ?? AIConnection()) {
                guard storageWarning.isEmpty else { throw Failure(message:storageWarning) }
                try connection.save(m.profile)
                original = connection
            }
            if (values["AiArrange"] == "true" || values["AiTrack"] == "true") && original == nil {
                throw Failure(message:"自動処理を使うには、AI → モデル で接続を登録してください。")
            }
            if values != edit.values { m.save(edit,values,then:action) }
            else if let action { m.goFromSettings(action) }
            else { m.form = nil }
        } catch { m.error = error.localizedDescription }
    }

    private func visit(_ action:String) {
        if changed { target = action } else { m.goFromSettings(action) }
    }

    private var navigation: some View {
        List {
            ForEach(pages.indices,id:\.self) { i in
                let category = pages[i]
                if query.isEmpty {
                    NavigationLink(value:category.text("id")) {
                        Label(category.text("name"),systemImage:icons[i])
                    }.accessibilityIdentifier("category-"+category.text("id"))
                } else {
                    let matching = category.rows("sections").filter { group in
                        (category.text("name")+" "+group.text("name")+" "+group.rows("rows").map{$0.text("name")}.joined(separator:" ")).localizedCaseInsensitiveContains(query)
                    }
                    if !matching.isEmpty {
                        Section(category.text("name")) {
                            ForEach(matching,id:\.selfID) { group in
                                NavigationLink(group.text("name"),value:"section."+group.text("id"))
                            }
                        }
                    }
                }
            }
            if query.isEmpty {
                Text("v"+(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")+"  ·  "+(m.profiles[m.profile] ?? "")).font(.footnote).foregroundStyle(.secondary)
            }
        }.navigationTitle("設定").navigationBarTitleDisplayMode(.inline)
        .searchable(text:$query,placement:.navigationBarDrawer(displayMode:.always),prompt:"設定を検索")
    }

    private func category(_ page:Record) -> some View {
        List {
            ForEach(page.rows("sections"),id:\.selfID) { section in
                NavigationLink(value:"section."+section.text("id")) {
                    VStack(alignment:.leading,spacing:5) {
                        Text(section.text("name"))
                        Text(section.rows("rows").map { $0.text("name") }.joined(separator:" · ")).lineLimit(2).font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
        }.navigationTitle(page.text("name")).navigationBarTitleDisplayMode(.inline)
    }

    private var model: some View {
        Section("モデル") {
            let services = edit.source.rows("services")
            if !storageWarning.isEmpty { Text(storageWarning).foregroundStyle(.orange) }
            Picker("サービス",selection:Binding(get:{ connection.service },set:{ next in
                if connection.service != next {
                    let url = services.first(where:{ $0.text("name") == next })?.text("url") ?? ""
                    switch next {
                    case "acp": connection = AIConnection(service:next,endpoint:"acp://local/",model:"default")
                    case "wss": connection = AIConnection(service:next,endpoint:"wss://",model:"default",cwd:"/")
                    default: connection = AIConnection(service:next,endpoint:url,model:next == "OpenAI" ? AIConnection().model : "")
                    }
                }
            })) {
                ForEach(services.indices,id:\.self) { i in
                    let name = services[i].text("name")
                    Text(name).tag(name)
                }
                Text("ACP・端末内").tag("acp")
                Text("ACP・WebSocket").tag("wss")
                Text("Chat Completions 互換").tag("custom")
            }
            if ["acp","wss"].contains(connection.service) {
                AgentConnection(m:m,connection:$connection)
            } else {
                serverFields
            }
            Text("接続情報はこの端末のキーチェーンに保存します。会話と自動処理で使用し、端末間同期や ZIP に含めません。").font(.caption).foregroundStyle(.secondary)
            if original != nil { Button("接続と API キーを削除",role:.destructive) { remove = true } }
        }
    }

    @ViewBuilder private var serverFields: some View {
        if connection.service == "custom" {
            TextField("サーバーの HTTPS URL",text:$connection.endpoint).keyboardType(.URL).autocorrectionDisabled().textInputAutocapitalization(.never)
                .onChange(of:connection.endpoint) { _ in connection.token = "" }
        } else { LabeledContent("サーバー",value:connection.endpoint).font(.footnote) }
        if connection.endpoint != planEndpoint {
            SecureField("API キー",text:$connection.token).textInputAutocapitalization(.never).autocorrectionDisabled()
        }
        TextField("モデル",text:$connection.model).autocorrectionDisabled().textInputAutocapitalization(.never)
    }

    @ViewBuilder private func action(_ row: Record) -> some View {
        let id = row.text("id")
        let name = row.text("name")
        switch id {
        case "AiBots":
            if let field = edit.source.rows("fields").first(where:{ $0.text("id") == "main" }) { input(field) }
            Button("bot を追加・編集・会話") { visit("bots") }
        case "AiRules": Button(name) { visit("AI ルール") }
        case "AiSchedules": Button(name) { visit("定時タスク") }
        case "AiRoutines": Button(name) { visit("bot ルーティン") }
        case "WorkspaceSettings": Button(name) { visit("ワークスペース") }
        case "People": Button(name) { visit("担当者") }
        case "NewWindow": Button(name) { visit("new") }
        case "Timer","Pomodoro": Button(name) { visit("タイマー") }
        case "Export","Import": Button(name) { visit("インポートとエクスポート") }
        case "Devices": Button(name) { visit("sync") }
        case "CalDav": NavigationLink(name) { CalDavSettings(m:m) }
        case "Calendar","Reminders":
            if name == "期限の通知を予約" {
                Button(scheduled ? "期限の通知を停止" : name) { Task { await scheduleAlerts() } }
            } else {
                NavigationLink(name) { CalendarSync(m:m,reminders:id == "Reminders") }
            }
        case "LockOn":
            Toggle("ロック",isOn:Binding(get:{lockEnabled},set:{ enabled in
                m.authenticate {
                    lockEnabled = enabled
                    m.prefs.set(enabled,forKey:"lock."+m.profile)
                    if enabled {BackgroundWork.cancel()}
                    _=BackgroundWork.schedule()
                    (m.window as? WorkScreen)?.resetTimer()
                }
            }))
        case "LockNow": Button(name) { visit("lock") }.disabled(!lockEnabled)
        case "Plugins","PluginFolders": NavigationLink(name) { PluginsScreen(m:m,folders:id=="PluginFolders") }
        case "Autostart": StartupSettings(m:m)
        case "AiChatGpt": NavigationLink(name) { PlanSettings(m:m) }
        case "AiAccount": NavigationLink(name) { OnlineSettings(m:m,github:true) }
        case "AutoUpdate": NavigationLink(name) { OnlineSettings(m:m,github:false) }
        case "McpHttp": NavigationLink(name) { HTTPSettings(m:m) }
        case "McpKeys","McpKeyless": NavigationLink(name) { AccessPanel(m:m,keyless:id=="McpKeyless") }
        case "Keys","PaneKeys": NavigationLink(name) { BindingSettings(m:m,panes:id=="PaneKeys").navigationTitle(name) }
        case "BrowserData": Button("ブラウザのデータを消去",role:.destructive) { confirmClear = true }
        case "AiService","AiCustom","AiServer","AiKey","AiModel","AiAgentShell": EmptyView()
        case "AiCatchRecent": Button(name) { visit("最近の外部通知") }
        case "AiCatchRules": Button(name) { visit("外部通知のルール") }
        case "Download0": FolderSetting(m:m)
        default: LabeledContent(name,value:"PC 版で利用").foregroundStyle(.secondary)
        }
    }

    private func scheduleAlerts() async {
        do {
            let center = UNUserNotificationCenter.current()
            if scheduled {
                let prefix = "alert."+m.profile+"."
                m.prefs.set(false,forKey:"alerts."+m.profile)
                let previous = await center.pendingNotificationRequests()
                center.removePendingNotificationRequests(withIdentifiers:previous.map(\.identifier).filter { $0.hasPrefix(prefix) })
                scheduled = false
                note = "通知を停止しました"
                return
            }
            guard try await center.requestAuthorization(options:[.alert,.sound]) else { throw Failure(message:"通知の許可が必要です") }
            guard values == edit.values else { throw Failure(message:"通知の変更を保存してから予約してください") }
            let profile = m.profile
            let count = try await m.rescheduleAlerts(profile)
            m.prefs.set(true,forKey:"alerts."+profile)
            scheduled = true
            note = "\(count) 件の期限通知を予約しました"
        } catch { m.error = error.localizedDescription }
    }

    @ViewBuilder private func section(_ group:Record) -> some View {
        let key = group.text("id")
        Form {
            Section {
                Text((m.profiles[m.profile] ?? "")+"  /  "+group.text("name")).font(.caption).foregroundStyle(.secondary)
                if key == "AiBehavior" { Text("自動処理を有効にすると、新しいタスクやコメント、メイン bot の指示と該当する AI ルールを設定した接続先へ送ります。").font(.footnote) }
                if key == "AiCatch" { Text("保存後に「最近の通知」で取得します。このアプリの通知を取得できます。他のアプリの通知は本文を貼り付けてください。パターンに合うものだけを保存します。AI に送る前に下書きを確認できます。").font(.footnote) }
                if key == "AiGithub" { Text("定期チェックはアプリの使用中と、バックグラウンドの自動処理が許可されたときに実行します。AI への指示を入力すると、新着の件名とリポジトリ名、指示と適用ルールを設定した AI に送ります。").font(.footnote) }
                if key == "AiBehavior" { Text("オート実行では、アプリの使用中やバックグラウンド処理の実行時に、予定時刻を過ぎたルーティンの指示を送信します。").font(.footnote) }
                if key == "NewWorkspace" { Text("アイコンの自動選択では、新しいワークスペースの名前を設定した AI に送ります。").font(.footnote) }
                if key == "Lock" { Text("ロックをオンにすると、起動時、プロファイル切り替え時、バックグラウンドに移ったときにロックします。端末の生体認証またはパスコードで解除できます。").font(.footnote) }
                if !note.isEmpty { Text(note) }
            }
            if key == "AiModel" { model }
            if key == "Layout" {
                Toggle("入力画面を下半分から開く",isOn:$m.lowerEditor)
                Text("この端末ですぐに反映します。上端を引き上げると全体を表示できます。").font(.caption)
            }
            if key == "Backdrop" { PhotoSetting(m:m) }
            Section {
                ForEach(group.rows("rows"),id:\.selfID) { row in
                    if row.text("input") == "action" { action(row) } else { input(row) }
                }
            }
        }.scrollDismissesKeyboard(.interactively).navigationTitle(group.text("name")).navigationBarTitleDisplayMode(.inline)
        #if NAVIGATION_TEST
        .onAppear { m.displayedSetting = key }
        #endif
    }

    var body: some View {
        NavigationStack(path:$m.settingsPath) {
            navigation.navigationDestination(for:String.self) { route in
                if let page = pages.first(where:{$0.text("id") == route}) { category(page) }
                else if let group = groups.first(where:{"section."+$0.text("id") == route}) { section(group) }
            }
        }
        .safeAreaInset(edge:.bottom) {
            HStack {
                Button(path.isEmpty ? "閉じる" : "戻る") {
                    if path.isEmpty { if changed { discard = true } else { m.form = nil } } else { m.settingsPath.removeLast() }
                }
                Spacer()
                if values != edit.values && connection == (original ?? AIConnection()) {
                    Button("後で続ける") { m.keepDraft(edit,values) }
                } else if changed { Text("未保存").font(.footnote).foregroundStyle(.secondary) }
                Button("保存") { save() }.buttonStyle(.borderedProminent)
            }.padding(.horizontal,20).padding(.vertical,10).background(.regularMaterial)
        }.disabled(m.busy)
        .interactiveDismissDisabled(m.busy || changed)
        .onAppear {
            scheduled = m.prefs.bool(forKey:"alerts."+m.profile)
            lockEnabled = m.prefs.bool(forKey:"lock."+m.profile)
            do {
                let saved = try AIConnection.read(m.profile)
                original = saved
                connection = saved ?? AIConnection()
                storageWarning = ""
            } catch { storageWarning = "キーチェーンを開けません。端末のロック解除と署名の設定を確認してください。会話画面の一時入力は利用できます。" }
        }
        .alert("保存したテーマを削除しますか？",isPresented:Binding(get:{removalTarget != nil},set:{if !$0 {removalTarget=nil}}),presenting:removalTarget) { destination in
            Button("削除して保存",role:.destructive) { save(destination.isEmpty ? nil : destination,approvedRemoval:true) }
            Button("キャンセル",role:.cancel) {}
        } message: { _ in
            Text(removals.joined(separator:"、")+" を削除します。現在の配色は引き続き使えます。")
        }
        .confirmationDialog("未保存の変更があります",isPresented:$discard) {
            Button("保存して閉じる") { save() }
            Button("破棄して閉じる",role:.destructive) { m.removeDraft(edit);m.form = nil }
        }
        .confirmationDialog("接続を削除しますか？",isPresented:$remove) {
            Button("この端末から削除",role:.destructive) {
                do {
                    try AIConnection.remove(m.profile)
                    original = nil
                    connection = AIConnection()
                    values["AiArrange"] = "false"
                    values["AiTrack"] = "false"
                } catch { m.error = error.localizedDescription }
            }
        }
        .confirmationDialog("ブラウザのデータを消去しますか？",isPresented:$confirmClear) {
            Button("消去する",role:.destructive) {
                let data = WKWebsiteDataStore.default()
                data.removeData(ofTypes:WKWebsiteDataStore.allWebsiteDataTypes(),modifiedSince:.distantPast) { note = "消去しました" }
            }
        }
        .confirmationDialog("変更を保存して移動しますか？",isPresented:Binding(get:{target != nil},set:{if !$0 { target = nil }})) {
            if let next = target {
                Button("保存して移動") { save(next) }
                Button("変更を破棄して移動",role:.destructive) { m.goFromSettings(next) }
            }
        }
    }
}

private struct AccessPanel: View {
    @ObservedObject var m:Mobile
    let keyless:Bool
    @State private var data = Record()
    @State private var name = ""
    @State private var readOnly = true
    @State private var loading = false
    @State private var confirmedID = ""
    @State private var confirmedCommand = ""

    private func perform(_ cmd:String,id:String = "") {
        guard !loading else {return}
        loading = true
        Task {
            defer { loading = false }
            do {
                data = try await m.send("native",["action":"access","command":cmd,"name":name,"read_only":readOnly,"id":id])
                name = ""
            } catch { m.error = error.localizedDescription }
        }
    }

    var body:some View {
        Form {
            if !data.text("secret").isEmpty {
                Section("この画面でのみ表示します") { Text(data.text("secret")).textSelection(.enabled) }
            }
            ForEach(data.rows(keyless ? "rules" : "keys"),id:\.selfID) { row in
                Section(row.text("name")) {
                    if !keyless { Text(row.text("masked")) }
                    Text(row.flag("read_only") ? "読み取り専用" : "読み書き")
                    if !keyless {
                        Button("再発行") {
                            confirmedID = row.text("id")
                            confirmedCommand = "rotate"
                        }
                    }
                    Button(keyless ? "ルールを削除" : "失効",role:.destructive) {
                        confirmedID = row.text("id")
                        confirmedCommand = keyless ? "remove_rule" : "revoke"
                    }
                }
            }
            if !keyless { TextField("名前",text:$name) }
            Toggle("読み取り専用",isOn:$readOnly)
            Button(keyless ? "ルールを追加":"発行") {
                if keyless { confirmedID = ""; confirmedCommand = "add_rule" }
                else { perform("issue") }
            }.disabled(!keyless && name.isEmpty)
        }.disabled(loading).onAppear { perform("list") }
        .confirmationDialog(confirmedCommand == "add_rule" ? "キーなしの接続を許可しますか？" : (keyless ? "ルールを削除しますか？" : "このキーが使えなくなります。続けますか？"),
            isPresented:Binding(get:{!confirmedCommand.isEmpty},set:{if !$0 {confirmedCommand = ""}})) {
            Button("実行",role:.destructive) { perform(confirmedCommand,id:confirmedID) }
        }
    }
}

@MainActor
extension Mobile {
    func rescheduleAlerts(_ target:String) async throws -> Int {
        let center = UNUserNotificationCenter.current()
        let scheduled = await center.pendingNotificationRequests()
        let prefix = "alert."+target+"."
        let previous = scheduled.map(\.identifier).filter { $0.hasPrefix(prefix) }
        let rows = try await send("native",["action":"alerts"],target:target).rows("alerts")
        var current = Set<String>()
        for row in rows {
            guard let seconds = Double(row.text("at")) else {continue}
            let date = Date(timeIntervalSince1970:seconds)
            guard date > Date() else {continue}
            let body = UNMutableNotificationContent()
            body.title = row.text("title")
            body.sound = .default
            let id = prefix+row.text("id")
            let trigger = UNCalendarNotificationTrigger(dateMatching:Calendar.current.dateComponents([.year,.month,.day,.hour,.minute],from:date),repeats:false)
            try await center.add(UNNotificationRequest(identifier:id,content:body,trigger:trigger))
            current.insert(id)
        }
        center.removePendingNotificationRequests(withIdentifiers:previous.filter { !current.contains($0) })
        return current.count
    }
}

private struct HTTPSettings: View {
    @ObservedObject var m: Mobile
    @State private var state: Record = [:]
    @State private var fixed = false
    @State private var port = ""
    @State private var busy = false
    @State private var note = ""

    private func run(_ command:String) {
        guard !busy, !m.locked else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                state = try await m.send("native",["action":"mcp","command":command,"port":UInt16(port) ?? 0,"fixed":fixed,"epoch":UInt64(state.text("epoch")) ?? 0])
                fixed = state.flag("fixed")
                port = state.text("port")
                note = ""
            } catch { note = error.localizedDescription }
        }
    }

    var body:some View {
        Form {
            Section("同じ端末の MCP クライアントから接続") {
                Text("アクセスキーを発行し、クライアントの Authorization に Bearer とキーをスペースで区切って指定します。キーなし接続も許可した場合は同じ端末の他のアプリも接続できます。")
                Text("画面ロック、プロファイル変更、バックグラウンドへの移動で停止します。")
            }
            if state.text("url").isEmpty {
                Toggle("ポートを固定",isOn:$fixed)
                TextField("優先ポート",text:$port).keyboardType(.numberPad)
                Button("起動") { run("start") }.disabled(UInt16(port) == nil || state.isEmpty)
            } else {
                Text(state.text("url")).textSelection(.enabled)
                Button("コピー") { UIPasteboard.general.string = state.text("url") }
                Button("クライアント設定をコピー") {
                    let server:Record = ["type":"http","url":state.text("url"),"headers":["Authorization":"Bearer <ACCESS_KEY>"]]
                    if let data = try? JSONSerialization.data(withJSONObject:["mcpServers":["malakt":server]],options:.prettyPrinted) {
                        UIPasteboard.general.string = String(decoding:data,as:UTF8.self)
                        note = "設定例をコピーしました。<ACCESS_KEY> を発行したキーで置き換えてください。"
                    }
                }
                Button("停止",role:.destructive) { run("stop") }
            }
            if !note.isEmpty { Text(note) }
        }.navigationTitle("HTTP 接続").disabled(busy)
        .onAppear { run("status") }
        .onReceive(NotificationCenter.default.publisher(for:UIApplication.didBecomeActiveNotification)) { _ in run("status") }
    }
}

private struct AgentConnection: View {
    @ObservedObject var m: Mobile
    @Binding var connection: AIConnection
    @State private var programs = false
    @State private var checking = false
    @State private var note = ""
    @State private var models: [String] = []
    private var local: Bool { connection.service == "acp" }

    private func check() {
        let target = m.profile
        let selected = connection
        checking = true
        note = ""
        Task {
            defer { checking = false }
            do {
                try selected.validate()
                let reply = try await m.send("native",["action":"acp","values":selected.values],target:target)
                guard !m.locked, m.profile == target, connection == selected else { return }
                models = reply.strings("models")
                let usage = reply.text("acpUsage")
                let efforts = reply.strings("efforts")
                note = reply.text("current").isEmpty ? "接続できました" : "接続できました　"+reply.text("current")
                if !efforts.isEmpty { note += "\n考える深さ　" + efforts.joined(separator:" / ") }
                if !usage.isEmpty { note += "\n"+usage }
            } catch {
                if connection == selected { note = error.localizedDescription }
            }
        }
    }

    var body: some View {
        Group {
            if local {
                let name = connection.endpoint.dropFirst("acp://local/".count).split(separator:"/").first
                LabeledContent("シェル",value:"WASI・"+(name.map { String($0) } ?? "未選択"))
                Button("選択・追加") { programs = true }
                    .sheet(isPresented:$programs) {
                        Programs(m:m,input:.constant(""),selectAgent:{ row in
                            connection = AIConnection(service:"acp",endpoint:"acp://local/"+row.selfID+"/"+row.text("hash"),model:"default")
                        })
                    }
                Text("ACP v1 に対応する WASI を端末内で実行します。PC・通信・API キーは不要です。").font(.footnote)
            } else {
                TextField("サーバーの WSS URL",text:Binding(get:{connection.endpoint},set:{connection.endpoint = $0; connection.token = ""}))
                    .keyboardType(.URL).autocorrectionDisabled().textInputAutocapitalization(.never)
                LabeledContent("シェル",value:"サーバーで管理")
                TextField("サーバーの作業フォルダ",text:Binding(get:{connection.cwd ?? "/"},set:{connection.cwd = $0}))
                    .autocorrectionDisabled().textInputAutocapitalization(.never)
                SecureField("Bearer トークン（任意）",text:$connection.token).textInputAutocapitalization(.never).autocorrectionDisabled()
                Text("WebSocket 対応の ACP サーバーに会話を送ります。サーバー側で行える操作を確認してください。").font(.footnote)
            }
            Button(checking ? "確認中…" : "接続を確認・モデルを取得") { check() }
                .disabled(checking || (local && connection.endpoint == "acp://local/"))
            if !note.isEmpty { Text(note).font(.footnote) }
            if !models.isEmpty {
                Picker("利用可能なモデル",selection:$connection.model) {
                    ForEach(Array(Set(models + ["default",connection.model])).sorted(),id:\.self) { id in Text(id).tag(id) }
                }
            } else {
                TextField("モデル",text:$connection.model).autocorrectionDisabled().textInputAutocapitalization(.never)
            }
            Text("default でエージェントの標準モデルを使います。端末のファイルやシェルの使用要求は拒否します。").font(.caption).foregroundStyle(.secondary)
        }
        .onChange(of:connection) { _ in
            note = ""
            if !models.contains(connection.model) && connection.model != "default" { models = [] }
        }
        .onChange(of:connection.endpoint) { _ in models = [] }
        .onChange(of:connection.token) { _ in models = [] }
        .onChange(of:connection.cwd) { _ in models = [] }
    }
}

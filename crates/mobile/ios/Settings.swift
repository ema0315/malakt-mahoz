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
    @State private var savedChoice = false
    @State private var choosingService = false
    @State private var loaded = false
    @State private var signed = false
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
    private var changed: Bool { values != edit.values || connection != initial }

    private func save(_ action:String? = nil, approvedRemoval:Bool = false) {
        if !approvedRemoval && !removals.isEmpty {
            removalTarget = action ?? ""
            return
        }
        do {
            if connection != initial {
                guard storageWarning.isEmpty else { throw Failure(message:storageWarning) }
                try connection.saveChoice(m.profile,options:services,original:original)
                original = connection
            }
            if (values["AiArrange"] == "true" || values["AiTrack"] == "true") && original == nil {
                throw Failure(message:"自動処理を使うには、AI で接続を登録してください。")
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
                    NavigationLink(value:category.rows("sections").count == 1 ? "section."+(category.rows("sections").first?.selfID ?? "") : category.selfID) {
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
            if page.selfID == "Ai" { model }
            ForEach(page.rows("sections").filter { $0.selfID != "AiModel" },id:\.selfID) { section in
                NavigationLink(value:"section."+section.text("id")) {
                    VStack(alignment:.leading,spacing:5) {
                        Text(section.text("name"))
                        let detail = section.rows("rows").map { $0.text("name") }.filter { $0 != section.text("name") }
                        if !detail.isEmpty {
                            Text(detail.joined(separator:" · ")).lineLimit(2).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }.navigationTitle(page.text("name")).navigationBarTitleDisplayMode(.inline)
        .scrollDismissesKeyboard(.interactively)
        #if NAVIGATION_TEST
        .onAppear { if page.selfID == "Ai" { m.displayedSetting = "AiModel" } }
        #endif
    }

    private var services:[Record] { edit.source.rows("services") }
    private var choice:Record { services.first(where: { $0.selfID == connection.selection(services) }) ?? [:] }
    private var initial:AIConnection {
        if let original { return original }
        guard let row = services.first(where:{$0.selfID=="openai"}) else { return AIConnection() }
        return AIConnection.make(row)
    }
    private var discardHint:String {
        "保存しなかった設定の変更は破棄されます。" + (signed ? "ChatGPT のサインイン状態は維持されます。" : "")
    }

    private func select(_ row:Record) {
        if connection.selection(services) == row.selfID { return }
        do {
            let config = try AIConnection.choice(row,options:services,original:original,profile:m.profile)
            connection = config
            savedChoice = try AIConnection.read("option."+row.selfID+"."+m.profile) != nil
        } catch { m.error = error.localizedDescription }
    }

    private var serviceMenu:some View {
        Button { choosingService = true } label: {
            HStack {
                Text("サービス").foregroundStyle(.primary)
                Spacer()
                Text(choice.text("name"))
                Image(systemName:"chevron.up.chevron.down").font(.caption)
            }
        }
        .sheet(isPresented:$choosingService) {
            ChoiceList(rows:services,selected:Binding(get:{choice.selfID},set:{ id in
                if let row = services.first(where:{$0.selfID == id}) { select(row) }
            }),services:true)
        }
        #if NAVIGATION_TEST
        .onChange(of:m.showChoices) { value in choosingService = value == "services" }
        #endif
    }

    @ViewBuilder private var model:some View {
        Section {
            serviceMenu
            if !storageWarning.isEmpty { Text(storageWarning).foregroundStyle(.orange) }
            switch choice.text("kind") {
            case "plan":
                PlanSettings(m:m,signed:$signed)
            case "agent","acp","wss":
                if choice.text("kind") == "agent" {
                    Picker("接続方法",selection:Binding(get:{connection.service=="wss"},set:{ next in
                        if let original, original.selection(services) == choice.selfID, (original.service=="wss")==next {
                            connection = original
                        } else { connection = AIConnection.make(choice,remote:next) }
                    })) {
                        Text("端末内").tag(false)
                        Text("WebSocket").tag(true)
                    }.pickerStyle(.segmented)
                    Text("このエージェントに対応する WASI ファイルか ACP サーバーを指定してください。").font(.footnote).foregroundStyle(.secondary)
                }
                AgentConnection(m:m,connection:$connection).id(choice.selfID)
            default:
                if ["custom","local"].contains(choice.text("kind")) {
                    if choice.text("kind") == "custom" {
                        TextField("サービス名",text:Binding(get:{connection.nickname ?? ""},set:{connection.nickname = $0}))
                    }
                    TextField("サーバーのベース URL（HTTPS）",text:Binding(get:{connection.endpoint},set:{
                        if connection.endpoint != $0 { connection.endpoint = $0;connection.token = "" }
                    })).keyboardType(.URL).autocorrectionDisabled().textInputAutocapitalization(.never)
                }
                SecureField("API キー",text:$connection.token).textInputAutocapitalization(.never).autocorrectionDisabled()
                if choice.selfID == "openai" {
                    Text("OpenAI の API キーで利用します。ChatGPT のプランとは別に利用料がかかります。").font(.footnote).foregroundStyle(.secondary)
                }
            }
        } header: { Text(choice.text("group")) }
        let fields = groups.first(where:{ $0.selfID == "AiModel" })?.rows("rows") ?? []
        Section {
            if !["agent","acp","wss"].contains(choice.text("kind")) {
                ProviderModels(m:m,connection:$connection,row:choice,signed:signed,automatic:!savedChoice && original?.selection(services) != choice.selfID).id(choice.selfID)
            }
            if choice.flag("effort"),let effort = fields.first(where:{ $0.selfID == "AiEffort" }) { input(effort) }
        }
        Section {
            DisclosureGroup("詳細設定") {
                if let field = fields.first(where:{$0.selfID == "AiCoordinator"}) {
                    OptionalModel(title:field.text("name"),rows:m.availableModels(connection),selected:Binding(get:{values["AiCoordinator"] ?? ""},set:{values["AiCoordinator"]=$0}))
                    Text("タスクの自動整理などで別のモデルを使う場合に指定します。空欄なら選択中のモデルを使います。").font(.footnote)
                }
                if connection.plan,let field = fields.first(where:{$0.selfID == "AiUsageShell"}) {
                    input(field)
                    Text("使用量を確認する端末内コマンドです。通常は空欄で使えます。").font(.footnote)
                }
                if savedChoice || original?.selection(services) == choice.selfID {
                    Button("このサービスの接続設定を削除",role:.destructive) { remove = true }
                }
            }
        } footer: {
            Text("保存した接続はサービスごとにキーチェーンで保護し、端末間同期や ZIP に含めません。")
        }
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
        case "Timer","Pomodoro": Button(name) { visit(id == "Pomodoro" ? "ポモドーロ" : "タイマー") }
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
        case "AiChatGpt": EmptyView()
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
            if key == "AiModel" { model }
            else {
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
                if values != edit.values && connection == initial {
                    Button("後で続ける") { m.keepDraft(edit,values) }
                } else if changed { Text("未保存").font(.footnote).foregroundStyle(.secondary) }
                Button("保存") { save() }.buttonStyle(.borderedProminent)
            }.padding(.horizontal,18).padding(.vertical,8).floatingGlass().padding(.horizontal,12).padding(.bottom,6)
        }.disabled(m.busy)
        .interactiveDismissDisabled(m.busy || changed)
        .onAppear {
            guard !loaded else { return }
            loaded = true
            scheduled = m.prefs.bool(forKey:"alerts."+m.profile)
            lockEnabled = m.prefs.bool(forKey:"lock."+m.profile)
            do {
                let saved = try AIConnection.read(m.profile)
                original = saved
                signed = try AIConnection.read("plan."+m.profile) != nil
                connection = saved ?? initial
                if let requested=edit.source["chooseService"] as? String,let row=services.first(where:{$0.selfID==requested}) { select(row) }
                else if signed, saved == nil, let row = services.first(where:{$0.selfID=="chatgpt"}) {
                    select(row)
                }
                storageWarning = ""
            } catch { storageWarning = "キーチェーンを開けません。端末のロック解除と署名の設定を確認してください。会話画面の一時入力は利用できます。" }
        }
        .alert("保存したテーマを削除しますか？",isPresented:Binding(get:{removalTarget != nil},set:{if !$0 {removalTarget=nil}}),presenting:removalTarget) { destination in
            Button("削除して保存",role:.destructive) { save(destination.isEmpty ? nil : destination,approvedRemoval:true) }
            Button("キャンセル",role:.cancel) {}
        } message: { _ in
            Text(removals.joined(separator:"、")+" を削除します。現在の配色は引き続き使えます。")
        }
        #if NAVIGATION_TEST
        .onChange(of:m.checkDiscard) { value in discard = value }
        #endif
        .alert("変更を保存しますか？",isPresented:$discard) {
            Button("保存して閉じる") { save() }
            Button("破棄して閉じる",role:.destructive) { m.removeDraft(edit);m.form = nil }
            Button("編集に戻る",role:.cancel) {}
        } message: { Text(discardHint) }
        .confirmationDialog("このサービスの接続設定を削除しますか？",isPresented:$remove,titleVisibility:.visible) {
            Button("この端末から削除",role:.destructive) {
                do {
                    try AIConnection.remove("option."+choice.selfID+"."+m.profile)
                    if original?.selection(services) == choice.selfID {
                        try AIConnection.remove(m.profile)
                        original = nil
                        values["AiArrange"] = "false"
                        values["AiTrack"] = "false"
                    }
                    savedChoice = false
                    connection = initial
                } catch { m.error = error.localizedDescription }
            }
        }
        .confirmationDialog("ブラウザのデータを消去しますか？",isPresented:$confirmClear) {
            Button("消去する",role:.destructive) {
                let data = WKWebsiteDataStore.default()
                data.removeData(ofTypes:WKWebsiteDataStore.allWebsiteDataTypes(),modifiedSince:.distantPast) { note = "消去しました" }
            }
        }
        .alert("変更を保存して移動しますか？",isPresented:Binding(get:{target != nil},set:{if !$0 { target = nil }}),presenting:target) { next in
            Button("保存して移動") { save(next) }
            Button("破棄して移動",role:.destructive) { m.removeDraft(edit);m.goFromSettings(next) }
            Button("編集に戻る",role:.cancel) {}
        } message: { _ in Text(discardHint) }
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
                NumberSetting(title:"優先ポート",text:$port,limits:1...65535)
                Button("起動") { run("start") }.disabled((UInt16(port) ?? 0) == 0 || state.isEmpty)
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
    @State private var chooseModel = false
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
                            connection = AIConnection(service:"acp",endpoint:"acp://local/"+row.selfID+"/"+row.text("hash"),model:"default",provider:connection.provider)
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
            Button { chooseModel = true } label: {
                LabeledContent("モデル",value:connection.model == "default" ? "エージェントの標準" : connection.model)
            }.sheet(isPresented:$chooseModel) {
                ChoiceList(rows:[["id":"default","name":"エージェントの標準","group":"おすすめ"]] +
                    models.filter{$0 != "default"}.map{["id":$0,"name":$0,"group":"利用可能なモデル"]},
                    selected:$connection.model)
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

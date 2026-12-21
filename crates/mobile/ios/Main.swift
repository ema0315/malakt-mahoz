import UIKit
import SwiftUI

typealias Record = [String: Any]

extension Dictionary where Key == String, Value == Any {
    func text(_ key: String) -> String {
        (self[key] as? String) ?? (self[key] as? NSNumber)?.stringValue ?? ""
    }

    func rows(_ key: String) -> [Record] { self[key] as? [Record] ?? [] }
    func strings(_ key: String) -> [String] { self[key] as? [String] ?? [] }
    func flag(_ key: String) -> Bool { self[key] as? Bool ?? false }
}

struct EditForm: Identifiable {
    let id = UUID()
    var source: Record
    var values: [String: String] { source["values"] as? [String: String] ?? [:] }
}

struct Transfer: Identifiable {
    let id = UUID()
    let file: URL
}

struct Failure: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

@MainActor
final class Mobile: ObservableObject {
    private let queue = DispatchQueue(label: "mobile.store")
    let prefs = UserDefaults.standard
    let shortcutSession = ShortcutSession()
    @Published var wallpaper:UIImage?
    @Published var shortcuts:[String:String] = UserDefaults.standard.dictionary(forKey:"shortcuts") as? [String:String] ?? [:] { didSet { prefs.set(shortcuts,forKey:"shortcuts") } }
    var terminals = [UUID:TerminalSession]()
    @Published var windows = [WorkWindow()]
    @Published var active = 0
    @Published var sidebar = false { didSet { updateBar() } }
    @Published var locked = false { didSet { updateBar();updateTitle() } }
    @Published var previewTarget: Location?
    @Published var progress: CGFloat = 0
    @Published var movingBack = true
    @Published var settling = false
    #if NAVIGATION_TEST
    var displayedSetting = ""
    @Published var showChoices = ""
    var fontListReady = ""
    @Published var checkDiscard = false
    #endif
    @Published var settingsPath: [String] = []
    var interrupted: ResumeDraft?
    var pendingValues: [String:String] = [:]
    var authenticating = false
    @Published var drafts: [ResumeDraft] = []
    var draftUnavailable = false
    @Published var message = ""
    @Published var profiles: [String: String]
    @Published var profile: String
    @Published var home = Record() { didSet { updateTitle() } }
    @Published var lowerEditor = UserDefaults.standard.bool(forKey:"lowerEditor") {
        didSet { prefs.set(lowerEditor,forKey:"lowerEditor") }
    }
    private func updateTitle() {
        let look = home.record("appearance")
        let name = look.text("app.name")
        let title = [look.text("app.icon"),look.text("app.name_hidden")=="1" ? "" : name.isEmpty ? "Malakt Mahoz" : name]
            .filter{!$0.isEmpty}.joined(separator:" ")
        window?.windowScene?.title = locked || title.isEmpty ? nil : title
    }
    @Published var tab = "tasks" { didSet { updateBar() } }
    @Published var page = ""
    @Published var form: EditForm? { didSet {
        if form?.id != oldValue?.id {
            pendingValues = [:]
            if form?.source.text("kind") == "settings" && interrupted?.edit.id != form?.id { settingsPath = [] }
        }
        updateBar()
    } }
    @Published var busy = false
    @Published private var runningBots:[UUID:String] = [:]
    @Published var choosingPane = false
    @Published var modelCache:[String:[Record]] = [:]
    func availableModels(_ saved:AIConnection? = nil) -> [Record] {
        let rows = home.rows("services")
        let active = saved ?? (try? AIConnection.read(profile))
        let id = active?.selection(rows) ?? "openai"
        let endpoint = active?.endpoint ?? ""
        if let cached = modelCache[profile+"."+id+"."+endpoint] { return cached }
        var result = rows.first(where:{$0.selfID == id})?.rows("models") ?? []
        if let key = active?.model, !key.isEmpty, !result.contains(where:{$0.selfID == key}) {
            result.append(["id":key,"name":key,"group":"選択中"])
        }
        return result
    }
    func isRunning(_ id:String) -> Bool { !locked && !id.isEmpty && runningBots.values.contains(profile+"."+id) }
    @Published var error = ""
    @Published var query = ""
    @Published var workspace = ""
    @Published var filter = ""
    @Published var order = ""
    @Published var scope = "tasks"
    @Published var endpoint = ""
    @Published var phase = ""
    @Published var addresses: [String] = []
    @Published var address = ""
    @Published var code = ""
    @Published var changes: [Record] = []
    @Published var choices: [Int: Bool] = [:]
    @Published var clock = Record()
    @Published var transfer: Transfer?
    private var previewDirectory:URL? {
        didSet { if let oldValue,oldValue != previewDirectory {try? FileManager.default.removeItem(at:oldValue)} }
    }
    @Published var preview: EditForm? {
        didSet {if preview == nil {previewDirectory = nil}}
    }
    var navigation: GlassNavigation?
    weak var window: UIWindow?
    private var refreshPending = false
    private var session = 0
    private var poller: Task<Void, Never>?

    init(worker:Bool = false) {
        var names = prefs.dictionary(forKey: "profiles") as? [String: String] ?? [:]
        names["data"] = "標準"
        profiles = names
        profile = prefs.string(forKey: "current") ?? "data"
        locked = prefs.bool(forKey:"lock."+profile)
        if worker { return }
        restoreWindows()
        wallpaper = UIImage(contentsOfFile:wallpaperURL.path)
        loadDrafts()
    }

    func updateBar() {
        navigation?.update(form == nil && !sidebar && !locked ? tab : "editing")
    }

    func send(_ op: String, _ fields: Record = [:], target: String? = nil) async throws -> Record {
        let active = target ?? profile
        var fields = fields
        let ticket = UUID()
        let actor = fields.text("action") == "ask" ? fields.record("original").text("bot") : (fields.text("action") == "arrange" ? home.text("mainBotId") : "")
        if !actor.isEmpty { runningBots[ticket] = active+"."+actor }
        defer { if !actor.isEmpty { runningBots[ticket] = nil } }
        if op == "native", ["ask","arrange","job","models"].contains(fields.text("action")),
           var values = fields["values"] as? [String:String], values["provider"] == "chatgpt", values["endpoint"] == planEndpoint, values["token"]?.isEmpty == true {
            guard !locked, active == profile, let saved = try AIConnection.read("plan."+active) else {
                throw Failure(message:"設定 → AI で ChatGPT を選び、サインインしてください")
            }
            let renewal = try await send("native",["action":"account","command":"token","secret":saved.token],target:active)
            try savePlan(renewal,profile:active)
            guard !locked, profile == active else { throw Failure(message:"プロファイルがロックされました") }
            values["token"] = renewal.text("token")
            fields["values"] = values
        }
        let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(active + ".sqlite3").path
        let data = try JSONSerialization.data(withJSONObject: fields.merging(["op": op]) { _, v in v })
        let input = String(decoding: data, as: UTF8.self)
        let output: Data = try await withCheckedThrowingContinuation { continuation in
            queue.async {
                guard let value = malakt_call(path, input) else {
                    continuation.resume(throwing: Failure(message: "データを開けません"))
                    return
                }
                defer { malakt_free(value) }
                continuation.resume(returning: Data(String(cString: value).utf8))
            }
        }
        guard let result = try JSONSerialization.jsonObject(with: output) as? Record else {
            throw Failure(message: "データを読み込めません")
        }
        if let message = result["error"] as? String { throw Failure(message: message) }
        return result
    }

    private func perform(_ block: @escaping @MainActor () async throws -> Void) {
        guard !busy, !locked else { return }
        busy = true
        error = ""
        Task {
            defer {
                busy = false
                if refreshPending {
                    refreshPending = false
                    if self.error.isEmpty { refresh() }
                }
            }
            do { try await block() }
            catch {
                if !phase.isEmpty { cancel() }
                self.error = error.localizedDescription
            }
        }
    }

    private func show(_ snapshot: Record) {
        let timeoutChanged = home.text("autoLock") != snapshot.text("autoLock")
        home = snapshot
        if prefs.bool(forKey:"alerts."+profile) {
            let target = profile
            Task {
                do { _ = try await rescheduleAlerts(target) }
                catch { if target == profile { message = "期限通知を更新できませんでした" } }
            }
        }
        if timeoutChanged { (window as? WorkScreen)?.resetTimer() }
        navigation?.applyTint(UIColor(hex: (snapshot["appearance"] as? Record)?.text("accent") ?? ""))
        switch home.text("theme") {
        case "dark": window?.overrideUserInterfaceStyle = .dark
        case "light": window?.overrideUserInterfaceStyle = .light
        default: window?.overrideUserInterfaceStyle = .unspecified
        }
    }

    private func load() async throws {
        let snapshot = try await send("native", ["action":"home", "query":query, "workspace":workspace, "filter":filter, "order":order])
        show(snapshot)
    }

    func refresh() {
        saveWindows()
        if busy { refreshPending = true }
        else { perform { try await self.load() } }
    }

    func navigate(_ next: String) {
        guard !busy, form == nil, !locked, previewTarget == nil else { return }
        if next == "add" {
            if tab == "tasks" || tab == "bots" { edit(tab == "tasks" ? "task" : "bot") }
        } else if next != tab {
            go(Location(tab:next))
        }
    }

    func edit(_ kind: String, _ id: String? = nil, draft: String? = nil, lockSettings:Bool = false, aiSettings:Bool = false, service:String = "") {
        perform { [self] in
            var fields: Record = ["action":"edit","kind":kind]
            fields["id"] = id
            if !workspace.isEmpty { fields["workspace"] = workspace == "unfiled" ? "" : workspace }
            var next = EditForm(source: try await send("native", fields))
            if !service.isEmpty { next.source["chooseService"] = service }
            if let draft { next.source["values"] = next.values.merging(["body":draft]) { _, v in v } }
            form = next
            if aiSettings && kind == "settings" { settingsPath = ["Ai"] }
            if lockSettings && kind == "settings" { settingsPath = ["Security","section.Lock"] }
        }
    }

    func deleteItem(_ edit:EditForm) {
        perform { [self] in
            let kind = edit.source.text("kind")
            _ = try await send("native",["action":"delete","kind":kind,"id":edit.source.selfID,"original":edit.values])
            if kind == "workspace" { workspace = ""; for i in windows.indices { windows[i].workspace = "" } }
            removeDraft(edit,afterSave:true)
            form = nil
            try await load()
        }
    }

    func notificationDraft(_ id:String) {
        perform { [self] in
            let result = try await send("native",["action":"incoming","command":"draft","values":["id":id]])
            var open = try await send("native",["action":"conversation","bot":result.text("bot")])
            var values = open.record("values")
            values["message"] = result.text("message")
            open["values"] = values
            form = EditForm(source:open)
        }
    }

    func reopenChatDraft(_ draft:ResumeDraft) {
        let target=profile
        let source=draft.edit.source
        perform { [self] in
            var edit=draft.edit
            edit.source=try await send("native",["action":"conversation","id":source.selfID,"bot":source.text("bot"),"workspace":source.text("workspace")],target:target)
            guard profile==target,!locked,form==nil else{return}
            var fields=edit.values
            fields["message"]=draft.values["message"]
            edit.source["values"]=fields
            form=edit
        }
    }

    func conversation(_ bot: String, id: String? = nil, routine: String? = nil) {
        perform { [self] in
            var fields: Record = ["action":"conversation","bot":bot,"workspace":workspace]
            fields["routine"] = routine
            fields["id"] = id
            let next = EditForm(source:try await send("native",fields))
            if windows[active].bot != nil && tab == "bots" {
                windows[active].bot = bot
                windows[active].chat = next.source.selfID
                saveWindows()
            }
            form = next
        }
    }

    func deleteChat(_ row:Record) {
        perform { [self] in
            guard let stamp=row["updated"] as? NSNumber else {throw Failure(message:"履歴を開き直してください")}
            _ = try await send("native",["action":"delete_chat","id":row.selfID,"bot":row.text("bot"),"updated":stamp])
            if form?.source.text("kind")=="chat" && form?.source.selfID == row.selfID { form=nil }
            try await load()
        }
    }

    func review(_ edit:EditForm, approve:Bool) {
        guard form?.id == edit.id,let request = edit.source["pending"] as? Record else { return }
        let target = profile
        perform { [self] in
            guard target == profile,!locked,form?.id == edit.id else {return}
            let reply = try await send("native",["action":"review_proposal","id":edit.source.text("id"),"bot":edit.source.text("bot"),"expected":request,"approve":approve],target:target)
            guard target == profile,!locked else { return }
            if form?.id == edit.id {
                var updated = edit
                updated.source.removeValue(forKey:"pending")
                updated.source["history"] = reply["history"]
                updated.source["result"] = reply.text("output")
                form = updated
            }
            try await load()
            let jobs=reply.rows("jobs")
            if !jobs.isEmpty {
                Task {
                    for job in jobs {
                        guard self.profile == target,!self.locked else {return}
                        let comment=job.flag("comment")
                        if self.home.flag(comment ? "track" : "arrange") {
                            await self.organize(job.text("id"),comment:comment,target:target)
                        }
                    }
                }
            }
        }
    }

    func save(_ edit: EditForm, _ values: [String: String], then action:String? = nil) {
        perform { [self] in
            let kind = edit.source.text("kind")
            if kind == "chat" {
                var values = values
                var config = try AIConnection.read(profile)
                if let id=values["provider"],let row=home.rows("services").first(where:{$0.selfID == id}),config?.selection(home.rows("services")) != id {
                    let alt=try AIConnection.read("option."+id+"."+profile)
                    config = alt?.selection(home.rows("services")) == row.selfID ? alt : nil
                }
                if let config, values["endpoint"] == config.endpoint {
                    values["provider"] = config.values["provider"]
                    if config.plan { values["token"] = "" }
                    else if values["token"]?.isEmpty == true { values["token"] = config.token }
                    if config.service == "wss" { values["cwd"] = config.cwd ?? "/" }
                    if config.service == "acp" { values["profileModel"] = config.model }
                }
                var updated = edit
                updated.source = try await send("native", ["action":"ask","original":edit.source,"values":values])
                removeDraft(edit,afterSave:true)
                if form?.id == edit.id { form = updated }
                try await load()
                return
            }
            var fields: Record = ["action":"save","kind":kind,"original":edit.values,"values":values]
            fields["id"] = edit.source["id"]
            let result = try await send("native", fields)
            if kind == "workspace" && tab == "tasks" { workspace = result.text("id") }
            if interrupted?.edit.id == edit.id { interrupted = nil }
            removeDraft(edit,afterSave:true)
            form = nil
            try await load()
            if let action {
                Task { @MainActor in self.goFromSettings(action) }
            }
            if kind == "workspace" && edit.source.text("id").isEmpty && home.record("jobs").flag("icon") {
                let target = profile
                Task { await self.backgroundJob("icon",target:target,id:result.text("id")) }
            }
            if kind == "task" {
                let comment = !edit.source.text("id").isEmpty
                if home.flag(comment ? "track" : "arrange") && (!comment || !(values["comment"] ?? "").trimmingCharacters(in:.whitespacesAndNewlines).isEmpty) {
                    let target = profile
                    let id = result.text("id")
                    Task { await self.organize(id,comment:comment,target:target) }
                }
            }
        }
    }

    func organize(_ id:String, comment:Bool, target:String) async {
        guard profile == target else { return }
        message = "保存済み · " + home.text("mainBot") + " が処理中"
        do {
            guard let config = try AIConnection.read(target) else { throw Failure(message:"設定 → AI で接続先を登録してください") }
            let reply = try await send("native",["action":"arrange","id":id,"comment":comment,"values":config.values],target:target)
            guard profile == target else { return }
            message = reply.text("bot") + (reply.flag("changed") ? " がタスクを更新しました" : " が確認しました。変更はありません")
            refresh()
        } catch {
            if profile == target { message = "タスクは保存済みです。"+error.localizedDescription }
        }
    }

    func toggle(_ row: Record) {
        perform { [self] in
            _ = try await send("native", ["action":"toggle","id":row.text("id"),"status":row.text("status")])
            try await load()
        }
    }

    func markRead() {
        perform { [self] in
            _ = try await send("native", ["action":"read_notices"])
            try await load()
        }
    }

    func tick(_ command: String? = nil, task: String? = nil, length: Int? = nil) {
        perform { [self] in
            var fields: Record = ["action":"clock"]
            fields["command"] = command
            fields["task"] = task
            fields["length"] = length
            clock = try await send("native", fields)
        }
    }

    private func select(_ key: String, _ name: String) async throws {
        if tab == "sync" { cancel() }
        let snapshot = try await send("native", ["action":"home"], target:key)
        saveWindows()
        BackgroundWork.cancel()
        profiles[key] = name
        malakt_stop_http()
        profile = key
        wallpaper = UIImage(contentsOfFile:wallpaperURL.path)
        prefs.set(profiles, forKey:"profiles")
        prefs.set(key, forKey:"current")
        interrupted = nil
        message = ""
        active = 0
        terminals.removeAll()
        windows = [WorkWindow()]
        checkLock()
        loadDrafts()
        query = ""
        workspace = ""
        filter = ""
        order = ""
        endpoint = ""
        clock = [:]
        page = ""
        tab = "tasks"
        restoreWindows()
        show(snapshot)
        if !locked { refresh() }
        (window as? WorkScreen)?.resetTimer()
    }

    func choose(_ key: String?, _ name: String) {
        perform { try await self.select(key ?? UUID().uuidString, name) }
    }

    func showPreview(_ edit: EditForm, _ values: [String:String]) {
        perform { [self] in
            var fields: Record = ["action":"preview","values":values]
            fields["id"] = edit.source["id"]
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("artifact-"+UUID().uuidString)
            let target = profile
            fields["cache"] = folder.path
            defer { if previewDirectory != folder {try? FileManager.default.removeItem(at:folder)} }
            var result = try await send("native",fields,target:target)
            guard !locked,profile==target,form?.id==edit.id else {return}
            result["cache"] = folder.path
            previewDirectory = folder
            preview = EditForm(source:result)
        }
    }

    private func document(_ action: String, _ edit: EditForm) -> Record {
        ["action":action,"id":edit.source.text("id"),"stamp":edit.values["stamp"] ?? ""]
    }

    private func reloadDocument(_ edit: EditForm) async throws {
        var next = edit
        next.source = try await send("native",["action":"edit","kind":"artifact","id":edit.source.text("id")])
        form = next
        try await load()
    }

    func restore(_ edit: EditForm, _ version: Int) {
        perform { [self] in
            var fields = document("restore",edit)
            fields["n"] = version
            _ = try await send("native",fields)
            try await reloadDocument(edit)
        }
    }

    func receive(_ result: Result<URL, Error>, task: String? = nil, artifact: EditForm? = nil, schedule:Bool = false) {
        perform { [self] in
            let url = try result.get()
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            if let artifact {
                var fields = document("add_asset",artifact)
                fields["path"] = url.path
                _ = try await send("native",fields)
                try await reloadDocument(artifact)
            } else if let task {
                let item = try await send("native", ["action":"attach","id":task,"path":url.path,"schedule":schedule])
                if var current = form, current.source.text("id") == task {
                    current.source["files"] = current.source.rows("files") + [item]
                    form = current
                }
            } else {
                let key = UUID().uuidString
                _ = try await send("native", ["action":"import","path":url.path], target:key)
                try await select(key,url.deletingPathExtension().lastPathComponent)
            }
        }
    }

    func detach(_ file:Record,from edit:EditForm) {
        let parent=edit.source.selfID
        perform { [self] in
            guard form?.id == edit.id else {return}
            _ = try await send("native",["action":"detach","id":file.selfID,"parent":parent,"schedule":edit.source.text("kind")=="schedule"])
            if var current=form,current.id==edit.id {
                current.source["files"]=current.source.rows("files").filter{$0.selfID != file.selfID}
                form=current
            }
        }
    }

    func export(_ attachment: Record? = nil, artifact: EditForm? = nil,schedule:Bool = false) {
        perform { [self] in
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
            let name = attachment?.text("name") ?? (artifact == nil ? "Malakt.zip" : "Artifact.zip")
            let safe = name.isEmpty || name == "." || name == ".." || name.contains("/") ? "file" : name
            let url = dir.appendingPathComponent(safe)
            var fields: Record = ["action":attachment == nil ? "export" : "copy_file", "path":url.path]
            fields["id"] = attachment?.text("id")
            if schedule {fields["schedule"] = true}
            if let artifact { fields.merge(document("bundle",artifact)) { _, v in v } }
            _ = try await send("native", fields)
            transfer = Transfer(file:url)
        }
    }

    func listen() {
        perform { [self] in
            let generation = session
            let found = try await send("addresses").strings("addresses")
            guard generation == session else { return }
            guard let first = found.first else { throw Failure(message:"Wi-Fi または有線 LAN に接続してください") }
            if found.count == 1 { try await connect(first + ":0", true) }
            else { addresses = found }
        }
    }

    func start(_ host: String, listen: Bool) {
        perform { try await self.connect(host,listen) }
    }

    private func connect(_ host: String, _ listen: Bool) async throws {
        session += 1
        let generation = session
        addresses = []
        phase = listen ? "接続を待っています" : "接続しています"
        let result = try await send("start", ["listen":listen, "address":host, "selection":scope])
        guard session == generation else { return }
        address = result.text("address")
        poller = Task {
            do {
                while generation == session {
                    try await Task.sleep(nanoseconds:300_000_000)
                    let event = try await send("poll")
                    guard generation == session else { return }
                    if let value = event["code"] as? String {
                        code = value
                        phase = "照合コードの確認"
                    }
                    if event["changes"] != nil {
                        changes = event.rows("changes")
                        phase = "受信内容の確認"
                        return
                    }
                }
            } catch {
                if generation == session {
                    cancel()
                    self.error = error.localizedDescription
                }
            }
        }
    }

    func approve() {
        perform { [self] in
            let generation = session
            _ = try await send("approve", ["code":code])
            if generation == session && phase == "照合コードの確認" { phase = "相手の承認・受信待ち" }
        }
    }

    var conflicts: [Int] { changes.indices.filter { changes[$0].flag("conflict") } }

    func apply() {
        perform { [self] in
            let generation = session
            let picks = conflicts.compactMap { choices[$0] }
            guard picks.count == conflicts.count else { return }
            _ = try await send("apply", ["choices":picks])
            if generation == session {
                cancel()
                tab = ["bots","bot_details"].contains(scope) ? "bots" : "tasks"
                try await load()
            }
        }
    }

    func cancel() {
        session += 1
        poller?.cancel()
        poller = nil
        addresses = []
        address = ""
        code = ""
        phase = ""
        changes = []
        choices = [:]
        if tab == "sync" {
            let key = profile
            Task { _ = try? await send("cancel",target:key) }
        }
    }
}

@main
final class App: UIResponder, UIApplicationDelegate {
    func application(_ application:UIApplication,didFinishLaunchingWithOptions launchOptions:[UIApplication.LaunchOptionsKey:Any]? = nil) -> Bool {
        BackgroundWork.register()
        return true
    }
}

@objc(MalaktSceneDelegate)
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    private let shield = UIView()

    func sceneWillResignActive(_ scene: UIScene) {
        pulse?.cancel()
        guard let window else {return}
        shield.backgroundColor = .systemBackground
        shield.frame = window.bounds
        shield.autoresizingMask = [.flexibleWidth,.flexibleHeight]
        window.addSubview(shield)
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        BackgroundWork.cancel()
        if !model.locked && model.form == nil && model.prefs.bool(forKey:"background."+model.profile) { model.refresh() }
        shield.removeFromSuperview()
        pulse?.cancel()
        pulse = Task {
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds:30_000_000_000)
                if !Task.isCancelled { await model.pulse() }
            }
        }
    }

    private var pulse:Task<Void,Never>?
    var window: UIWindow?
    private let model = Mobile()

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions) {
        guard let windowScene = scene as? UIWindowScene else { return }
        let root = UIHostingController(rootView: MobileRoot(m:model))
        let window = WorkScreen(windowScene:windowScene)
        window.model = model
        window.rootViewController = root
        self.window = window
        model.window = window
        let navigation = GlassNavigation(view: root.view) { [weak model] in model?.navigate($0) }
        model.navigation = navigation
        navigation.model = model
        navigation.update(model.tab)
        window.makeKeyAndVisible()
        model.checkLock()
        if !model.locked { model.refresh() }
        #if NAVIGATION_TEST
        Task { await NavigationTest.run(window: window, m: model) }
        #endif
    }

    func scene(_ scene:UIScene,openURLContexts contexts:Set<UIOpenURLContext>) {
        for context in contexts {
            model.shortcutSession.receive(context.url,profile:model.profile,locked:model.locked)
        }
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        model.checkpoint()
        model.saveWindows()
        BackgroundWork.schedule()
        malakt_stop_http()
        model.cancel()
        model.checkLock()
        if model.form?.source.text("kind") == "chat" { model.pendingValues["token"] = "" }
    }
}

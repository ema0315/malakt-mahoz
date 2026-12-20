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

private struct Failure: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

@MainActor
final class Mobile: ObservableObject {
    private let queue = DispatchQueue(label: "mobile.store")
    private let prefs = UserDefaults.standard
    @Published var profiles: [String: String]
    @Published var profile: String
    @Published var home = Record()
    @Published var tab = "tasks" { didSet { updateBar() } }
    @Published var page = ""
    @Published var form: EditForm? { didSet { updateBar() } }
    @Published var busy = false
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
    var navigation: GlassNavigation?
    weak var window: UIWindow?
    private var refreshPending = false
    @Published var terminal = false
    @Published var screen = Record()
    private var offset = 0
    private var session = 0
    private var poller: Task<Void, Never>?

    init() {
        var names = prefs.dictionary(forKey: "profiles") as? [String: String] ?? [:]
        names["data"] = "標準"
        profiles = names
        profile = prefs.string(forKey: "current") ?? "data"
    }

    private func updateBar() {
        navigation?.update(form == nil ? tab : "editing")
    }

    private func send(_ op: String, _ fields: Record = [:], target: String? = nil) async throws -> Record {
        let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent((target ?? profile) + ".sqlite3").path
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
        guard !busy else { return }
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
                if !phase.isEmpty || terminal { cancel() }
                self.error = error.localizedDescription
            }
        }
    }

    private func show(_ snapshot: Record) {
        home = snapshot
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
        if busy { refreshPending = true }
        else { perform { try await self.load() } }
    }

    func navigate(_ next: String) {
        guard !busy, form == nil else { return }
        if next == "add" {
            if tab == "tasks" || tab == "bots" { edit(tab == "tasks" ? "task" : "bot") }
        } else if next != tab {
            if tab == "sync" || terminal { cancel() }
            tab = next
            page = ""
            refresh()
        }
    }

    func edit(_ kind: String, _ id: String? = nil) {
        perform { [self] in
            var fields: Record = ["action":"edit","kind":kind]
            fields["id"] = id
            if !workspace.isEmpty { fields["workspace"] = workspace == "unfiled" ? "" : workspace }
            form = EditForm(source: try await send("native", fields))
        }
    }

    func conversation(_ bot: String, id: String? = nil) {
        perform { [self] in
            var fields: Record = ["action":"conversation","bot":bot]
            fields["id"] = id
            form = EditForm(source:try await send("native",fields))
        }
    }

    func save(_ edit: EditForm, _ values: [String: String]) {
        perform { [self] in
            let kind = edit.source.text("kind")
            if kind == "chat" {
                var updated = edit
                updated.source = try await send("native", ["action":"ask","original":edit.source,"values":values])
                if form?.id == edit.id { form = updated }
                try await load()
                return
            }
            var fields: Record = ["action":"save","kind":kind,"original":edit.values,"values":values]
            fields["id"] = edit.source["id"]
            let result = try await send("native", fields)
            if kind == "workspace" && tab == "tasks" { workspace = result.text("id") }
            form = nil
            try await load()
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
        let snapshot = try await send("native", ["action":"home"], target:key)
        profiles[key] = name
        profile = key
        prefs.set(profiles, forKey:"profiles")
        prefs.set(key, forKey:"current")
        query = ""
        workspace = ""
        filter = ""
        order = ""
        endpoint = ""
        clock = [:]
        page = ""
        tab = "tasks"
        show(snapshot)
    }

    func choose(_ key: String?, _ name: String) {
        perform { try await self.select(key ?? UUID().uuidString, name) }
    }

    func receive(_ result: Result<URL, Error>, task: String? = nil) {
        perform { [self] in
            let url = try result.get()
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            if let task {
                let item = try await send("native", ["action":"attach","id":task,"path":url.path])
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

    func export(_ attachment: Record? = nil) {
        perform { [self] in
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
            let name = attachment?.text("name") ?? "Malakt.zip"
            let safe = name.isEmpty || name == "." || name == ".." || name.contains("/") ? "file" : name
            let url = dir.appendingPathComponent(safe)
            var fields: Record = ["action":attachment == nil ? "export" : "copy_file", "path":url.path]
            fields["id"] = attachment?.text("id")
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
                tab = scope == "bots" ? "bots" : "tasks"
                try await load()
            }
        }
    }

    func back() {
        if terminal { cancel() }
        page = ""
    }

    func ssh(_ address: String, _ user: String, _ password: String, _ fingerprint: String) {
        perform { [self] in
            session += 1
            let generation = session
            terminal = true
            _ = try await send("terminal",["address":address.trimmingCharacters(in:.whitespacesAndNewlines),
                "user":user,"password":password,"fingerprint":fingerprint.trimmingCharacters(in:.whitespacesAndNewlines)])
            guard generation == session else { return }
            poller = Task {
                while generation == session && !Task.isCancelled {
                    await readScreen(generation,nil)
                    try? await Task.sleep(nanoseconds:150_000_000)
                }
            }
        }
    }

    func type(_ input: String) {
        guard terminal, screen.flag("ready") else { return }
        offset = 0
        let generation = session
        Task { await readScreen(generation,input) }
    }

    func scroll(_ rows: Int) {
        offset = max(0,min(offset + rows,screen["history"] as? Int ?? 0))
    }

    private func readScreen(_ generation: Int, _ input: String?) async {
        guard generation == session else { return }
        do {
            var fields: Record = ["offset":offset]
            fields["input"] = input
            let result = try await send("screen",fields)
            if generation == session { screen = result }
        } catch {
            if generation == session {
                cancel()
                self.error = error.localizedDescription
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
        if tab == "sync" || terminal {
            let key = profile
            Task { _ = try? await send("cancel",target:key) }
        }
        terminal = false
        screen = [:]
        offset = 0
    }
}

@main
final class App: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    let model = Mobile()

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let root = UIHostingController(rootView: MobileRoot(m:model))
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = root
        self.window = window
        model.window = window
        let navigation = GlassNavigation(view: root.view) { [weak model] in model?.navigate($0) }
        model.navigation = navigation
        navigation.update(model.tab)
        window.makeKeyAndVisible()
        model.refresh()
        #if NAVIGATION_TEST
        Task { await NavigationTest.run(window: window, m: model) }
        #endif
        return true
    }

    func applicationDidEnterBackground(_ application: UIApplication) {
        model.cancel()
        if model.form?.source.text("kind") == "chat" { model.form = nil }
        if model.page == "ターミナル" { model.back() }
    }
}

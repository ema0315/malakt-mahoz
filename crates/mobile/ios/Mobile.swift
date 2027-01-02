import SwiftUI
import UIKit

let defaultKeys: [(String, String)] = [
    ("新しいタブ", "n"), ("前のタブ", "u"), ("次のタブ", "i"), ("タブを複製", "y"), ("タブを閉じる", "k"),
    ("設定", ","), ("戻る", "["), ("進む", "]"), ("ホーム", "0"), ("すべてのタスク", "1"), ("bot", "2"), ("通知", "3"), ("ターミナル", "t"), ("元に戻す", "z"),
    ("前のターミナル", "h"), ("ターミナルを分割", "g"), ("ターミナルを追加", "d"), ("次のターミナル", "j"), ("ターミナルを閉じる", "w"),
]

private let earlierKeys: [String: String] = [
    "新しいウィンドウ": "新しいタブ", "前のウィンドウ": "前のタブ", "次のウィンドウ": "次のタブ", "ウィンドウを複製": "タブを複製", "ウィンドウを閉じる": "タブを閉じる",
    "タスク": "すべてのタスク", "前のペイン": "前のターミナル", "次のペイン": "次のターミナル", "分割を切り替え": "ターミナルを分割",
    "ペインを追加": "ターミナルを追加", "ペインを閉じる": "ターミナルを閉じる",
]

@MainActor final class Gate {
    private var held = false
    private var waiting: [CheckedContinuation<Void, Never>] = []

    func pass<T>(_ work: () async throws -> T) async rethrows -> T {
        if held { await withCheckedContinuation { waiting.append($0) } } else { held = true }
        defer { if waiting.isEmpty { held = false } else { waiting.removeFirst().resume() } }
        return try await work()
    }
}

@MainActor final class Mobile: ObservableObject {
    private static let renewal = Gate()

    let prefs = UserDefaults.standard
    let connections = Connections()
    let layers = Layers()
    let drafts = Drafts()
    let lift = Lift()
    private(set) lazy var sync = Sync(self)
    private(set) lazy var agenda = Agenda(self)
    private(set) lazy var plan = Plan(self)
    private(set) lazy var github = Github(self)
    private(set) lazy var remote = Remote(self)
    weak var stage: UIWindow? { didSet { dress() } }

    @Published private(set) var profiles: [String: String]
    @Published private(set) var profile: String { didSet { places = [:] } }
    @Published private(set) var hasAlerts: Bool
    @Published private(set) var lockEnabled: Bool
    @Published private(set) var locked: Bool { didSet { Rust.holdHttp(locked) } }
    @Published private(set) var awake: Bool
    private var verifying = false
    private(set) var greeting = Int.random(in: 0..<10_000)
    private var asks = false
    private var wearing = false
    private var adding = false
    private var wantedIcon = ""
    private(set) var opened = false
    var clock: () -> Double = { Double(clock_gettime_nsec_np(CLOCK_MONOTONIC)) / 1e9 }
    private var used = 0.0
    private var shown = false
    var owner: @MainActor (_ fail: (String) -> Void) async -> Bool = { await Owner.confirm(tr("プロファイルのロック"), $0) }
    private var timer: Task<Void, Never>?
    private var clocks: Task<Void, Never>?
    private var rang = 0.0
    private var pressed: (profile: String, id: String)?
    private var wishes: [(to: Record, window: Window)] = []

    @Published private(set) var stamp = 0
    @Published private(set) var shell = Record()
    @Published private(set) var base = Record() { didSet { places = [:] } }
    private var spaces: Set<String> = []
    @Published private(set) var far = Record()
    @Published private(set) var nudges = 0
    private var sending: [String: Traffic] = [:]
    func traffic(_ artifact: String) -> Traffic {
        let key = "\(profile).\(artifact)"
        if let held = sending[key] { return held }
        let made = Traffic(self, artifact)
        sending[key] = made
        return made
    }
    private(set) lazy var accounts = Accounts(self)
    private var following: Task<Void, Never>?
    private var fed = ""
    private var took: [String: Int] = [:]
    var finishing = ""
    private(set) lazy var taker = Taker(self)
    var offered = 0
    var triedTaking = 0
    var talks: [String: Talk] = [:]
    var shownMoves: [String: Int] = [:]
    private var away: [String: [String: Talk]] = [:]
    @Published var arranging: [String: Record] = [:]
    @Published private(set) var autos: [String: Record] = [:]
    @Published var answers: [Answer] = []
    @Published var lists: [String: Listed] = [:] { didSet { places = [:] } }
    @Published var unsaved: [String: Connection] = [:] { didSet { places = [:] } }
    @Published var minds: [String: Mindset] = [:]
    var places: [String: Served] = [:]
    var verdicts: [String: Record] = [:]
    @Published var agentsHere: [String: [String]] = [:]
    var shelf: (ask: String, groups: [Record]) = ("", [])
    @Published var dock = Mobile.usual([]) { didSet { prefs.set(dock.map(\.tag), forKey: "dock.\(profile)") } }
    @Published var sorting = false
    var picking: Task<Void, Never>?
    var picks = 0
    @Published var fitting = ""
    var unchosen: (id: String, seat: Seat)?
    @Published var wanted: String {
        didSet {
            places = [:]
            prefs.set(wanted, forKey: "service.\(profile)")
        }
    }

    let strip = Strip()
    let fetched = Fetched()
    @Published private(set) var windows = [Window()]
    @Published private(set) var active = 0
    var window: Window { windows[min(max(active, 0), windows.count - 1)] }
    @Published var naming = ""
    var promoting = false
    var dressing = false
    private(set) var untouched = false
    @Published var tutorialOffered = false
    @Published var tutorialAim = false
    @Published private(set) var checking = false
    private(set) var why = ""
    @Published private(set) var shortcuts: [String: String]

    var path: String { path(profile) }
    private func path(_ profile: String) -> String { Folder.documents.appendingPathComponent("\(profile).sqlite3").path }

    init() {
        Words.load()
        awake = true
        untouched = Mobile.neverUsed()
        let prefs = UserDefaults.standard
        for key in prefs.dictionaryRepresentation().keys where key.hasPrefix("held.") { prefs.removeObject(forKey: key) }
        var names = prefs.dictionary(forKey: "profiles") as? [String: String] ?? [:]
        if names["data"] == nil && !prefs.bool(forKey: "passed.data") || names["data"] == "標準" { names["data"] = tr("デフォルト") }
        profiles = names
        let current = prefs.string(forKey: "current") ?? "data"
        profile = current
        hasAlerts = prefs.bool(forKey: "alerts.\(current)")
        lockEnabled = prefs.bool(forKey: "lock.\(current)")
        let used = Mobile.stillOpen(current)
        opened = used != nil
        locked = prefs.bool(forKey: "lock.\(current)") ? used == nil : Mobile.mirrors(current)
        wanted = prefs.string(forKey: "service.\(current)") ?? ""
        shortcuts = Mobile.keysKept(prefs.dictionary(forKey: "shortcuts") as? [String: String] ?? [:])
        dock = dockKept()
        connections.changed = { [weak self] in
            self?.places = [:]
            self?.objectWillChange.send()
        }
        strip.order = { [unowned self] in self.windows.map(\.key) }
        strip.active = { [unowned self] in self.window.key }
        strip.settle = { [unowned self] in self.settle($0, $1, $2) }
        restoreWindows()
        Look.path = path
        Art.changed = { [weak self] in self?.objectWillChange.send() }
        if let used { self.used = clock() - max(0, Date().timeIntervalSince1970 - used) }
        Task { await Art.warm() }
        asks = locked
        if locked { peek() } else { open() }
    }

    static func stillOpen(_ profile: String) -> Double? {
        let used = UserDefaults.standard.double(forKey: "session.used")
        guard used > 0 else { return nil }
        let path = Folder.documents.appendingPathComponent("\(profile).sqlite3").path
        let said = try? Rust.call(path, ["reopen": path, "used": Int(used)])
        return said?.flag("open") == true ? used : nil
    }

    func remember() {
        if opened { prefs.set((Date().timeIntervalSince1970 - (clock() - used)).rounded(.down), forKey: "session.used") }
    }

    private static func neverUsed() -> Bool {
        let kept = (try? FileManager.default.contentsOfDirectory(atPath: Folder.documents.path)) ?? []
        return !kept.contains { $0.hasSuffix(".sqlite3") }
    }

    private static func keysKept(_ saved: [String: String]) -> [String: String] {
        var made: [String: String] = [:]
        for (name, key) in saved {
            let now = earlierKeys[name] ?? name
            if defaultKeys.contains(where: { $0.0 == now }) && (made[now] == nil || now == name) { made[now] = key }
        }
        return made
    }

    private func peek() {
        Task {
            if let look = try? await call(screen("look"), profile) {
                await Art.warm()
                Look.read(look)
                dress()
                objectWillChange.send()
            }
        }
    }

    private func open() {
        do { try drafts.load(profile) } catch { fail(tr("書きかけの文を開けませんでした")) }
        guard !mirrored else { return follow() }
        refresh()
        movePhoto()
    }

    private func follow(fresh: Bool = true) {
        following?.cancel()
        if fresh {
            far = [:]
            offered = 0
            triedTaking = 0
        }
        guard mirrored, !locked else { return }
        let target = profile
        following = Task { [weak self] in
            var seen = 0
            var shown = ""
            var linked = ""
            while !Task.isCancelled {
                guard let self, target == self.profile, !self.locked else { return }
                do {
                    var news = try await self.hear(distant("wait", ["after": seen]))
                    if news.text("state") == "closed" {
                        news = try await self.send(distant("open", ["secret": self.pcSecret(), "lock": true]), target)
                        Art.expire()
                    }
                    guard !Task.isCancelled, target == self.profile, !self.locked else { return }
                    seen = news.int("revision")
                    if news.flag("bare"), !self.pcUnguarded { self.layers.clear() }
                    if line(news) != line(self.far) {
                        self.accounts.hears(self.far.obj("ties"), news.obj("ties"))
                        self.far = news
                        self.heardOffer()
                    }
                    if !news.text("name").isEmpty, news.text("name") != self.profiles[target] { self.nameProfile(target, news.text("name")) }
                    let link = "\(news.int("opened")).\(news.flag("open"))"
                    if link != linked {
                        linked = link
                        if news.flag("open") { self.askMinds() }
                    }
                    let next = "\(news.int("changes")).\(news.flag("open"))"
                    if next != shown, !self.pcUnguarded, news.flag("open") || news.int("at") > 0 {
                        try await self.load()
                        shown = next
                    }
                } catch { try? await Task.sleep(nanoseconds: 2_000_000_000) }
            }
        }
    }

    func nudge() { nudges += 1 }

    func why(_ error: Error) -> String {
        guard error is Away else { return error.localizedDescription }
        nudge()
        return ""
    }

    func fail(_ error: Error) { if error is Away { nudge() } else { fail(error.localizedDescription) } }

    private var unsaid: [String: [String]] = [:]

    func fail(_ text: String, aloud: Bool = false) {
        guard !text.isEmpty else { return }
        if aloud || !locked { layers.say(text) }
        unsaid[profile, default: []].append(text)
        record()
    }

    func record() {
        let target = profile
        guard !locked, let texts = unsaid.removeValue(forKey: target) else { return }
        Task {
            do {
                var made = false
                for text in texts { made = try await call(native("fault", ["text": text]), target).flag("made") || made }
                if made { try await load() }
            } catch { unsaid[target, default: []] += texts }
        }
    }

    private func call(_ request: Record, _ target: String) async throws -> Record {
        #if NAVIGATION_TEST
        Drawn.calls += 1
        defer { Drawn.calls -= 1 }
        #endif
        return try await Rust.later(path(target), request)
    }

    private func unpaid(_ values: Record) -> Bool {
        values.text("provider") == "chatgpt" && values.text("endpoint") == planEndpoint && values.text("token").isEmpty
    }

    private func plans(_ request: Record) -> Bool {
        ["answer", "ask", "arrange", "job", "models", "usage"].contains(request.text("action")) && unpaid(request.obj("values"))
    }

    private func bots(_ request: Record) -> Record {
        request.text("action") == "job" ? ((try? parsed(request.obj("values").text("bots"))) ?? [:]) : [:]
    }

    private func planning(_ request: Record) -> [String] {
        let bots = self.bots(request)
        return bots.keys.filter { unpaid(bots.obj($0)) }
    }

    func signed(_ request: Record, _ token: String) -> Record {
        var filled = request.obj("values")
        if plans(request) { filled["token"] = token }
        let (bots, planning) = (self.bots(request), self.planning(request))
        if !planning.isEmpty {
            filled["bots"] = line(planning.reduce(into: bots) { $0[$1] = bots.obj($1).with(["token": token]) })
        }
        return request.with(["values": filled])
    }

    private func renewed(_ target: String) async throws -> String {
        try await Mobile.renewal.pass {
            guard !locked, profile == target, let saved = try connections.plan(target) else { throw Failure(tr("ChatGPT にサインインしていません")) }
            let next = try await call(native("account", ["command": "token", "secret": saved.token]), target)
            try connections.savePlan(target, next)
            guard next.text("signedOut").isEmpty else { throw Failure(next.text("signedOut")) }
            return next.text("token")
        }
    }

    func send(_ request: Record, _ target: String? = nil) async throws -> Record {
        let target = target ?? profile
        let planned = plans(request)
        guard planned || !planning(request).isEmpty else {
            let had = try github.values(target)["github"]
            let reply = try await call(request, target)
            if let account = reply["github"] as? Record, try github.values(target)["github"] == had { try github.keep(account, target) }
            return reply
        }
        let token: String
        do { token = try await renewed(target) } catch {
            if planned || error is CancellationError { throw error }
            guard !locked, profile == target else { throw CancellationError() }
            return try await call(request, target)
        }
        guard !locked, profile == target else { throw CancellationError() }
        return try await call(signed(request, token), target)
    }

    func read(_ ask: Record) async throws -> Record { try await call(ask, profile) }

    func hear(_ ask: Record) async throws -> Record { try await Rust.hear(path, ask) }

    @discardableResult
    func run(_ block: @escaping @MainActor () async throws -> Void) -> Task<Void, Never> {
        Task {
            do { try await block() } catch { if !(error is CancellationError) { fail(error) } }
        }
    }

    func attempt(_ block: () throws -> Void) {
        do { try block() } catch { fail(error) }
    }

    func load(afterPicks: Bool = true) async throws {
        if afterPicks { await picking?.value }
        let target = profile
        let picked = picks
        let look = try await call(screen("look"), target)
        let nextShell = try await call(screen("shell"), target)
        let nextBase = try await call(screen("base"), target)
        await Art.warm()
        guard target == profile, !locked else { return }
        Look.read(look)
        let nextSpaces = Set(nextShell.rows("workspaces").map(\.selfID))
        let gone = spaces.subtracting(nextSpaces)
        spaces = nextSpaces
        shell = nextShell
        if !gone.isEmpty { for window in windows { window.leave(gone) } }
        let changed = base.text("autoLock") != nextBase.text("autoLock")
        base = picked == picks ? nextBase : nextBase.with(["seats": base.obj("seats")])
        if changed { arm() }
        awaitClock()
        stamp += 1
        dress()
        if let moved = await seatsMoved(target), target == profile, !locked, picked == picks {
            keepSeats(moved)
            for talk in talks.values where !talk.running { talk.repick() }
        }
        promoteAi()
        showLook()
        agenda.soon()
        if hasAlerts { try await tellNews() }
        feed()
        if nextBase.flag("away"), finishing != target {
            finishing = target
            finishHand()
        }
    }

    func feed() {
        guard base.flag("feeds"), !mirrored, !locked else { return }
        let target = profile
        Task { _ = try? await send(json(["feed": "open", "secret": pcSecret(), "lock": lockEnabled]), target) }
        guard fed != target else { return }
        fed = target
        Task { [weak self] in await self?.followEdits(target) }
    }

    private func followEdits(_ target: String) async {
        defer { if fed == target { fed = "" } }
        var seen = 0
        while target == profile, !locked, base.flag("feeds") {
            do {
                let news = try await hear(json(["feed": "wait", "after": seen, "took": took[target] ?? 0]))
                guard target == profile, !locked else { return }
                for call in news.rows("called") where call.int("at") > took[target] ?? 0 { answer(Answer(task: call.text("task"), comment: call.text("comment"), bot: call.text("bot"))) }
                took[target] = max(took[target] ?? 0, news.int("at"))
                guard news.int("at") > seen else { continue }
                try await load()
                seen = news.int("at")
            } catch { try? await Task.sleep(nanoseconds: 2_000_000_000) }
        }
    }

    func keepSeats(_ seats: Record) { base["seats"] = seats }

    private func tellNews(quiet: Bool = false) async throws {
        let target = profile
        let chat = window.place.kind == "bot" ? talks["\(window.key).\(bot(window.place.id)?.selfID ?? window.place.id)"]?.id ?? "" : ""
        let open = shown ? [window.task, chat].filter { !$0.isEmpty } : []
        try await Alerts.tell(target, try await send(native("news", ["quiet": quiet, "open": open]), target).rows("news"))
    }

    func opens(_ profile: String, _ id: String) {
        guard profiles[profile] != nil else { return }
        pressed = (profile, id)
        openPressed()
    }

    func wish(_ to: Record, _ window: Window) {
        if !locked { go(to, window) } else if to.text("go") != "lock" { wishes.append((to, window)) }
    }

    private func openWished() {
        run { [self] in
            guard !wishes.isEmpty || talks.values.contains(where: { $0.waits }) else { return }
            let target = profile
            if shell.isEmpty { try await load() }
            guard !locked, target == profile else { return }
            for talk in talks.values where !talk.running { talk.sit() }
            let due = wishes
            wishes = []
            for one in due where windows.contains(where: { $0 === one.window }) { wish(one.to, one.window) }
        }
    }

    private func openPressed() {
        run { [self] in
            guard let wanted = pressed else { return }
            if wanted.profile != profile { try await change(wanted.profile, profiles[wanted.profile] ?? "") }
            guard !locked, pressed?.id == wanted.id else { return }
            pressed = nil
            if shell.isEmpty { try await load() }
            guard let row = try await read(screen("notices", ["id": wanted.id])).rows("rows").first(where: { $0.selfID == wanted.id }) else { return }
            layers.clear()
            act("read_notice", ["id": wanted.id])
            if let next = row.maybe("go") { go(next) }
        }
    }

    func clockChanged() async throws {
        try await load()
        if hasAlerts { try await updateAlarms(true) }
    }

    private func awaitClock() {
        let at = base.num("clockAt")
        clocks?.cancel()
        guard at > 0, at != rang else { return }
        clocks = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(max(at - Date().timeIntervalSince1970 * 1_000, 0) + 50) * 1_000_000)
            guard !Task.isCancelled, let self, !self.locked else { return }
            self.rang = at
            self.run { [self] in
                Chime.heard(self, try await self.send(native("clock")))
                try await self.clockChanged()
            }
        }
    }

    private func dress() {
        let theme = Look.data.text("theme")
        stage?.overrideUserInterfaceStyle = theme == "dark" ? .dark : theme == "light" ? .light : .unspecified
        let name = Look.data.flag("appNamed") ? Look.data.text("appName") : ""
        stage?.windowScene?.title = locked || name.isEmpty ? nil : name
    }

    func wear() {
        let app = UIApplication.shared
        wantedIcon = Look.mark.text("homeIcon")
        guard !wearing, app.applicationState == .active, app.supportsAlternateIcons, (app.alternateIconName ?? "") != wantedIcon else { return }
        wearing = true
        run { [self] in
            defer { wearing = false }
            var worn: String
            repeat {
                while app.applicationState != .active { try await Task.sleep(nanoseconds: 100_000_000) }
                worn = wantedIcon
                try await app.setAlternateIconName(worn.isEmpty ? nil : worn)
            } while worn != wantedIcon
        }
    }

    func speak(_ code: String) {
        Words.choose(code)
        objectWillChange.send()
        run { [self] in
            try await load()
            if hasAlerts { try await updateAlarms(true) }
        }
    }

    func resize(_ size: Int) {
        Look.resize(size)
        objectWillChange.send()
    }

    func refresh() {
        run { [self] in
            _ = try await call(edit("sweep"), profile)
            try await load()
            if hasAlerts { try await updateAlarms(true) }
        }
    }

    func undo() { act("undo") }

    func askUndo(_ redo: Bool) {
        act("ask_undo", ["redo": redo]) { [self] asked in confirmUndo(redo, asked) }
    }

    private func confirmUndo(_ redo: Bool, _ asked: Record) {
        let question = asked.text("question")
        if question.isEmpty { return }
        let action = redo ? tr("やり直す") : tr("元に戻す")
        layers.confirm(action, question, action) { [self] in
            act(redo ? "redo" : "undo", ["step": asked["step"]]) { [self] done in confirmUndo(redo, done) }
        }
    }

    func act(_ request: Record, then: @escaping (Record) -> Void = { _ in }) {
        run { [self] in
            let target = profile
            let done = try await call(request.with(["op": "act"]), target)
            guard !locked, target == profile else { return }
            then(done)
            try await load()
            if request.text("act") == "app_icon" || request.text("key") == "AppIcon" { wear() }
            if hasAlerts { try await updateAlarms(true) }
        }
    }

    func act(_ name: String, _ entries: [String: Any?] = [:], then: @escaping (Record) -> Void = { _ in }) { act(edit(name, entries), then: then) }

    @discardableResult
    func save(_ source: Record, _ values: [String: String]) async throws -> Record {
        let done = try await send(native("save", ["kind": source.text("kind"), "id": source["id"], "original": source.obj("values"), "values": values]))
        try await load()
        return done
    }

    func keyText(_ name: String) -> String { shortcuts[name] ?? defaultKeys.first { $0.0 == name }?.1 ?? "" }

    func bind(_ name: String, _ key: String) {
        if name.isEmpty { shortcuts = [:] } else { shortcuts[name] = key }
        prefs.set(shortcuts, forKey: "shortcuts")
    }

    @discardableResult
    func shortcut(_ name: String) -> Bool {
        guard !locked, layers.quiet else { return false }
        switch name {
        case "新しいタブ": pickPane()
        case "前のタブ": select(strip.step(active, -1))
        case "次のタブ": select(strip.step(active, 1))
        case "タブを複製": copyWindow(active)
        case "タブを閉じる": closeWindow(active)
        case "設定": settings()
        case "戻る": window.move(true)
        case "進む": window.move(false)
        case "ホーム": window.go(Place())
        case "すべてのタスク": window.go(Place("list", "all"))
        case "bot": window.go(Place("bot", base.text("mainBotId")))
        case "通知": notices()
        case "元に戻す": undo()
        case "ターミナル": window.go(Place("terminal"))
        default:
            guard window.place.tabbed else { return false }
            window.terminal.act(name)
        }
        return true
    }

    func updateAlarms(_ enabled: Bool) async throws {
        let target = profile
        let rows = enabled ? try await send(native("alerts"), target).rows("alerts") : []
        for row in rows where !row.text("sound").isEmpty { try? await voice(row, target) }
        try await Alerts.apply(target, rows)
    }

    private func voice(_ row: Record, _ target: String) async throws {
        let to = try Alerts.sound(target, row.text("sound"))
        guard !FileManager.default.fileExists(atPath: to.path) else { return }
        let folder = try Folder.fresh()
        defer { Folder.remove(folder) }
        let from = folder.appendingPathComponent("file")
        _ = try await send(native("clock_sound", ["owner": row.text("owner"), "field": row.text("field"), "path": from.path]), target)
        let made = folder.appendingPathComponent("made.caf")
        try Alerts.convert(from, made)
        try FileManager.default.moveItem(at: made, to: to)
    }

    func schedule(_ enabled: Bool) {
        run { [self] in
            if enabled {
                guard try await Alerts.allow() else { throw Failure(tr("通知が許可されていません。端末の設定で許可してください。")) }
            }
            try await updateAlarms(enabled)
            if enabled { try await tellNews(quiet: true) }
            prefs.set(enabled, forKey: "alerts.\(profile)")
            hasAlerts = enabled
        }
    }

    func authenticate(_ enable: Bool? = nil) {
        guard !verifying else { return }
        verifying = true
        let target = profile
        Task {
            let passed = await owner { fail($0, aloud: true) }
            verifying = false
            if passed && target == profile { verified(enable) }
            greet()
        }
    }

    private func greet() {
        guard asks, locked, lockEnabled, !verifying, shown else { return }
        asks = false
        authenticate()
    }

    func verified(_ enable: Bool? = nil) {
        if let enable {
            prefs.set(enable, forKey: "lock.\(profile)")
            lockEnabled = enable
        }
        if mirrored && !lockEnabled {
            run { [self] in _ = try await send(distant("open", ["secret": "", "lock": false])) }
            lock()
            opened = true
            return
        }
        let closed = locked
        locked = false
        asks = false
        opened = true
        layers.unveil()
        for text in unsaid[profile] ?? [] { layers.say(text) }
        record()
        awake = true
        resetTimer()
        remember()
        if closed { open() }
        openWished()
        openPressed()
    }

    func resumed() {
        shown = true
        guard !locked else { return greet() }
        awake = true
        if mirrored, following == nil { follow(fresh: false) }
        if Look.ready { refresh() }
    }

    func background() {
        shown = false
        keep()
        awake = false
        remote.rest(false)
        Rust.stopHttp()
        following?.cancel()
        following = nil
        asks = locked
    }

    func lock() {
        keep()
        timer?.cancel()
        following?.cancel()
        layers.veil()
        stage?.rootViewController?.presentedViewController?.dismiss(animated: false)
        if !locked { greeting += 1 }
        locked = true
        opened = false
        prefs.removeObject(forKey: "session.used")
        asks = !shown
        awake = false
        remote.rest(false)
        sync.cancel()
        dismissKeyboard()
        forget()
    }

    private static func answerable(_ base: Record) -> Record {
        var kept = base
        var jobs = base.obj("jobs")
        jobs["waiting"] = nil
        kept["jobs"] = jobs
        kept["mainBot"] = nil
        return kept
    }

    private func forget() {
        shell = [:]
        base = Self.answerable(base)
        minds = [:]
        for talk in talks.values { talk.forget() }
        Pictures.forget()
        let held = path
        run { _ = try await Rust.later(held, ["forget": held]) }
    }

    func greeter() async -> Record? {
        let held = path
        do {
            let said = try await Rust.later(held, ["greeter": held])
            Art.keep(said.obj("art"))
            return said
        } catch {
            fail(error)
            return nil
        }
    }

    func keep() {
        saveWindows()
        remember()
        if !locked { do { try drafts.save() } catch { fail(tr("書きかけの文を残せませんでした")) } }
    }

    func resetTimer() {
        used = clock()
        arm()
    }

    private func arm() {
        timer?.cancel()
        guard opened, let limit = idleLimit else { return }
        let left = max(0, limit - (clock() - used))
        timer = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(left * 1_000_000_000))
            if !Task.isCancelled { self?.expire() }
        }
    }

    private var idleLimit: Double? {
        guard let minutes = Double(base.text("autoLock")), minutes > 0 else { return nil }
        return minutes * 60
    }

    private func expire() {
        guard !lockEnabled else { return lock() }
        opened = false
        prefs.removeObject(forKey: "session.used")
    }

    func lockIfIdle() {
        if opened, let limit = idleLimit, clock() - used >= limit { expire() }
    }

    func pulse() async -> Bool {
        let target = profile
        guard Checks.begin(target) else { return false }
        defer { Checks.finish(target) }
        return await runJobs()
    }

    private func runJobs() async -> Bool {
        var success = true
        let target = profile
        guard !mirrored, let jobs = base.maybe("jobs") else { return false }
        for (command, minutes) in [("tick", 1), ("daily", 1), ("routine", 1), ("repeat", 0), ("catch", 0), ("watch", 1), ("pr", 5), ("release", 1440)] {
            if Task.isCancelled || locked || target != profile || !sync.phase.isEmpty { return false }
            if command == "watch" && !jobs.flag("watch") { continue }
            if Self.asked.contains(command) && waiting(command) == nil { continue }
            if command == "release" && !jobs.flag("refresh") { continue }
            let early = command == "release" && jobs.flag("early")
            let key = "last.\(target).\(command)\(early ? ".early" : "")"
            let now = Date().timeIntervalSince1970
            let wait = Double((early ? 60 : minutes) * 60)
            if now - prefs.double(forKey: key) < wait { continue }
            prefs.set(now, forKey: key)
            if command == "watch" {
                let fresh = try? await send(native("job", ["command": "settings", "values": Record()]), target)
                if fresh?.flag("due") != true { continue }
                if Task.isCancelled || locked || target != profile { return false }
            }
            let ok = await job(command, target)
            if Task.isCancelled || locked || target != profile { return false }
            if !ok {
                prefs.set(now - wait + 60, forKey: key)
                success = false
            }
        }
        return success
    }

    func check(loud: Bool = false) {
        guard !checking else { return }
        let target = profile
        Task {
            let ok = await job("watch", target)
            guard target == profile, !locked else { return }
            if (loud || mirrored) && !ok && !why.isEmpty { fail(why) }
        }
    }

    func readPr(_ id: String) {
        told["pr"] = nil
        Task { await job("pr", profile, id) }
    }

    private static let asked: Set<String> = ["repeat", "catch"]

    private func waiting(_ command: String) -> Record? { base.obj("jobs").obj("waiting").maybe(command) }

    private func note(_ kind: String, _ tasks: [String], _ why: String, _ target: String) async {
        guard !locked, profile == target, !why.isEmpty else { return }
        do {
            _ = try await send(native("run_failed", ["kind": kind, "tasks": tasks, "why": why]), target)
            if !locked, profile == target { try await load() }
        } catch {
            if !(error is CancellationError) { fail(tr("実行の記録を残せませんでした")) }
        }
    }

    func forgive(_ id: String) {
        run { [self] in
            _ = try await send(native("run_seen", ["id": id]))
            try await load()
        }
    }

    func again(_ id: String) {
        let target = profile
        run { [self] in
            let made = try await send(native("run_again", ["id": id]))
            try await load()
            guard !mirrored else { return }
            let kind = made.text("kind")
            switch kind {
            case "watch": check()
            case "arrange", "track":
                for task in made.rows("tasks") {
                    arranging[task.selfID] = nil
                    arrange(task.selfID, comment: kind == "track")
                }
            default: await job(kind, target)
            }
        }
    }

    @discardableResult
    func job(_ command: String, _ target: String, _ id: String = "") async -> Bool {
        guard !locked, target == profile else { return false }
        why = ""
        if command == "watch" { checking = true }
        if Self.asked.contains(command) { autos[command] = waiting(command) }
        if command == "watch", !mirrored { autos[command] = ["title": tr("定期チェック")] }
        defer {
            autos[command] = nil
            if command == "watch" { checking = false }
            if command == "routine" || Self.asked.contains(command) { remote.ease() }
        }
        do {
            let asks = ["watch", "routine", "repeat", "catch", "icon", "daily", "pr"].contains(command)
            var values: Record = [:]
            if asks, let saved = try standing(), usable(saved) { values = saved.json }
            if asks, command != "icon" { values["bots"] = line(ownChoices()) }
            values["id"] = id
            if command == "release" { values["version"] = Self.version }
            if command == "icon" && !values.has("endpoint") { return false }
            if asks { values["pcSecret"] = pcSecret() }
            if ["watch", "pr"].contains(command), !mirrored {
                let account = try github.values(target)
                values.merge(account) { _, next in next }
            }
            let result = try await send(native("job", ["command": command, "values": values]), target)
            guard !locked, profile == target else { return false }
            if result.flag("changed") { try await load() }
            told[command] = nil
            return true
        } catch {
            guard !(error is CancellationError), !locked, profile == target else { return false }
            why = error.localizedDescription
            if command != "watch" && told.updateValue(why, forKey: command) != why { fail(why) }
            if command == "watch", !mirrored { await note("watch", [], why, target) }
            return false
        }
    }

    private var told: [String: String] = [:]

    static let version: String = {
        let packed = Bundle.main.url(forResource: "version", withExtension: nil).flatMap { try? String(contentsOf: $0, encoding: .utf8) }
        return packed?.trimmingCharacters(in: .whitespacesAndNewlines) ?? Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }()

    func pcSecret() -> String { (try? connections.linkKey()) ?? "" }

    func loadJobs() async throws {
        shell = try await send(screen("shell"))
        base = try await send(screen("base"))
    }

    func handed(_ id: String) -> Record { (mirrored ? far.obj("autos").obj("tasks").maybe(id) : arranging[id]) ?? [:] }

    func hand(_ command: String, _ id: String) {
        if !mirrored && command != "undo" {
            arranging[id] = nil
            return arrange(id, comment: command == "track")
        }
        run { [self] in
            _ = try await send(native("handed", ["command": command, "id": id]))
            try await load()
        }
    }

    func arrange(_ id: String, comment: Bool) {
        guard base.flag(comment ? "track" : "arrange"), arranging[id]?.flag("busy") != true else { return }
        let kind = comment ? "track" : "arrange"
        let target = profile
        arranging[id] = ["kind": kind, "busy": true]
        let label = comment ? tr("コメントからの更新") : tr("タスクの整理")
        Task {
            let title = (try? await read(screen("task", ["id": id])))?.text("title") ?? ""
            autos[id] = ["title": "\(label): \(title)", "task": id]
            defer { autos[id] = nil }
            do {
                let served = Seat(m: self).served()
                guard let connection = served.config else { throw Failure(tr("{name} の接続を設定してください", ["name": served.name])) }
                var values = connection.json.with(["pcSecret": pcSecret()])
                if !comment {
                    let account = try github.values(target)
                    values.merge(account) { _, next in next }
                }
                let result = try await send(native("arrange", ["id": id, "comment": comment, "values": values]), target)
                guard target == profile else { return }
                arranging[id] = nil
                guard !locked else { return }
                try await load()
            } catch {
                guard target == profile else { return }
                if error is CancellationError { return arranging[id] = nil }
                arranging[id] = ["kind": kind, "why": error.localizedDescription]
                await note(kind, [id], error.localizedDescription, target)
            }
        }
    }

    func select(_ index: Int) {
        guard windows.indices.contains(index) else { return }
        active = index
        saveWindows()
    }

    func addWindow(_ place: Place = Place()) {
        windows.append(Window(place))
        active = windows.count - 1
        saveWindows()
    }

    func copyWindow(_ index: Int) {
        windows.insert(windows[index].copied(), at: index + 1)
        active = index + 1
        saveWindows()
    }

    func closeWindow(_ index: Int) {
        guard windows.indices.contains(index), windows.count > 1 else { return }
        let key = windows[index].key
        let next = index < active || active == windows.count - 1 ? max(0, active - 1) : active
        active = min(next, windows.count - 2)
        windows.remove(at: index)
        talks = talks.filter { !$0.key.hasPrefix(key) || $0.value.held }
        saveWindows()
    }

    func moveWindow(_ from: Int, _ to: Int) {
        guard windows.indices.contains(from), windows.indices.contains(to), from != to else { return }
        let shown = window
        var next = windows
        next.insert(next.remove(at: from), at: to)
        windows = next
        active = next.firstIndex { $0 === shown } ?? 0
        saveWindows()
    }

    func saveWindows() {
        if strip.groups.isEmpty { storeWindows() } else { strip.tidy() }
    }

    private func settle(_ order: [String], _ active: String, _ closed: [String]) {
        if !closed.isEmpty && closed.count == windows.count { windows.append(Window()) }
        let gone = windows.filter { closed.contains($0.key) }.map(\.key)
        let rank = { (window: Window) in order.firstIndex(of: window.key) ?? order.count }
        let next = windows.filter { !gone.contains($0.key) }.sorted { rank($0) < rank($1) }
        let at = windows.firstIndex { $0.key == active } ?? 0
        let before = windows[..<at].filter { !gone.contains($0.key) }.count
        windows = next
        self.active = next.firstIndex { $0.key == active } ?? min(before, next.count - 1)
        talks = talks.filter { talk in talk.value.held || !gone.contains { talk.key.hasPrefix($0) } }
        storeWindows()
    }

    private func storeWindows() {
        for one in windows {
            for (key, talk) in talks where key == "\(one.key).\(talk.bot)" && !talk.id.isEmpty { one.chats[talk.bot] = talk.id }
        }
        let keys = windows.map(\.key)
        let groups = strip.groups.map { group in group.with(["tabs": group.strings("tabs").compactMap { keys.firstIndex(of: $0) }.map(String.init)]) }
        prefs.set(line(["active": active, "windows": windows.map { $0.record() }, "groups": groups] as Record), forKey: "windows.\(profile)")
    }

    private func restoreWindows() {
        let made = kept()
        windows = made.0.isEmpty ? [Window()] : made.0
        active = min(max(made.1, 0), windows.count - 1)
        fetched.wake(profile)
        let saved = prefs.string(forKey: "windows.\(profile)").flatMap { try? parsed($0) }
        strip.restore((saved?.rows("groups") ?? []).map { group in
            group.with(["tabs": group.strings("tabs").compactMap(Int.init).filter(windows.indices.contains).map { windows[$0].key }])
        })
    }

    private func kept() -> ([Window], Int) {
        let key = "windows.\(profile)"
        if let text = prefs.string(forKey: key), let saved = try? parsed(text) {
            return (saved.rows("windows").map { Window().restore($0) }, saved.int("active"))
        }
        if let data = prefs.data(forKey: key), let saved = try? parsed(String(decoding: data, as: UTF8.self)) {
            return (saved.rows("windows").map { Window().earlier($0) }, saved.int("active"))
        }
        if let data = prefs.data(forKey: "lastScreen.\(profile)"), let last = try? parsed(String(decoding: data, as: UTF8.self)) {
            return ([Window(Window.moved(last))], 0)
        }
        return ([], 0)
    }

    func nameProfile(_ key: String, _ name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        profiles[key] = name
        prefs.set(profiles, forKey: "profiles")
    }

    func forgetProfile(_ key: String) {
        profiles[key] = nil
        prefs.set(profiles, forKey: "profiles")
        prefs.removeObject(forKey: "lock.\(key)")
        prefs.removeObject(forKey: "fetched.\(key)")
    }

    func passed(_ said: Record) async throws {
        let old = profile
        let next = said.text("profile")
        keep()
        try await updateAlarms(false)
        for (name, value) in prefs.dictionaryRepresentation() {
            let parts = name.components(separatedBy: ".")
            if parts.contains(old) { prefs.set(value, forKey: parts.map { $0 == old ? next : $0 }.joined(separator: ".")) }
        }
        prefs.set(true, forKey: "lock.\(next)")
        prefs.set(true, forKey: "passed.\(old)")
        prefs.removeObject(forKey: "alerts.\(old)")
        try Drafts.copy(old, next)
        try await change(next, said.text("name"), proven: true)
        forgetProfile(old)
    }

    func goHome() async throws {
        if let key = orderedProfiles.first(where: { !Mobile.mirrors($0) }) { return try await change(key, profiles[key] ?? "") }
        try await change(UUID().uuidString, tr("デフォルト"))
    }

    var orderedProfiles: [String] {
        profiles.keys.sorted { a, b in
            if a == "data" || b == "data" { return a == "data" && b != "data" }
            return (profiles[a] ?? "").localizedStandardCompare(profiles[b] ?? "") == .orderedAscending
        }
    }

    func selectProfile(_ key: String, _ name: String? = nil) {
        run { [self] in try await change(key, name ?? profiles[key] ?? "") }
    }

    func addProfile(_ name: String) {
        guard !adding else { return }
        adding = true
        run { [self] in
            defer { adding = false }
            try await change(UUID().uuidString, name)
        }
    }

    func change(_ key: String, _ name: String, proven: Bool = false) async throws {
        if proven, Mobile.mirrors(key) { try await reach(key) }
        if proven || !Mobile.mirrors(key) { _ = try await call(screen("base"), key) }
        let look = try? await call(screen("look"), key)
        if let look { await Scenery.prepare(look) }
        let words = await Words.heard(key)
        keep()
        nameProfile(key, name)
        prefs.set(key, forKey: "current")
        sync.cancel()
        let rested = remote.rest(true)
        remote.forget()
        plan.stop()
        github.cancel()
        Rust.stopHttp()
        away[profile] = talks.filter { $0.value.running }
        following?.cancel()
        far = [:]
        profile = key
        Words.take(words)
        Look.path = path
        Art.expire()
        Pictures.forget()
        lockEnabled = prefs.bool(forKey: "lock.\(key)")
        locked = !proven && (lockEnabled ? !opened : mirrored)
        asks = false
        awake = !locked
        hasAlerts = prefs.bool(forKey: "alerts.\(key)")
        talks = (away.removeValue(forKey: key) ?? [:]).filter { $0.value.held }
        arranging = [:]
        autos = [:]
        answers = []
        unsaved = [:]
        minds = [:]
        wishes = []
        wanted = prefs.string(forKey: "service.\(key)") ?? ""
        dock = dockKept()
        layers.clear()
        restoreWindows()
        base = [:]
        shell = [:]
        spaces = []
        if let look { Look.read(look) }
        dress()
        if !locked {
            try drafts.load(key)
            if proven {
                await rested.value
                if mirrored { try await reach(key) }
            }
            if proven || !mirrored { try await load() }
            if mirrored { follow() } else { movePhoto() }
        }
        resetTimer()
        asks = locked
        greet()
    }

    func staged<T>(_ url: URL, _ use: (URL) async throws -> T) async throws -> T {
        let folder = try Folder.fresh()
        defer { Folder.remove(folder) }
        let open = url.startAccessingSecurityScopedResource()
        defer { if open { url.stopAccessingSecurityScopedResource() } }
        let name = ["", ".", "..", "/"].contains(url.lastPathComponent) ? "file" : url.lastPathComponent
        let file = folder.appendingPathComponent(name)
        try await Task.detached { try FileManager.default.copyItem(at: url, to: file) }.value
        return try await use(file)
    }

    func attach(_ urls: [URL], _ id: String, schedule: Bool = false) {
        run { [self] in
            for url in urls {
                _ = try await staged(url) { try await self.send(native("attach", ["id": id, "path": $0.path, "schedule": schedule])) }
            }
            try await load()
        }
    }

    func detach(_ id: String, _ parent: String, schedule: Bool = false) {
        run { [self] in
            _ = try await send(native("detach", ["id": id, "parent": parent, "schedule": schedule]))
            try await load()
        }
    }

    func importProfile(_ url: URL) {
        run { [self] in
            try await staged(url) { file in
                let key = UUID().uuidString
                _ = try await self.call(native("import", ["path": file.path]), key)
                try await self.change(key, file.deletingPathExtension().lastPathComponent)
            }
        }
    }

    func importRules(_ urls: [URL], _ workspace: String?) {
        run { [self] in
            let files = try await Task.detached { try urls.map(picked) }.value
            _ = try await send(edit("import_rules", ["workspace": workspace, "files": files]))
            try await load()
        }
    }

    func importTasks(_ url: URL, _ scope: String) {
        run { [self] in
            _ = try await staged(url) { try await self.send(edit("import", ["scope": scope, "path": $0.path])) }
            try await load()
        }
    }

    func copied<T>(_ request: Record, _ use: (URL, Record) async throws -> T) async throws -> T {
        let folder = try Folder.fresh()
        defer { Folder.remove(folder) }
        let file = folder.appendingPathComponent("file")
        return try await use(file, try await send(request.with(["path": file.path])))
    }

    func export(_ name: String, _ request: Record) {
        run { [self] in
            let folder = try Folder.fresh()
            let file = folder.appendingPathComponent(safeName(name))
            do {
                _ = try await send(request.with(["path": file.path]))
                guard !locked else {
                    Folder.remove(folder)
                    return
                }
                Share.open(self, file) { _ in Folder.remove(folder) }
            } catch {
                Folder.remove(folder)
                throw error
            }
        }
    }

    func copy(_ text: String) {
        UIPasteboard.general.string = text
    }

    func clipboard() -> String { UIPasteboard.general.string ?? "" }

    func browse(_ url: String) {
        guard let target = URL(string: url) else {
            fail(tr("リンクを開けるアプリがありません"))
            return
        }
        UIApplication.shared.open(target) { [weak self] ok in if !ok { self?.fail(tr("リンクを開けるアプリがありません")) } }
    }

    func present(_ page: UIViewController) {
        guard var top = stage?.rootViewController else { return }
        while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
        if let popover = page.popoverPresentationController, popover.sourceView == nil {
            popover.sourceView = top.view
            popover.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
            popover.permittedArrowDirections = []
        }
        top.present(page, animated: true)
    }

    func dismiss(_ page: UIViewController?) {
        guard let page else { return }
        guard page.isBeingPresented, let opening = page.transitionCoordinator else { return page.dismiss(animated: true) }
        opening.animate(alongsideTransition: nil) { _ in
            DispatchQueue.main.async { page.dismiss(animated: true) }
        }
    }
}

func safeName(_ name: String) -> String {
    let last = name.split(separator: "/").last.map(String.init) ?? ""
    return ["", ".", ".."].contains(last) ? "file" : last
}

private func picked(_ url: URL) throws -> [String: String] {
    let open = url.startAccessingSecurityScopedResource()
    defer { if open { url.stopAccessingSecurityScopedResource() } }
    var refused: NSError?
    var read: Result<Data, Error> = .failure(CocoaError(.fileReadUnknown))
    NSFileCoordinator().coordinate(readingItemAt: url, error: &refused) { at in read = Result { try Data(contentsOf: at) } }
    if let refused { throw refused }
    return ["name": url.lastPathComponent, "folder": url.deletingLastPathComponent().lastPathComponent, "data": try read.get().base64EncodedString()]
}

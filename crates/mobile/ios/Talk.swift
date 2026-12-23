import SwiftUI

let allowances: [(String, String)] = [
    ("tools", "タスクの読み取り"), ("expanded_read", "予定・記録・設定の読み取り"), ("propose", "変更"),
    ("expanded_write", "設定・削除の変更"), ("gh", "GitHub"), ("style", "会話の装飾"), ("include", "bot の指示"), ("policy", "AI のルール"),
]
private let usual: Set<String> = ["tools", "expanded_read", "propose", "expanded_write", "gh", "include", "policy"]

let efforts: [(String, String)] = [("default", "標準"), ("low", "low"), ("medium", "medium"), ("high", "high"), ("xhigh", "xhigh"), ("max", "max")]

@MainActor final class Talk: ObservableObject {
    private unowned let m: Mobile
    let bot: String
    @Published private(set) var id = ""
    @Published private(set) var form: Record?
    @Published var page = ""
    @Published private(set) var running = false { didSet { if running != oldValue { m.objectWillChange.send() } } }
    @Published private(set) var since = Date()
    @Published private(set) var sent = ""
    @Published var fault = ""
    @Published private(set) var output = ""
    @Published private(set) var usage = ""
    @Published private(set) var steps: [Record] = []
    @Published private(set) var asks: Record?
    @Published var about: [Record] = []
    @Published var opened: [Int] = []
    @Published private(set) var pick: Record
    private var workspace = ""
    private(set) var routine = ""
    private var always: Set<String> = []
    private var fresh = false
    private var job: Task<Void, Never>?
    private let key: String

    init(_ m: Mobile, _ bot: String) {
        self.m = m
        self.bot = bot
        key = "talk.\(m.profile).\(bot)"
        pick = Talk.kept(m, key)
    }

    static func draftKey(_ bot: String, _ id: String) -> String { "chat:\(id.isEmpty ? bot : id)" }

    var held: Bool { running || !fault.isEmpty }
    var draft: String { Talk.draftKey(bot, form?.rows("history").isEmpty ?? true ? "" : id) }
    var history: [Record] { form?.rows("rows") ?? [] }
    var pending: Record? { form?.maybe("pending") }
    var pcs: [Record] { form?.rows("pcs") ?? [] }
    var pc: String { form?.obj("values").text("pc") ?? "" }

    private static func kept(_ m: Mobile, _ name: String) -> Record { (m.prefs.string(forKey: name).flatMap { try? parsed($0) }) ?? [:] }

    private var own: String? { form?.rows("history").isEmpty ?? true ? nil : "\(key).\(id)" }

    private func picked() -> Record {
        guard let own else { return Talk.kept(m, key) }
        return Talk.kept(m, [own, key + ".before", key].first { m.prefs.object(forKey: $0) != nil } ?? key)
    }

    func choose(_ entries: [String: Any?]) {
        m.objectWillChange.send()
        let next = pick.with(entries)
        if m.prefs.object(forKey: key + ".before") == nil { m.prefs.set(line(Talk.kept(m, key)), forKey: key + ".before") }
        m.prefs.set(line(next), forKey: key)
        if let own { m.prefs.set(line(next), forKey: own) }
        pick = next
        for talk in m.talks.values where talk.key == key { talk.pick = talk.picked() }
    }

    private func settlePick() {
        if let own { m.prefs.set(line(pick), forKey: own) }
    }

    func ready() async throws {
        if form == nil && !running { try await read() }
    }

    @Published private(set) var once: Record?
    var limited: Bool { once != nil || allowances.contains { allowed($0.0) != usual.contains($0.0) } }

    func once(_ on: Bool) { once = on ? pick.obj("allow") : nil }

    func allow(_ name: String, _ on: Bool) {
        let next = (once ?? pick.obj("allow")).with([name: on])
        if once != nil { once = next } else { choose(["allow": next]) }
    }

    func allowed(_ name: String) -> Bool {
        let set = once ?? pick.obj("allow")
        return set.has(name) ? set.flag(name) : usual.contains(name)
    }

    var seat: Seat { Seat(m: m, talk: self) }
    func served() -> Served { seat.served() }

    private func ask() -> Record {
        screen("talk", [
            "bot": bot, "id": id.isEmpty ? nil : id, "workspace": workspace.isEmpty ? nil : workspace, "routine": routine.isEmpty ? nil : routine,
        ])
    }

    func open(_ chat: String, _ space: String = "") {
        guard !running else { return }
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty
        always = []
        fault = ""
        output = ""
        usage = ""
        opened = []
        form = nil
        load()
    }

    func load() {
        guard !running, routine.isEmpty else { return }
        Task {
            do { try await read() } catch { if !(error is CancellationError) { fault = error.localizedDescription } }
        }
    }

    private func read() async throws {
        if id.isEmpty && !fresh && routine.isEmpty {
            let last = try await m.read(screen("chats", ["q": ""])).rows("rows").first { $0.obj("bot").selfID == bot }
            id = last?.selfID ?? ""
        }
        let next = try await m.read(ask())
        id = next.selfID
        form = next
        if !running { pick = picked() }
    }

    func run(_ routine: String, _ workspace: String) {
        guard !running else { return }
        id = ""
        self.workspace = workspace
        self.routine = routine
        pick = Talk.kept(m, key)
        always = []
        fault = ""
        usage = ""
        form = nil
        start { [self] in form?.obj("values").text("message") ?? "" }
    }

    func send(_ text: String) {
        let links = about.map { "[\($0.text("title"))](\($0.text("url")))" }.joined(separator: " ")
        let message = [links, text.trimmingCharacters(in: .whitespacesAndNewlines)].filter { !$0.isEmpty }.joined(separator: "\n")
        guard !message.isEmpty, !running, pending == nil else { return }
        m.drafts[draft] = ""
        let kept = about
        about = []
        sent = message
        let target = m.profile
        start(lost: { [self] in
            guard target == m.profile, !m.locked else {
                do { try Drafts.restore(target, draft, message) } catch { m.fail("書きかけの文を残せませんでした") }
                return
            }
            about += kept
            if m.drafts[draft].isEmpty { m.drafts[draft] = text }
        }) { message }
    }

    private func start(lost: @escaping () -> Void = {}, _ message: @escaping () -> String) {
        let target = m.profile
        running = true
        since = Date()
        fault = ""
        output = ""
        steps = []
        asks = nil
        job = Task {
            var done = false
            var watcher: Task<Void, Never>?
            defer {
                watcher?.cancel()
                m.remote.ease()
                if !Task.isCancelled {
                    if done && pending == nil { once = nil }
                    steps = []
                    asks = nil
                    sent = ""
                    running = false
                }
            }
            do {
                try await read()
                sent = message()
                guard let original = form else { return }
                var values = original.map("values")
                if !m.mirrored {
                    let served = served()
                    guard let config = served.config else { throw Failure("\(served.name) の接続を設定してください") }
                    values.merge(fields(served, config)) { _, next in next }
                    for (name, _) in allowances { values[name] = String(allowed(name)) }
                }
                values["message"] = sent
                if m.mirrored || !pc.isEmpty {
                    let chat = id
                    values["pcSecret"] = m.pcSecret()
                    watcher = Task { await watch(chat) }
                }
                let next = try await m.send(native("ask", ["original": original, "values": values]), target)
                done = true
                try Task.checkCancellation()
                guard target == m.profile else { return }
                routine = ""
                try await read()
                settlePick()
                usage = next.text("acpUsage")
                sent = ""
                if !m.mirrored, let asked = pending, !asked.flag("confirm") || always.contains(asked.text("name")) || m.base.obj("jobs").flag("auto") { try await settle(true) }
                try await m.load()
            } catch {
                if error is CancellationError || Task.isCancelled { return }
                fault = error.localizedDescription
                if !done { lost() }
            }
        }
    }

    private func watch(_ chat: String) async {
        var after = 0
        while let news = try? await m.hear(linked("watch", ["chat": chat, "after": after])), !Task.isCancelled {
            after = news.int("revision")
            guard news.flag("running") else { continue }
            steps = news.rows("steps")
            asks = news.maybe("asks")
        }
    }

    func decide(_ answer: String) {
        guard let ask = asks?.int("id") else { return }
        asks = nil
        m.run { [self] in _ = try await m.send(linked("decide", ["chat": id, "ask": ask, "answer": answer])) }
    }

    func choosePc(_ pc: String) {
        m.run { [self] in
            _ = try await m.send(native("choose_pc", ["bot": bot, "id": pc]))
            for talk in m.talks.values where talk.bot == bot { talk.load() }
        }
    }

    func fields(_ served: Served, _ config: Connection) -> [String: String] {
        var made = ["endpoint": config.endpoint, "model": served.model, "token": config.plan ? "" : config.token, "effort": served.effort]
        made["provider"] = config.plan ? "chatgpt" : config.provider
        made["cwd"] = config.cwd
        if config.local { made["profileModel"] = config.model }
        if !pick.text("service").isEmpty { made["acpAgent"] = "profile" }
        if !pick.text("service").isEmpty || !pick.text("model").isEmpty { made["selectedModel"] = "true" }
        return made.merging((try? m.github.values()) ?? [:]) { _, next in next }
    }

    func stop() {
        guard running else { return }
        let asked = sent
        let chat = id
        if !steps.isEmpty || m.mirrored {
            m.run { [self] in _ = try await m.send(native("stop", ["id": chat])) }
            return
        }
        job?.cancel()
        Task { _ = try? await m.send(native("stop", ["id": chat])) }
        running = false
        sent = ""
        if m.drafts[draft].isEmpty { m.drafts[draft] = asked }
    }

    func answer(_ approve: Bool, keep: Bool = false) {
        guard !running else { return }
        if keep, let name = pending?.text("name") { always.insert(name) }
        running = true
        since = Date()
        job = Task {
            defer {
                if !Task.isCancelled {
                    if pending == nil { once = nil }
                    running = false
                }
            }
            do { try await settle(approve) } catch {
                if error is CancellationError || Task.isCancelled { return }
                fault = error.localizedDescription
            }
        }
    }

    private func settle(_ approve: Bool) async throws {
        let github = try m.github.values()
        let done = try await m.send(native("review_proposal", ["id": id, "bot": bot, "expected": pending, "approve": approve, "values": github.merging(["id": id]) { _, next in next }]))
        output = done.text("output")
        try await read()
        if output.contains("\"ticket\""), let last = history.last(where: { $0.text("kind") == "tools" }) { opened.append(last.int("at")) }
        try await m.load()
        for job in done.rows("jobs") { m.arrange(job.selfID, comment: job.flag("comment")) }
    }
}

extension Mobile {
    func quote(_ bot: String, _ text: String) {
        run { [self] in
            window.go(Place("bot", bot))
            let talk = talk(bot)
            talk.page = ""
            try await talk.ready()
            drafts[talk.draft] = [drafts[talk.draft], text].filter { !$0.isEmpty }.joined(separator: "\n") + "\n"
        }
    }

    func talk(_ bot: String, _ window: Window? = nil, chat: String = "") -> Talk {
        let own = self.bot(bot)?.selfID ?? bot
        let key = "\((window ?? self.window).key).\(own)"
        let kept = talks[key]
        if let kept, kept.running { return kept }
        let wanted = chat.isEmpty ? kept?.id ?? "" : chat
        let found = kept != nil && wanted.isEmpty ? nil : left(own, wanted)
        if let kept, found == nil { return kept }
        let made = found ?? Talk(self, own)
        talks[key] = made
        return made
    }

    private func left(_ bot: String, _ chat: String) -> Talk? {
        let open = windows.map { "\($0.key).\(bot)" }
        let found = talks.filter { $0.value.bot == bot && $0.value.held && !open.contains($0.key) && (chat.isEmpty || $0.value.id == chat) }
        let at = found.first { $0.value.running }?.key ?? found.first?.key
        return at.flatMap { talks.removeValue(forKey: $0) }
    }

    func openChat(_ bot: String, _ id: String = "", _ workspace: String = "") {
        let own = bot.isEmpty ? base.text("mainBotId") : bot
        let talk = talk(own, chat: id)
        talk.page = ""
        if id.isEmpty || talk.id != id { talk.open(id, workspace) }
        window.go(Place("bot", own))
    }

    func runRoutine(_ bot: String, _ routine: String, _ workspace: String) {
        let own = self.bot(bot)?.selfID ?? bot
        let key = "\(window.key).\(own)"
        let talk = talks[key] ?? Talk(self, own)
        talks[key] = talk
        talk.page = ""
        talk.run(routine, workspace)
        layers.clear()
        window.go(Place("bot", own))
    }

    func askAbout(_ task: Record) {
        let own = base.text("mainBotId")
        openChat(own)
        talk(own).about = [["title": task.text("title"), "url": task.text("url")]]
    }

    func deleteChat(_ row: Record) {
        layers.confirm("会話を消す", "「\(row.text("title"))」を消します。元に戻せません。", "消す") { [self] in
            run { [self] in
                let id = row.selfID
                _ = try await send(native("delete_chat", ["id": id, "bot": row.obj("bot").selfID, "updated": row["updated"]]))
                for talk in talks.values where talk.id == id { talk.open("") }
                try await load()
            }
        }
    }
}

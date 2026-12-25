import SwiftUI

let efforts: [(String, String)] = [("default", "標準"), ("low", "low"), ("medium", "medium"), ("high", "high"), ("xhigh", "xhigh"), ("max", "max")]

struct Carried: Identifiable {
    let id = UUID()
    let name: String
    var part: Record?
}

struct Later {
    let mark = UUID().uuidString
    let text: String
    var files: [Record] = []
    var taken = false
}

struct Rewrite {
    let at: Int
    let text: String
}

struct Branch: Equatable {
    let chat: String
    let at: Int
}

@MainActor final class Talk: ObservableObject {
    private unowned let m: Mobile
    let bot: String
    let thread: Branch?
    @Published var branch: Int?
    var busy: Bool { (steps + rows.flatMap { $0.rows("steps") }).contains { $0.text("state") == "running" } }
    @Published private(set) var id = ""
    @Published private(set) var form: Record? { didSet { edition += 1 } }
    private(set) var edition = 0
    @Published var page = ""
    @Published private(set) var running = false { didSet { if running != oldValue { m.objectWillChange.send() } } }
    @Published private(set) var since = Date()
    @Published private(set) var sent = ""
    @Published private(set) var sentFiles: [Record] = []
    @Published private var shelves: [String: [Carried]] = [:]
    var files: [Carried] {
        get { shelves[shelf] ?? [] }
        set { shelves[shelf] = newValue.isEmpty ? nil : newValue }
    }
    private var shelf: String { form == nil && thread == nil ? "chat:\(id)" : draft }
    @Published var fault = ""
    @Published private(set) var output = ""
    @Published private(set) var steps: [Record] = []
    @Published private(set) var asks: Record?
    @Published private(set) var rows: [Record] = []
    @Published private(set) var later: [Later] = []
    private var offering = false
    @Published var editing: Int?
    private var edits: [Rewrite] = []
    @Published private(set) var reacted: [String] = []
    @Published var writing = ""
    var about: [Record] {
        get { m.drafts.about(draft) }
        set { m.drafts.hold(draft, newValue) }
    }
    @Published var opened: [Int] = []
    @Published private(set) var pick: Record
    private var workspace = ""
    private(set) var routine = ""
    private var always: Set<String> = []
    private var fresh = false
    private var made: [String] = []
    private var turn = 0
    private var rescued: (before: String, after: String)?
    private var job: Task<Void, Never>?
    private var after: (() -> Void)?
    private var hearing: Task<Void, Never>?
    private let key: String
    private let home: String
    private var missed: [Record] = []

    init(_ m: Mobile, _ bot: String, _ thread: Branch? = nil) {
        self.m = m
        self.thread = thread
        self.bot = bot
        home = m.profile
        key = "talk.\(m.profile).\(bot)"
        pick = Talk.kept(m, key)
    }

    static func draftKey(_ bot: String, _ id: String) -> String { "chat:\(id.isEmpty ? bot : id)" }

    var held: Bool { running || !fault.isEmpty }
    var draft: String {
        if let thread { return "chat:\(thread.chat)/\(thread.at)" }
        return Talk.draftKey(bot, form?.rows("history").isEmpty ?? true ? "" : id)
    }
    var history: [Record] { form?.rows("rows") ?? [] }
    var stamp: String { form?.text("stamp") ?? "" }
    var pending: Record? { form?.maybe("pending") }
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

    private var minds: [Record] = []
    private var lent: [String: String]?
    var waits: Bool { !minds.isEmpty }

    private func settlePick() {
        if let own { m.prefs.set(line(pick), forKey: own) }
    }

    func ready() async throws {
        if form == nil && !running { try await read() }
    }

    private(set) lazy var usage = Usage(m, self)
    var seat: Seat { Seat(m: m, talk: self) }
    func served() -> Served { seat.served() }

    private func ask() -> Record {
        screen("talk", [
            "bot": bot, "id": id.isEmpty ? nil : id, "workspace": workspace.isEmpty ? nil : workspace, "routine": routine.isEmpty ? nil : routine,
            "thread": thread.map { json(["chat": $0.chat, "at": $0.at]) },
        ])
    }

    func open(_ chat: String, _ space: String = "") {
        guard !running else { return }
        turn += 1
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty
        made = []
        always = []
        fault = ""
        output = ""
        opened = []
        editing = nil
        edits = []
        branch = nil
        form = nil
        load()
    }

    func load() {
        guard !running, routine.isEmpty else { return }
        let turn = turn
        Task {
            guard turn == self.turn else { return }
            do { try await read() } catch { if !(error is CancellationError) { fault = m.why(error) } }
        }
    }

    private func read() async throws {
        let turn = turn
        if id.isEmpty && !fresh && routine.isEmpty && thread == nil {
            let last = try await m.read(screen("chats", ["q": ""])).rows("rows").first { $0.obj("bot").selfID == bot }
            guard turn == self.turn else { return }
            id = last?.selfID ?? ""
        }
        let next = try await m.read(ask())
        guard turn == self.turn else { return }
        let from = shelf
        id = next.selfID
        form = next
        carryFiles(from)
        edits.forEach(rewritten)
        if !running { pick = picked() }
        m.askMind(m.mindKey(bot, id))
    }

    func forget() {
        guard !held, !busy, !waits, thread == nil, editing == nil, edits.isEmpty, later.isEmpty, routine.isEmpty, !(form?.rows("history").isEmpty ?? true) else { return }
        turn += 1
        hearing?.cancel()
        let from = shelf
        form = nil
        rows = []
        steps = []
        output = ""
        sent = ""
        sentFiles = []
        carryFiles(from)
    }

    private func carryFiles(_ from: String) {
        guard shelf != from, let moved = shelves.removeValue(forKey: from) else { return }
        files = moved + files
    }

    func react(_ at: Int, _ emoji: String) {
        guard m.writes else { return }
        let chat = id
        let target = m.profile
        flip(at, emoji)
        m.run { [self] in
            do {
                _ = try await m.send(native("react", ["id": chat, "bot": bot, "at": at, "emoji": emoji]), target)
            } catch {
                if chat == id { flip(at, emoji) }
                throw error
            }
            guard chat == id, target == m.profile, !running else { return }
            try await read()
            hear()
        }
    }

    private func flip(_ at: Int, _ emoji: String) {
        guard let form else { return }
        let name = m.bot(bot)?.text("name") ?? ""
        let rows = history.map { row -> Record in
            guard ["me", "bot"].contains(row.text("kind")), row.int("at", -1) == at else { return row }
            var chips = row.rows("reactions")
            if let found = chips.firstIndex(where: { $0.text("emoji") == emoji }) {
                let chip = chips[found]
                if chip.flag("mine") && !chip.flag("both") { chips.remove(at: found) } else {
                    let mine = !chip.flag("mine")
                    chips[found] = chip.with(["mine": mine, "both": mine, "who": mine ? "あなたと \(name)" : name])
                }
            } else {
                chips.append(json(["emoji": emoji, "mine": true, "both": false, "who": "あなた"]))
            }
            return row.with(["reactions": chips])
        }
        self.form = form.with(["rows": rows])
    }

    func rewrite(_ at: Int, _ text: String) {
        editing = nil
        let said = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard m.writes, !said.isEmpty, let old = history.first(where: { $0.text("kind") == "me" && $0.int("at", -1) == at }), old.text("text") != said else { return }
        edits.removeAll { $0.at == at }
        edits.append(Rewrite(at: at, text: said))
        edits.forEach(rewritten)
        if !running && pending == nil { sendEdit() }
    }

    private func rewritten(_ edit: Rewrite) {
        guard let form else { return }
        let rows = history.map { row -> Record in
            guard row.text("kind") == "me", row.int("at", -1) == edit.at else { return row }
            return row.with(["text": edit.text, "prose": [Record](), "edited": true])
        }
        self.form = form.with(["rows": rows])
    }

    private func sendEdit() {
        guard let edit = edits.first else { return }
        start(edit: edit, lost: { [self] in
            edits = []
            if !m.locked { Task { try? await read() } }
        }) { "" }
    }

    private func hear() {
        hearing?.cancel()
        guard !m.mirrored, form?.flag("noted") == true else { return }
        let chat = id
        let target = m.profile
        hearing = Task {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            guard !Task.isCancelled, chat == id, target == m.profile, !m.locked, !running, pending == nil, served().config != nil else { return }
            start(hears: true) { "" }
        }
    }

    func run(_ routine: String, _ workspace: String) {
        guard !running else { return }
        turn += 1
        id = ""
        self.workspace = workspace
        self.routine = routine
        pick = Talk.kept(m, key)
        always = []
        fault = ""
        form = nil
        start { [self] in form?.obj("values").text("message") ?? "" }
    }

    func attach(_ name: String, _ put: @escaping ((URL) async throws -> Record) async throws -> Record) {
        let held = Carried(name: name)
        files.append(held)
        let target = m.profile
        Task {
            do {
                let part = try await put { [self] in try await m.send(native("chat_attach", ["path": $0.path]), target) }
                for (name, all) in shelves {
                    if let at = all.firstIndex(where: { $0.id == held.id }) { shelves[name]?[at].part = part }
                }
            } catch {
                for name in shelves.keys { shelves[name]?.removeAll { $0.id == held.id } }
                if !(error is CancellationError) { m.fail(m.why(error)) }
            }
        }
    }

    func attach(_ urls: [URL]) {
        for url in urls { attach(url.lastPathComponent) { [m] in try await m.staged(url, $0) } }
    }

    func attach(_ data: Data, _ name: String) {
        attach(name) { put in
            let folder = try Folder.fresh()
            defer { Folder.remove(folder) }
            let file = folder.appendingPathComponent(safeName(name))
            try data.write(to: file)
            return try await put(file)
        }
    }

    private func hold(_ parts: [Record]) { files += parts.map { Carried(name: $0.text("name"), part: $0) } }

    func send(_ text: String) {
        guard files.allSatisfy({ $0.part != nil }) else { return }
        let parts = files.compactMap(\.part)
        files = []
        deliver(text, parts)
    }

    func absorb(_ text: String) {
        guard ["task/", "workspace/", "comment/"].contains(where: { text.contains("malakt-mahoz://" + $0) }) else { return }
        m.run { [self] in
            let said = try await m.read(screen("carried", ["text": text]))
            guard m.drafts[draft] == text, !said.rows("about").isEmpty else { return }
            m.drafts[draft] = said.text("rest")
            hold(about: said.rows("about"))
        }
    }

    func hold(about more: [Record]) { about += more.filter { one in !about.contains { $0.text("url") == one.text("url") } } }

    func drop(_ one: Record) { about.removeAll { $0.text("url") == one.text("url") } }

    private func deliver(_ text: String, _ parts: [Record]) {
        let links = about.map { "[\($0.text("title"))](\($0.text("url")))" }.joined(separator: " ")
        let message = [links, text.trimmingCharacters(in: .whitespacesAndNewlines)].filter { !$0.isEmpty }.joined(separator: "\n")
        guard !message.isEmpty || !parts.isEmpty else { return }
        m.drafts[draft] = ""
        if running || pending != nil {
            about = []
            later.append(Later(text: message, files: parts))
            offer()
            return
        }
        let kept = about
        about = []
        sent = message
        sentFiles = parts
        let target = m.profile
        start(files: parts, lost: { [self] in
            guard target == m.profile, !m.locked else {
                do { try Drafts.restore(target, draft, message) } catch { m.fail("書きかけの文を残せませんでした") }
                return
            }
            hold(about: kept)
            putBack([text])
            hold(parts)
        }) { message }
    }

    func pick(_ option: String) {
        guard !running, pending == nil else { return }
        sent = option
        start { option }
    }

    private func putBack(_ texts: [String]) {
        m.drafts[draft] = (texts + [m.drafts[draft]]).filter { !$0.isEmpty }.joined(separator: "\n")
    }

    private func giveBack(_ target: String) {
        let waiting = later.filter { !$0.taken }
        let apart = missed.flatMap { $0.rows("parallel") }
        let left = waiting.map(\.text) + apart.map { $0.text("text") }
        later = []
        missed = []
        guard !left.isEmpty else { return }
        hold(waiting.flatMap(\.files) + apart.flatMap { $0.rows("files") })
        guard target == m.profile, !m.locked else {
            do { try Drafts.restore(target, draft, left.joined(separator: "\n")) } catch { m.fail("書きかけの文を残せませんでした") }
            return
        }
        putBack(left)
    }

    func sit() {
        guard !m.locked else { return }
        for mind in minds {
            if mind.has("provider") { seat.service(mind.text("provider")) }
            if mind.has("model") { seat.model(mind.text("model")) }
            if mind.has("effort") { seat.effort(mind.text("effort")) }
        }
        minds = []
    }

    private func settled(_ target: String) {
        if target == m.profile { sit() }
        if !fault.isEmpty || target != m.profile || m.locked { giveBack(target) } else if !missed.isEmpty { catchUp(); settled(target) } else if pending != nil { offer() } else if !edits.isEmpty { sendEdit() } else { sendNext() }
    }

    private func offer() {
        guard !offering, home == m.profile, !id.isEmpty, later.contains(where: { !$0.taken }) else { return }
        offering = true
        let target = m.profile
        Task {
            while target == m.profile, let next = later.first(where: { !$0.taken }) {
                do {
                    let said = try await m.send(native("steer", ["id": id, "bot": bot, "text": next.text, "mark": next.mark, "files": next.files, "routes": routes]), target)
                    guard said.flag("taken") else { break }
                    if said.flag("kept"), target == m.profile { try await read() }
                    moved(said)
                    if said.flag("routing") { route(next.mark, target) }
                    let hidden = said.flag("kept") || said["shown"] as? Bool == false
                    if hidden { later.removeAll { $0.mark == next.mark } }
                    if let at = later.firstIndex(where: { $0.mark == next.mark }) { later[at].taken = true }
                } catch {
                    guard target == m.profile, !m.locked, later.contains(where: { $0.mark == next.mark }) else { break }
                    later.removeAll { $0.mark == next.mark }
                    putBack([next.text])
                    hold(next.files)
                    fault = m.why(error)
                    break
                }
            }
            offering = false
            if !running { settled(target) }
        }
    }

    private func sendNext() {
        guard !offering else { return }
        later.removeAll(where: \.taken)
        guard !later.isEmpty else { return }
        let next = later.removeFirst()
        deliver(next.text, next.files)
    }

    func waiting(_ row: Record, _ act: String) {
        let ask: [String: Any?] = ["id": id, "at": row["at"], "text": row.text("text"), "mark": row.text("mark"), "act": act]
        m.run { [self] in moved(try await m.send(native("waiting", ask))) }
    }

    private var routes: Bool { !m.mirrored && thread == nil && served().config?.agent == false }

    private func route(_ mark: String, _ target: String) {
        Task {
            do { moved(try await m.send(native("route", ["id": id, "mark": mark, "values": try asking()]), target)) } catch {
                if !(error is CancellationError) { m.fail(m.why(error)) }
            }
        }
    }

    private func moved(_ news: Record) {
        guard home == m.profile else { return missed.append(news) }
        guard !m.mirrored else { return }
        for one in news.rows("parallel") {
            let branch = Branch(chat: id, at: one.int("at"))
            m.thread(self, branch.at, m.window).branches(one.text("text"), one.rows("files")) { [weak self] in
                if let self, id == branch.chat, !running { load() }
            }
        }
        for at in news["back"] as? [Int] ?? [] {
            m.talks.values.first { $0.thread == Branch(chat: id, at: at) }?.withdraw()
        }
        if !news.text("why").isEmpty { m.fail(news.text("why")) }
    }

    private func catchUp() {
        guard home == m.profile, !missed.isEmpty else { return }
        let news = missed
        missed = []
        news.forEach(moved)
    }

    private func branches(_ text: String, _ parts: [Record], _ done: @escaping () -> Void) {
        sent = text
        sentFiles = parts
        after = done
        start(files: parts, lost: { [self] in
            putBack([text])
            hold(parts)
        }) { text }
    }

    private func withdraw() {
        guard running else { return }
        job?.cancel()
        let chat = id
        Task { _ = try? await m.send(native("stop", ["id": chat])) }
        after = nil
        running = false
        sent = ""
        sentFiles = []
        writing = ""
        sit()
    }

    func deliver(_ text: String) {
        fresh = true
        let target = m.profile
        start(lost: { [self] in
            guard target == m.profile, !m.locked else {
                do { try Drafts.restore(target, Talk.draftKey(bot, ""), text) } catch { m.fail("書きかけの文を残せませんでした") }
                return
            }
            keepDraft(text)
        }) { text }
    }

    func keepDraft(_ text: String) {
        guard rescued == nil else { return }
        let key = Talk.draftKey(bot, "")
        let before = m.drafts[key]
        let after = [before, text].filter { !$0.isEmpty }.joined(separator: "\n")
        m.drafts[key] = after
        rescued = (before, after)
    }

    func dropDraft() {
        let key = Talk.draftKey(bot, "")
        if let rescued, m.drafts[key] == rescued.after { m.drafts[key] = rescued.before }
        rescued = nil
    }

    private func start(hears: Bool = false, edit: Rewrite? = nil, files: [Record] = [], lost: @escaping () -> Void = {}, _ message: @escaping () -> String) {
        let target = m.profile
        running = true
        since = Date()
        fault = ""
        output = ""
        made = []
        steps = []
        asks = nil
        reacted = []
        writing = ""
        rows = []
        job = Task {
            var done = false
            var watcher: Task<Void, Never>?
            defer {
                watcher?.cancel()
                m.remote.ease()
                if !Task.isCancelled {
                    steps = []
                    asks = nil
                    writing = ""
                    rows = []
                    sent = ""
                    sentFiles = []
                    reacted = []
                    running = false
                    settled(target)
                    after?()
                    after = nil
                }
            }
            do {
                try await read()
                sent = message()
                guard var original = form else { return }
                if hears { original = original.with(["hears": true]) }
                if let edit { original = original.with(["edit": json(["at": edit.at, "text": edit.text])]) }
                original = original.with(["files": files])
                let chat = id
                watcher = Task { await watch(chat) }
                try await ask(original, target)
                watcher?.cancel()
                done = true
                if let edit { edits.removeAll { $0.at == edit.at && $0.text == edit.text } }
                try Task.checkCancellation()
                guard target == m.profile else { return }
                routine = ""
                let typed = draft
                try await read()
                carry(typed)
                settlePick()
                sent = ""
                sentFiles = []
                reacted = []
                writing = ""
                rows = []
                if granted {
                    try await settle(true)
                    try await follow(target)
                }
                try await m.load()
            } catch {
                if error is CancellationError || Task.isCancelled { return }
                fault = m.why(error)
                if !done { lost() }
            }
        }
    }

    private func carry(_ from: String) {
        let links = m.drafts.about(from)
        guard draft != from, !m.drafts[from].isEmpty || !links.isEmpty, m.windows.contains(where: { m.talks["\($0.key).\(bot)"] === self }) else { return }
        let text = m.drafts[from]
        m.drafts[from] = ""
        m.drafts.hold(from, [])
        let own = about
        about = links
        hold(about: own)
        putBack([text])
    }

    private var granted: Bool {
        guard !m.mirrored, let asked = pending else { return false }
        return !asked.flag("confirm") || always.contains(asked.text("name")) || m.base.obj("jobs").flag("auto")
    }

    private func asking() throws -> [String: String] {
        if m.locked, let lent { return lent }
        let served = served()
        guard let config = served.config else { throw Failure("\(served.name) の接続を設定してください") }
        return fields(served, config)
    }

    private func ask(_ original: Record, _ target: String) async throws {
        var values = original.map("values")
        if !m.mirrored {
            values.merge(try asking()) { _, next in next }
            for name in ["tools", "expanded_read", "propose", "expanded_write", "gh", "include", "policy"] { values[name] = "true" }
            values["bots"] = line(m.ownChoices())
        }
        values["message"] = original.maybe("edit")?.text("text") ?? sent
        if m.mirrored || !pc.isEmpty { values["pcSecret"] = m.pcSecret() }
        _ = try await m.send(native("ask", ["original": original, "values": values]), target)
    }

    private func follow(_ target: String) async throws {
        while !m.mirrored {
            try Task.checkCancellation()
            guard target == m.profile, let original = form else { return }
            let chat = id
            let watcher = Task { await watch(chat) }
            defer { watcher.cancel() }
            try await ask(original.with(["follow": made]), target)
            watcher.cancel()
            try Task.checkCancellation()
            guard target == m.profile else { return }
            try await read()
            settlePick()
            steps = []
            asks = nil
            writing = ""
            rows = []
            guard granted else { return }
            try await settle(true)
        }
    }

    private func watch(_ chat: String) async {
        var after = 0
        while let news = try? await m.hear(linked("watch", ["chat": chat, "after": after])), !Task.isCancelled {
            after = news.int("revision")
            guard news.flag("running") else { continue }
            catchUp()
            rows = news.rows("rows")
            let shown = rows.map { $0.text("mark") }
            later.removeAll { shown.contains($0.mark) }
            steps = news.rows("steps")
            asks = news.maybe("asks")
            reacted = news.strings("reacted")
            writing = news.text("text")
            offer()
        }
    }

    func decide(_ answer: String) {
        guard let ask = asks?.int("id") else { return }
        asks = nil
        m.run { [self] in _ = try await m.send(linked("decide", ["chat": id, "ask": ask, "answer": answer])) }
    }

    func fields(_ served: Served, _ config: Connection) -> [String: String] {
        var made = ["endpoint": config.endpoint, "model": served.model, "token": config.plan ? "" : config.token, "effort": served.effort]
        made["provider"] = config.plan ? "chatgpt" : config.provider
        if config.agent { made["pcSecret"] = m.pcSecret() }
        if !pick.text("service").isEmpty || !pick.text("model").isEmpty { made["selectedModel"] = "true" }
        return made.merging((try? m.github.values()) ?? [:]) { _, next in next }
    }

    func stop() {
        guard running else { return }
        let asked = sent
        let parts = sentFiles
        let chat = id
        if !steps.isEmpty || !rows.isEmpty || m.mirrored {
            m.run { [self] in _ = try await m.send(native("stop", ["id": chat])) }
            return
        }
        job?.cancel()
        Task { _ = try? await m.send(native("stop", ["id": chat])) }
        running = false
        sent = ""
        sentFiles = []
        writing = ""
        if !edits.isEmpty { edits = []; load() }
        putBack([asked])
        hold(parts)
        sit()
        giveBack(m.profile)
    }

    func answer(_ approve: Bool, keep: Bool = false) {
        guard !running else { return }
        if keep, let name = pending?.text("name") { always.insert(name) }
        let target = m.profile
        running = true
        since = Date()
        fault = ""
        rows = []
        job = Task {
            defer {
                m.remote.ease()
                if !Task.isCancelled {
                    steps = []
                    asks = nil
                    writing = ""
                    rows = []
                    running = false
                    settled(target)
                }
            }
            do {
                try await settle(approve)
                try await follow(target)
                try await m.load()
            } catch {
                if error is CancellationError || Task.isCancelled { return }
                fault = m.why(error)
            }
        }
    }

    private var holder: Window? { m.windows.first { window in m.talks.contains { $0.value === self && $0.key.hasPrefix("\(window.key).") } } }

    private func settle(_ approve: Bool) async throws {
        if approve, !m.mirrored, !m.locked { lent = try? asking() }
        let github = try m.github.values()
        let done = try await m.send(native("review_proposal", ["id": id, "bot": bot, "expected": pending, "approve": approve, "values": github.merging(["id": id]) { _, next in next }]))
        output = done.text("output")
        made.append(output)
        try await read()
        if output.contains("\"ticket\""), let last = history.last(where: { $0.text("kind") == "tools" }) { opened.append(last.int("at")) }
        try await m.load()
        for next in done.rows("goes") {
            if next.text("go") == "mind" { minds.append(next) } else if let holder { m.wish(next, holder) }
        }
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

    func talk(_ bot: String, _ window: Window? = nil, chat: String = "", fresh: Bool = false) -> Talk {
        let own = self.bot(bot)?.selfID ?? bot
        let key = "\((window ?? self.window).key).\(own)"
        let kept = talks[key]
        if let kept, kept.running { return kept }
        let wanted = chat.isEmpty ? kept?.id ?? "" : chat
        let found = fresh || kept != nil && wanted.isEmpty ? nil : left(own, wanted)
        if let kept, found == nil { return kept }
        let made = found ?? Talk(self, own)
        talks[key] = made
        return made
    }

    private func left(_ bot: String, _ chat: String) -> Talk? {
        let open = windows.map { "\($0.key).\(bot)" }
        let found = talks.filter { $0.value.bot == bot && $0.value.thread == nil && $0.value.held && !open.contains($0.key) && (chat.isEmpty || $0.value.id == chat) }
        let at = found.first { $0.value.running }?.key ?? found.first?.key
        return at.flatMap { talks.removeValue(forKey: $0) }
    }

    func thread(_ talk: Talk, _ at: Int, _ window: Window) -> Talk {
        let of = Branch(chat: talk.id, at: at)
        let key = "\(window.key).\(talk.bot)/\(of.chat)/\(at)"
        if let kept = talks[key] { return kept }
        let made = talks.values.first { $0.thread == of && $0.running } ?? Talk(self, talk.bot, of)
        talks[key] = made
        return made
    }

    func setAside(_ bot: String) {
        let key = "\(window.key).\(self.bot(bot)?.selfID ?? bot)"
        guard let talk = talks[key], talk.running else { return }
        objectWillChange.send()
        talks[key] = nil
        talks["\(UUID().uuidString).\(talk.bot)"] = talk
    }

    func startChat(_ bot: String) {
        setAside(bot)
        talk(bot, fresh: true).open("")
    }

    func openChat(_ bot: String, _ id: String = "", _ workspace: String = "") {
        let own = bot.isEmpty ? base.text("mainBotId") : bot
        if !id.isEmpty, let now = talks["\(window.key).\(self.bot(own)?.selfID ?? own)"], now.id != id { setAside(own) }
        let talk = talk(own, chat: id)
        talk.page = ""
        if id.isEmpty || talk.id != id { talk.open(id, workspace) }
        window.go(Place("bot", own))
    }

    func runRoutine(_ bot: String, _ routine: String, _ workspace: String) {
        let own = self.bot(bot)?.selfID ?? bot
        setAside(own)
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
        talk(own).about = []
        carry(task.text("url"), own)
    }

    func carry(_ link: String, _ own: String) {
        let talk = self.talk(own)
        run { [self] in
            let said = try await read(screen("carried", ["text": link]))
            talk.hold(about: said.rows("about"))
        }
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

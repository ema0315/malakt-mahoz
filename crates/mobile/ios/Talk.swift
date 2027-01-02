import SwiftUI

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
    let of: Branch
    let text: String
}

struct Branch: Equatable {
    let chat: String
    let at: Int
    var seat = ""

    var key: String { "\(chat)/\(seat.isEmpty ? "\(at)" : seat)" }

    func same(_ other: Branch?) -> Bool {
        guard let other, chat == other.chat else { return false }
        return seat.isEmpty || other.seat.isEmpty ? at == other.at : seat == other.seat
    }
}

@MainActor final class LiveText: ObservableObject { @Published var text = "" }

@MainActor final class Talk: ObservableObject {
    private unowned let m: Mobile
    let bot: String
    private(set) var thread: Branch?
    @Published var branch: Branch?
    var busy: Bool { (steps + rows.flatMap { $0.rows("steps") }).contains { $0.text("s") == "running" } }
    @Published private(set) var id = ""
    @Published private(set) var form: Record? { didSet { edition += 1; history = form?.rows("rows") ?? [] } }
    private(set) var edition = 0
    private(set) var history: [Record] = []
    @Published var page = ""
    @Published private(set) var running = false { didSet { if running != oldValue { m.objectWillChange.send() } } }
    @Published private(set) var replied = false
    var working: Bool { running && !replied }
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
    @Published private(set) var steps: [Record] = []
    @Published private(set) var asks: Record? { didSet { if thread != nil { m.objectWillChange.send() } } }
    var asker: Talk? { asks != nil ? self : m.talks.values.first { $0.thread?.chat == id && !id.isEmpty && $0.asks != nil } }
    private(set) var failed = ""
    private var going = false
    @Published private(set) var rows: [Record] = []
    @Published private(set) var later: [Later] = []
    private var offering = false
    @Published var editing: Branch?
    private var edits: [Rewrite] = []
    @Published private(set) var reacted: [String] = []
    let live = LiveText()
    let foresight = Foresight()
    var writing: String {
        get { live.text }
        set { live.text = newValue }
    }
    @Published private(set) var doing = ""
    var about: [Record] {
        get { m.drafts.about(draft) }
        set { m.drafts.hold(draft, newValue) }
    }
    @Published var opened: [Int] = []
    @Published private(set) var pick: Record
    private var workspace = ""
    private(set) var routine = ""
    private var fresh = false
    var recall = ""
    private var turn = 0
    private var rescued: (before: String, after: String)?
    private var job: Task<Void, Never>?
    private var after: (() -> Void)?
    private var hearing: Task<Void, Never>?
    private(set) var insists = false
    private let home: String

    init(_ m: Mobile, _ bot: String, _ thread: Branch? = nil) {
        self.m = m
        self.thread = thread
        self.bot = bot
        home = m.profile
        pick = m.botPick(bot)
    }

    static func draftKey(_ bot: String, _ id: String) -> String { "chat:\(id.isEmpty ? bot : id)" }

    var held: Bool { running || !fault.isEmpty }
    var gone: Bool { form?.flag("gone") == true }
    func face(_ bot: Record) -> Record { gone ? form?.maybe("face") ?? bot : bot }
    var draft: String {
        if let thread { return "chat:\(thread.key)" }
        return Talk.draftKey(bot, form?.rows("history").isEmpty ?? true ? "" : id)
    }
    func of(_ row: Record) -> Branch { Branch(chat: id, at: row.int("at", -1), seat: row.text("seat")) }
    func branchAt(_ at: Int) -> Branch {
        let row = history.first { ["me", "bot"].contains($0.text("kind")) && $0.int("at", -1) == at }
        return row.map(of) ?? Branch(chat: id, at: at)
    }
    var stamp: String { form?.text("stamp") ?? "" }
    func unsaved(_ face: Record) -> [Record] {
        var rows: [Record] = []
        if !sent.isEmpty && !stamp.isEmpty { rows.append(json(["kind": "time", "text": stamp])) }
        if !sentFiles.isEmpty { rows.append(json(["kind": "files", "rows": sentFiles])) }
        if !sent.isEmpty {
            let chips = reacted.map { json(["emoji": $0, "who": face.text("name")]) }
            rows.append(json(["kind": "me", "text": sent, "mark": sent + reacted.joined(), "reactions": chips]))
        }
        return rows
    }
    var pc: String { form?.obj("values").text("pc") ?? "" }

    private var owns: Bool { !(form?.rows("history").isEmpty ?? true) }

    private func picked() -> Record {
        guard owns, let own = form?.maybe("ai") else { return m.botPick(bot) }
        return own
    }

    private var chosen: Record { served().kept ? pick : [:] }

    func choose(_ entries: [String: Any?]) {
        m.objectWillChange.send()
        let before = chosen
        insists = true
        pick = before.with(entries)
        let served = served()
        pick = pick.with(["service": served.id, "model": served.model, "effort": pick.text("effort")])
        if owns { form = form?.with(["ai": pick]) }
        m.choosePick(bot, id, pick)
        for talk in m.talks.values where talk !== self && talk.bot == bot && !talk.owns { talk.pick = pick }
    }

    func repick() {
        if form == nil { pick = picked() } else { load() }
    }

    private var minds: [Record] = []
    var waits: Bool { !minds.isEmpty }

    func ready() async throws {
        if form == nil && !running { try await read() }
    }

    private(set) lazy var usage = Usage(m, self)
    var seat: Seat { Seat(m: m, talk: self) }
    func served() -> Served { seat.served() }

    private func ask() -> Record {
        screen("talk", [
            "bot": bot, "id": id.isEmpty ? nil : id, "workspace": workspace.isEmpty ? nil : workspace, "routine": routine.isEmpty ? nil : routine,
            "thread": thread.map { json(["chat": $0.chat, "at": $0.at, "seat": $0.seat]) },
        ])
    }

    func open(_ chat: String, _ space: String = "") {
        guard !running else { return }
        turn += 1
        insists = false
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty
        fault = ""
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
            do {
                try await read()
                if form?.flag("live") == true { join() }
            } catch { if !(error is CancellationError) { fault = m.why(error) } }
        }
    }

    private func join() {
        guard !running, home == m.profile else { return }
        start(follow: true) { "" }
    }

    private func read() async throws {
        let turn = turn
        if id.isEmpty && !fresh && routine.isEmpty && thread == nil {
            let mine = try await m.read(screen("chats", ["q": ""])).rows("rows").filter { $0.obj("bot").selfID == bot }
            guard turn == self.turn else { return }
            id = (mine.first { $0.selfID == recall } ?? mine.first)?.selfID ?? ""
        }
        let next = try await m.read(ask())
        guard turn == self.turn else { return }
        let from = shelf
        let typed = draft
        if let old = thread {
            let now = next.obj("thread")
            thread = Branch(chat: old.chat, at: now.int("at", old.at), seat: old.seat.isEmpty ? now.text("seat") : old.seat)
            moveDraft(typed)
        } else {
            for row in next.rows("rows") where ["me", "bot"].contains(row.text("kind")) && !row.text("seat").isEmpty {
                let of = Branch(chat: next.selfID, at: row.int("at", -1), seat: row.text("seat"))
                m.drafts.move("chat:\(of.chat)/\(of.at)", "chat:\(of.key)")
            }
        }
        id = next.selfID
        if !(form.map { ($0 as NSDictionary).isEqual(to: next) } ?? false) { form = next }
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
        sent = ""
        sentFiles = []
        carryFiles(from)
    }

    private func moveDraft(_ from: String) { m.drafts.move(from, draft) }

    private func carryFiles(_ from: String) {
        guard shelf != from, let moved = shelves.removeValue(forKey: from) else { return }
        files = moved + files
    }

    func react(_ of: Branch, _ emoji: String) {
        guard m.writes else { return }
        let chat = id
        let target = m.profile
        flip(of, emoji)
        m.run { [self] in
            do {
                _ = try await m.send(native("react", ["id": chat, "bot": bot, "at": of.at, "seat": of.seat, "emoji": emoji]), target)
            } catch {
                if chat == id { flip(of, emoji) }
                throw error
            }
            guard chat == id, target == m.profile, !running else { return }
            try await read()
            hear()
        }
    }

    private func flip(_ of: Branch, _ emoji: String) {
        guard let form else { return }
        let name = m.bot(bot)?.text("name") ?? ""
        let rows = history.map { row -> Record in
            guard ["me", "bot"].contains(row.text("kind")), of.same(self.of(row)) else { return row }
            var chips = row.rows("reactions")
            if let found = chips.firstIndex(where: { $0.text("emoji") == emoji }) {
                let chip = chips[found]
                if chip.flag("mine") && !chip.flag("both") { chips.remove(at: found) } else {
                    let mine = !chip.flag("mine")
                    chips[found] = chip.with(["mine": mine, "both": mine, "who": mine ? tr("あなたと {name}", ["name": name]) : name])
                }
            } else {
                chips.append(json(["emoji": emoji, "mine": true, "both": false, "who": tr("あなた")]))
            }
            return row.with(["reactions": chips])
        }
        self.form = form.with(["rows": rows])
    }

    func rewrite(_ of: Branch, _ text: String) {
        editing = nil
        let said = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard m.writes, !said.isEmpty, let old = history.first(where: { $0.text("kind") == "me" && of.same(self.of($0)) }), old.text("text") != said else { return }
        edits.removeAll { $0.of.same(of) }
        edits.append(Rewrite(of: of, text: said))
        edits.forEach(rewritten)
        if !running { sendEdit() }
    }

    private func rewritten(_ edit: Rewrite) {
        guard let form else { return }
        let rows = history.map { row -> Record in
            guard row.text("kind") == "me", edit.of.same(of(row)) else { return row }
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
            guard !Task.isCancelled, chat == id, target == m.profile, !m.locked, !running, served().config != nil else { return }
            start(hears: true) { "" }
        }
    }

    func run(_ routine: String, _ workspace: String) {
        guard !running else { return }
        turn += 1
        id = ""
        self.workspace = workspace
        self.routine = routine
        insists = false
        pick = m.botPick(bot)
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
                holders.forEach { $0.fill(held.id, part) }
            } catch {
                holders.forEach { $0.fill(held.id, nil) }
                if !(error is CancellationError) { m.fail(m.why(error)) }
            }
        }
    }

    private var holders: [Talk] { [self] + m.talks.values.filter { $0 !== self } }

    private func fill(_ id: UUID, _ part: Record?) {
        for (name, all) in shelves {
            guard let at = all.firstIndex(where: { $0.id == id }) else { continue }
            if let part { shelves[name]?[at].part = part } else { shelves[name] = all.count == 1 ? nil : all.filter { $0.id != id } }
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

    func handFiles(_ next: Talk) {
        let held = files
        files = []
        next.files += held
    }

    private func hold(_ parts: [Record]) { files += parts.map { Carried(name: $0.text("name"), part: $0) } }

    func send(_ text: String) {
        guard files.allSatisfy({ $0.part != nil }) else { return }
        let parts = files.compactMap(\.part)
        files = []
        deliver(text, parts)
        m.tutorialSent()
    }

    func request(_ text: String) {
        let typed = m.drafts[draft]
        let held = about
        about = []
        deliver(text, [])
        m.drafts[draft] = typed
        about = held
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
        if running {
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
                do { try Drafts.restore(target, draft, message) } catch { m.fail(tr("書きかけの文を残せませんでした")) }
                return
            }
            hold(about: kept)
            putBack([text])
            hold(parts)
        }) { message }
    }

    func pick(_ option: String) {
        guard !running else { return }
        sent = option
        start { option }
    }

    func again() {
        guard !running, m.writes else { return }
        sent = ""
        start(again: true) { "" }
    }

    private func putBack(_ texts: [String]) {
        m.drafts[draft] = (texts + [m.drafts[draft]]).filter { !$0.isEmpty }.joined(separator: "\n")
    }

    private func giveBack(_ target: String) {
        let waiting = later.filter { !$0.taken }
        let left = waiting.map(\.text)
        later = []
        guard !left.isEmpty else { return }
        hold(waiting.flatMap(\.files))
        guard target == m.profile, !m.locked else {
            do { try Drafts.restore(target, draft, left.joined(separator: "\n")) } catch { m.fail(tr("書きかけの文を残せませんでした")) }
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
        if !fault.isEmpty || target != m.profile || m.locked { giveBack(target) } else if !edits.isEmpty { sendEdit() } else { sendNext() }
    }

    private func offer() {
        guard !offering, home == m.profile, !id.isEmpty, later.contains(where: { !$0.taken }) else { return }
        offering = true
        let target = m.profile
        Task {
            while target == m.profile, let next = later.first(where: { !$0.taken }) {
                do {
                    let said = try await m.send(native("steer", ["id": id, "text": next.text, "mark": next.mark, "files": next.files]), target)
                    guard said.flag("taken") else { break }
                    let hidden = said["shown"] as? Bool == false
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
        let ask: [String: Any?] = ["id": id, "at": row["at"], "text": row.text("text"), "mark": row.text("mark"), "act": act, "said": row.maybe("wait")?["said"]]
        m.run { [self] in _ = try await m.send(native("waiting", ask)) }
    }

    private func follow(_ apart: [Int]) {
        guard home == m.profile else { return }
        for at in apart {
            let branch = branchAt(at)
            let talk = m.thread(self, branch, m.window)
            guard !talk.running else { continue }
            talk.after = { [weak self] in
                if let self, id == branch.chat, !running { load() }
            }
            talk.join()
        }
    }

    func deliver(_ text: String) {
        fresh = true
        let target = m.profile
        start(lost: { [self] in
            guard target == m.profile, !m.locked else {
                do { try Drafts.restore(target, Talk.draftKey(bot, ""), text) } catch { m.fail(tr("書きかけの文を残せませんでした")) }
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

    private func start(hears: Bool = false, again: Bool = false, follow: Bool = false, edit: Rewrite? = nil, files: [Record] = [], lost: @escaping () -> Void = {}, _ message: @escaping () -> String) {
        let target = m.profile
        foresight.forget()
        running = true
        replied = false
        since = Date()
        fault = ""
        steps = []
        asks = nil
        reacted = []
        writing = ""
        doing = ""
        rows = []
        failed = ""
        going = false
        if #available(iOS 17.0, *), let who = m.bot(bot) { Live.shared.follow(self, face(who), fail: { self.m.fail($0) }) }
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
                    doing = ""
                    rows = []
                    sent = ""
                    sentFiles = []
                    reacted = []
                    running = false
                    replied = false
                    settled(target)
                    after?()
                    after = nil
                    if done && fault.isEmpty && !m.locked && form?.flag("live") == true { join() }
                }
            }
            do {
                try await read()
                sent = message()
                guard var original = form else { return }
                if hears { original = original.with(["hears": true]) }
                if again { original = original.with(["again": true]) }
                if follow { original = original.with(["follow": true]) }
                if let edit { original = original.with(["edit": json(["at": edit.of.at, "seat": edit.of.seat, "text": edit.text])]) }
                original = original.with(["files": files])
                let chat = id
                watcher = Task { await watch(chat) }
                let news = try await ask(original, target)
                watcher?.cancel()
                done = true
                failed = news.text("failed")
                if let edit { edits.removeAll { $0.of.same(edit.of) && $0.text == edit.text } }
                try Task.checkCancellation()
                guard target == m.profile else { return }
                routine = ""
                let typed = draft
                try await read()
                replied = true
                carry(typed)
                sent = ""
                sentFiles = []
                reacted = []
                writing = ""
                doing = ""
                rows = []
                try await m.load()
                took(news)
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

    private func asking() throws -> [String: String] {
        let served = served()
        guard let config = served.config else { throw Failure(tr("{name} の接続を設定してください", ["name": served.name])) }
        return fields(served, config)
    }

    private func ask(_ original: Record, _ target: String) async throws -> Record {
        var values = original.map("values")
        if !m.mirrored {
            values.merge(try asking()) { _, next in next }
            for name in ["include", "policy"] { values[name] = "true" }
            values["bots"] = line(m.ownChoices())
            values["openaiKey"] = m.openaiKey()
        }
        values["message"] = original.maybe("edit")?.text("text") ?? sent
        if m.mirrored || !pc.isEmpty { values["pcSecret"] = m.pcSecret() }
        let news = try await m.send(native("ask", ["original": original, "values": values]), target)
        if !m.mirrored, let account = news["github"] as? Record { try m.github.keep(account, target) }
        return news
    }

    private func watch(_ chat: String) async {
        var after = 0
        while let news = try? await m.hear(linked("watch", ["chat": chat, "after": after])), !Task.isCancelled {
            after = news.int("revision")
            guard news.flag("running") else { continue }
            going = true
            let started = news.int("since")
            if started > 0 { since = Date(timeIntervalSince1970: Double(started) / 1000) }
            follow(news["apart"] as? [Int] ?? [])
            rows = news.rows("rows")
            let shown = rows.map { $0.text("mark") }
            later.removeAll { shown.contains($0.mark) }
            steps = news.rows("steps")
            asks = news.maybe("asks")
            reacted = news.strings("reacted")
            writing = news.text("text")
            doing = news.text("doing")
            if home == m.profile { await show(news.rows("goes")) }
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
        if !chosen.text("service").isEmpty || !chosen.text("model").isEmpty { made["selectedModel"] = "true" }
        return made.merging((try? m.github.values()) ?? [:]) { _, next in next }
    }

    func stop() {
        guard running else { return }
        let asked = sent
        let parts = sentFiles
        let chat = id
        if m.mirrored || !steps.isEmpty || !rows.isEmpty || going && routine.isEmpty {
            m.run { [self] in _ = try await m.send(native("stop", ["id": chat])) }
            return
        }
        job?.cancel()
        Task { _ = try? await m.send(native("stop", ["id": chat])) }
        running = false
        sent = ""
        sentFiles = []
        writing = ""
        doing = ""
        if !edits.isEmpty { edits = []; load() }
        putBack([asked])
        hold(parts)
        sit()
        giveBack(m.profile)
    }

    private var holder: Window? { m.windows.first { window in m.talks.contains { $0.value === self && $0.key.hasPrefix("\(window.key).") } } }

    private func show(_ goes: [Record]) async {
        guard goes.contains(where: { $0.int("n") > m.shownMoves[id] ?? 0 }) else { return }
        try? await m.load()
        if home == m.profile, !Task.isCancelled { move(goes) }
    }

    private func move(_ goes: [Record]) {
        for next in goes {
            let turn = next.int("n")
            if turn > 0 {
                guard turn > m.shownMoves[id] ?? 0 else { continue }
                m.shownMoves[id] = turn
            }
            if next.text("go") == "mind" { minds.append(next) } else if let holder { m.wish(next, holder) }
        }
    }

    private func took(_ news: Record) {
        move(news.rows("goes"))
        for job in news.rows("jobs") { m.arrange(job.selfID, comment: job.flag("comment")) }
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
        if found == nil && !fresh { made.recall = (window ?? self.window).chats[own] ?? "" }
        talks[key] = made
        return made
    }

    private func left(_ bot: String, _ chat: String) -> Talk? {
        let open = windows.map { "\($0.key).\(bot)" }
        let found = talks.filter { $0.value.bot == bot && $0.value.thread == nil && $0.value.held && !open.contains($0.key) && (chat.isEmpty || $0.value.id == chat) }
        let at = found.first { $0.value.running }?.key ?? found.first?.key
        return at.flatMap { talks.removeValue(forKey: $0) }
    }

    func thread(_ talk: Talk, _ of: Branch, _ window: Window) -> Talk {
        let room = "\(window.key).\(talk.bot)/"
        if let kept = talks.first(where: { $0.key.hasPrefix(room) && of.same($0.value.thread) }) { return kept.value }
        let key = room + of.key
        let made = talks.values.first { of.same($0.thread) && $0.running } ?? Talk(self, talk.bot, of)
        talks[key] = made
        return made
    }

    func setAside(_ bot: String, _ window: Window? = nil) {
        let key = "\((window ?? self.window).key).\(self.bot(bot)?.selfID ?? bot)"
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

    func chooseBot(_ talk: Talk, _ bot: String) {
        let chat = talk.thread?.chat ?? talk.id
        run { [self] in
            _ = try await send(native("choose_bot", ["id": chat, "bot": bot]))
            let left = talks.filter { $0.value.thread == nil && $0.value.id == chat && $0.value.bot != bot }
            talks.values.filter { old in (old.id == chat || old.thread?.chat == chat) && !left.values.contains { $0 === old } }.forEach { $0.load() }
            let seated = Dictionary(grouping: left) { row in (windows.first { row.key.hasPrefix("\($0.key).") } ?? window).key }
            for one in [window] + windows.filter({ $0 !== window }) {
                guard let olds = seated[one.key]?.map(\.value) else { continue }
                let shown = one === window || one.place.kind == "bot" && olds.contains { $0.bot == self.bot(one.place.id)?.selfID ?? one.place.id }
                if let now = talks["\(one.key).\(bot)"], now.id != chat {
                    guard shown else {
                        let next = talks.values.first { $0.thread == nil && $0.id == chat && $0.bot == bot }
                        for old in olds {
                            if let next { old.handFiles(next) }
                            old.open("")
                        }
                        continue
                    }
                    setAside(bot, one)
                }
                let next = self.talk(bot, one, chat: chat)
                if next.id != chat { next.open(chat) }
                for old in olds {
                    old.handFiles(next)
                    old.open("")
                }
                if shown {
                    next.page = ""
                    one.go(Place("bot", bot))
                }
            }
            try await load()
        }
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

    func askBot(_ text: String) {
        let own = base.text("mainBotId")
        layers.clear()
        openChat(own)
        talk(own).request(text)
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
        layers.confirm(tr("会話を消す"), tr("「{title}」を消します。元に戻せません。", ["title": row.text("title")]), tr("消す", of: "chat")) { [self] in
            run { [self] in
                let id = row.selfID
                _ = try await send(native("delete_chat", ["id": id, "bot": row.obj("bot").selfID, "updated": row["updated"]]))
                for talk in talks.values where talk.id == id { talk.open("") }
                try await load()
            }
        }
    }
}

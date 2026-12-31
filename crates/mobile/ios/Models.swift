import SwiftUI

struct Badged {
    let icon: String
    let name: String
    let tint: String

    init?(_ row: Record) {
        guard !row.text("mark").isEmpty else { return nil }
        icon = row.text("mark")
        name = row.text("badge")
        tint = row.text("tint")
    }
}

struct Served {
    let row: Record
    let own: Connection
    let ready: Bool
    let model: String
    let effort: String
    var kept = true

    var id: String { row.selfID }
    var kind: String { row.text("kind") }
    var name: String { own.called ?? row.text("name") }
    var mark: Badged? { Badged(row) }
    var spoken: String { [name, row.text("badge")].filter { !$0.isEmpty }.joined(separator: " ") }
    var config: Connection? { ready ? own : nil }
}

struct Listed {
    var rows: [Record] = []
    var depths: [String: [Record]] = [:]
    var knobs: [String: [Record]] = [:]
    var asked: Set<String> = []
    var next: Connection?
    var busy = false
    var fault = ""
    var current = ""

    mutating func take(_ reply: Record) {
        rows = reply.rows("rows")
        depths = reply.obj("depths").compactMapValues { $0 as? [Record] }
        knobs = reply.obj("knobs").compactMapValues { $0 as? [Record] }
        current = reply.text("current")
    }
}

struct Mindset {
    var said: Record = [:]
    var fault = ""
    var busy = false
    var turn = 0
}

private let ON_PC = "pc:"

extension View {
    func knowsMind(_ m: Mobile, _ key: String, when on: Bool = true) -> some View { task(id: "\(key).\(m.stamp)") { if on { m.askMind(key) } } }
}

extension Mobile {
    func mindKey(_ bot: String = "", _ chat: String = "") -> String { "\(bot)/\(chat)" }

    func askMind(_ key: String, _ entries: [String: Any?] = [:], then: (@MainActor () -> Void)? = nil) {
        guard mirrored else { return }
        let parts = key.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let ask = native("mind", entries).with(["bot": parts.first ?? "", "chat": parts.last ?? ""])
        let lists = entries["models"] != nil
        let chooses = !lists && !entries.isEmpty
        var mind = minds[key] ?? Mindset()
        if lists && mind.busy { return }
        if chooses { mind.turn += 1 }
        mind.busy = lists
        minds[key] = mind
        let turn = mind.turn
        let target = profile
        Task {
            do {
                let said = try await lists ? hear(ask) : send(ask, target)
                guard target == profile, minds[key]?.turn == turn else { return }
                let first = minds[key]?.said.isEmpty ?? true
                minds[key]?.said = said
                if lists || chooses || first { minds[key]?.fault = said.text("fault") }
                if lists { minds[key]?.busy = false }
                if chooses && entries["service"] != nil { askMind(key, ["models": true]) }
                then?()
            } catch {
                guard target == profile, minds[key]?.turn == turn, !(error is CancellationError) else { return }
                if lists { minds[key]?.busy = false }
                if chooses { fail(error) } else if !(error is Away) { minds[key]?.fault = error.localizedDescription }
            }
        }
    }

    func askMinds() {
        for (key, mind) in minds where !mind.busy { askMind(key) }
    }

    private func mind(_ config: Connection) -> Mindset? {
        guard config.endpoint.hasPrefix(ON_PC) else { return nil }
        return minds[String(config.endpoint.dropFirst(ON_PC.count))] ?? Mindset()
    }

    fileprivate func servedByPc(_ key: String) -> Served {
        let mind = minds[key] ?? Mindset()
        let known = !mind.said.isEmpty
        let row = known ? mind.said.obj("service") : ["id": "", "kind": "pc", "name": mind.fault.isEmpty ? tr("読み込み中") : tr("読めません")]
        let own = Connection(ON_PC + key, mind.said.text("model"), provider: row.selfID)
        return Served(row: row, own: own, ready: known, model: own.model, effort: mind.said.text("effort"))
    }

    func services() -> [Record] {
        guard mirrored else { return base.rows("services") }
        let root = minds[mindKey()].flatMap { $0.said.isEmpty ? nil : $0 }
        return (root ?? minds.values.first { !$0.said.isEmpty })?.said.rows("services") ?? []
    }

    private var agentPlace: String { "\(profile).\(base.text("agentAt"))" }

    func findAgents() async {
        let at = agentPlace
        guard !mirrored, base.text("agentAt") != "/",
              let said = try? await send(native("agents_here", ["values": ["pcSecret": pcSecret()] as Record])) else { return }
        let agents = said.strings("agents")
        if agentsHere[at] != agents { agentsHere[at] = agents }
    }

    func shelfAsk() -> Record {
        let asked = services().map { row -> Record in
            let shown: Record = ["id": row.selfID, "group": row.text("group")]
            return shown.with(mirrored ? ["unset": row.flag("unset"), "agent": row.flag("agent")] : ["link": connection(row).link(row.text("kind"))])
        }
        var ask: Record = ["judge": "shelf", "services": asked, "signed": ((try? connections.plan(profile)) ?? nil) != nil]
        let agents: [String]? = base.text("agentAt") == "/" ? [] : agentsHere[agentPlace]
        if let agents { ask["agents"] = agents }
        return ask
    }

    func shelve(_ ask: Record) async -> [Record]? {
        let key = line(ask)
        if shelf.ask == key { return shelf.groups }
        guard let groups = try? await Rust.later("", ask).rows("groups") else { return nil }
        shelf = (key, groups)
        return groups
    }

    private func shelfNow() -> [Record] {
        let ask = shelfAsk(), key = line(ask)
        if shelf.ask == key { return shelf.groups }
        guard let groups = try? Rust.call("", ask).rows("groups") else { return [] }
        shelf = (key, groups)
        return groups
    }

    func shelved(_ rows: [Record], _ groups: [Record]? = nil) -> [Family] {
        (groups ?? shelfNow()).compactMap { group in
            let found = group.strings("ids").compactMap { id in rows.first { $0.selfID == id } }
            return found.isEmpty ? nil : Family(id: group.text("name"), rows: found, unset: group.flag("unset"))
        }
    }

    func unset(_ id: String) -> Bool { shelfNow().contains { $0.strings("bare").contains(id) } }

    func setUp(_ id: String) {
        fitting = id
        let title = services().first { $0.selfID == id }.map(called) ?? tr("サービス")
        layers.dialog(title) { [self] _ in ServiceSetup(m: self, id: id) }
    }

    func fitKey(_ id: String) -> String { mindKey("", "fit:\(id)") }

    func choose(_ id: String, _ seat: Seat) {
        let bare = id != "add" && unset(id)
        unchosen = bare ? (id, seat) : nil
        if seat.isRoot {
            fitting = bare ? id : ""
            if !bare { Seat(m: self).service(id) }
        } else if bare { setUp(id) } else { seat.service(id) }
    }

    func chooseSetUp() {
        guard let (id, seat) = unchosen else { return }
        unchosen = nil
        if !unset(id) { seat.service(id) }
    }

    func connection(_ row: Record) -> Connection {
        let id = row.selfID
        let saved = unsaved["\(id).\(profile)"] ?? (try? connections.option(profile, id, services())) ?? nil
        return modelled(id, saved ?? Connection.make(row))
    }

    private func modelled(_ id: String, _ config: Connection) -> Connection {
        let model = mirrored ? "" : base.obj("seats").obj("models").text(id)
        var own = config
        if !model.isEmpty { own.model = model }
        return own
    }

    var standard: String {
        let seats = base.obj("seats")
        if seats.flag("settled") { return seats.text("standard") }
        let saved = (try? connections.read(profile)) ?? nil
        return saved?.selection(services()) ?? ""
    }

    func standing() throws -> Connection? {
        let id = standard
        guard !id.isEmpty, let saved = try connections.option(profile, id, services()) else { return nil }
        return modelled(id, saved)
    }

    func stand(_ next: Connection?) throws {
        try connections.choose(profile, services(), next)
        let id = next?.selection(services()) ?? ""
        remember(id, next.map { [id: $0.model] } ?? [:])
    }

    private func remember(_ service: String?, _ models: [String: String]) {
        guard !mirrored else { return }
        let seats = base.obj("seats")
        let kept = seats.obj("models")
        let same = models.allSatisfy { kept.text($0.key) == $0.value } && (service == nil || seats.flag("settled") && service == seats.text("standard"))
        guard !same else { return }
        var next = seats.with(["models": kept.merged(models)])
        if let service { next = next.with(["standard": service, "settled": true]) }
        changeSeats(seatAsk(["standing": json(["service": service, "models": models])]), next)
    }

    func called(_ row: Record) -> String {
        (row.text("kind") == "custom" ? connection(row).called : nil) ?? row.text("name")
    }

    private func judge(_ row: Record, _ config: Connection) -> Record {
        let signed = ((try? connections.plan(profile)) ?? nil) != nil
        let key = [row.text("kind"), config.endpoint, config.model, config.provider ?? "-", "\(!config.token.isEmpty)", "\(signed)"].joined(separator: "\n")
        if let kept = verdicts[key] { return kept }
        let said = (try? Rust.call("", ["judge": "link", "link": config.link(row.text("kind")), "signed": signed])) ?? [:]
        verdicts[key] = said
        return said
    }

    func ready(_ row: Record, _ config: Connection) -> Bool { judge(row, config).flag("ready") }

    fileprivate func placed(_ pick: Record, _ insists: Bool) -> Served {
        let key = [pick.text("service"), pick.text("model"), pick.text("effort"), "\(insists)"].joined(separator: "\n")
        if let kept = places[key] { return kept }
        let services = services()
        var sure = true
        var signed = false
        do {
            signed = try connections.plan(profile) != nil
            for row in services { _ = try connections.option(profile, row.selfID, services) }
        } catch { sure = false }
        var links: [String: Connection] = [:]
        let rows = services.map { row -> Record in
            let own = connection(row)
            links[row.selfID] = own
            return [
                "id": row.selfID, "effort": row.flag("effort"), "free": row.flag("free"), "depths": row.rows("depths").map(\.selfID),
                "told": (listed(own)?.depths ?? [:]).mapValues { $0.map(\.selfID) }, "link": own.link(row.text("kind")),
            ]
        }
        let seats = base.obj("seats")
        let wish: Record = [
            "service": pick.text("service"), "model": pick.text("model"), "effort": pick.text("effort"), "insists": insists,
            "wanted": wanted, "standard": standard, "efforts": seats.obj("efforts"), "earlier": seats.text("earlier"),
        ]
        let said = (try? Rust.call("", ["judge": "seat", "services": rows, "signed": signed, "wish": wish])) ?? [:]
        let row = services.first { $0.selfID == said.text("service") } ?? [:]
        let own = links[row.selfID] ?? Connection.make(row)
        let served = Served(row: row, own: own, ready: said.flag("ready"), model: said.text("model"), effort: said.text("effort"), kept: said.flag("kept"))
        if sure { places[key] = served }
        return served
    }

    private func listKey(_ config: Connection) -> String { "\(profile).\(config.selection(services())).\(config.agent ? base.text("agentAt") : config.endpoint)" }

    func listed(_ config: Connection) -> Listed? {
        guard let mind = mind(config) else { return lists[listKey(config)] }
        return Listed(rows: mind.said.rows("models"), busy: mind.busy, fault: mind.fault)
    }

    func seated(_ row: Record, _ served: Served) -> Record? {
        guard row.flag("seated") else { return row }
        if let rows = mind(served.own)?.said.maybe("rows") { return rows.maybe(row.selfID) }
        return row.flag("away") ? nil : row
    }

    func told(_ config: Connection) -> [(String, String)]? {
        mind(config).map { $0.said.rows("efforts").map { ($0.selfID, $0.text("name")) } }
    }

    func knobs(_ served: Served) -> [Record] {
        if let mind = mind(served.own) { return mind.said.rows("controls") }
        return listed(served.own)?.knobs[served.model] ?? []
    }

    private func choice(_ knob: Record, _ value: String) -> Record? { knob.rows("choices").first { $0.selfID == value } }

    func tuned(_ served: Served) -> String? {
        let depths = depths(served), knobs = knobs(served)
        if depths.isEmpty && knobs.isEmpty { return nil }
        var parts = depths.isEmpty ? [] : [depths.first { $0.0 == served.effort }?.1 ?? tr("標準")]
        for knob in knobs {
            let chosen = choice(knob, knob.text("value"))
            let turned = !(knob["usual"] is String) || knob.text("usual") != knob.text("value")
            if knob.flag("switch") ? chosen?.flag("on") == true : turned { parts.append(chosen?.text("name") ?? "") }
        }
        parts.removeAll { $0.isEmpty }
        return parts.isEmpty ? tr("標準") : parts.joined(separator: "　")
    }

    func tunedTip(_ served: Served) -> String { knobs(served).isEmpty ? tr("考える深さ") : tr("モデルの設定") }

    func tuning(_ served: Served, _ seat: Seat) -> [Choice] {
        let depths = depths(served), knobs = knobs(served)
        var items: [Choice] = []
        if !depths.isEmpty && !knobs.isEmpty { items.append(Choice(tr("考える深さ"), kind: "heading")) }
        for row in depths { items.append(Choice(row.1, "", row.0 == served.effort) { seat.effort(row.0) }) }
        for knob in knobs where !knob.flag("switch") {
            if !items.isEmpty { items.append(Choice(kind: "line")) }
            items.append(Choice(knob.text("name"), kind: "heading"))
            for row in knob.rows("choices") {
                items.append(Choice(row.text("name"), "", row.selfID == knob.text("value")) { seat.param(knob.selfID, row.selfID) })
            }
        }
        let switches = knobs.filter { $0.flag("switch") }
        if !switches.isEmpty && !items.isEmpty { items.append(Choice(kind: "line")) }
        for knob in switches {
            let now = knob.text("value")
            guard let other = knob.rows("choices").first(where: { $0.selfID != now }) else { continue }
            items.append(Choice(knob.text("name"), "", choice(knob, now)?.flag("on") == true) { seat.param(knob.selfID, other.selfID) })
        }
        return items
    }

    func tune(_ served: Served, _ id: String, _ value: String) {
        let key = listKey(served.own)
        run { [self] in
            _ = try await send(native("model_param", ["provider": served.id, "model": served.model, "id": id, "value": value]))
            guard let rows = lists[key]?.knobs[served.model] else { return }
            lists[key]?.knobs[served.model] = rows.map { $0.selfID == id ? $0.with(["value": value]) : $0 }
        }
    }

    func models(_ config: Connection) -> [Record] {
        let row = services().first { $0.selfID == config.selection(services()) }
        let fetched = listed(config)?.rows ?? []
        return fetched.isEmpty ? row?.rows("models") ?? [] : fetched
    }

    func modelName(_ config: Connection, _ model: String) -> String {
        if let mind = mind(config), model == mind.said.text("model") {
            return mind.said.isEmpty ? mind.fault.isEmpty ? tr("読み込み中") : tr("読めません") : mind.said.text("modelName")
        }
        switch model {
        case "": return tr("未選択")
        case "default":
            let current = listed(config)?.current ?? ""
            return current.isEmpty || current == "default" ? tr("標準のモデル") : modelName(config, current)
        default: return models(config).first { $0.selfID == model }?.text("name") ?? model
        }
    }

    private func lists(_ row: Record, _ config: Connection) -> Bool { judge(row, config).flag("lists") }

    func lists(_ config: Connection) -> Bool {
        if mind(config) != nil { return true }
        let id = config.selection(services())
        return services().first { $0.selfID == id }.map { lists($0, config) } ?? false
    }

    func listModels(_ config: Connection, again: Bool = false) {
        if mind(config) != nil { return askMind(String(config.endpoint.dropFirst(ON_PC.count)), ["models": true, "again": again]) }
        let id = config.selection(services())
        guard let row = services().first(where: { $0.selfID == id }) else { return }
        let key = listKey(config)
        var list = lists[key] ?? Listed()
        let agent = row.text("kind") == "agent"
        let known = agent ? list.asked.contains(config.model) : !list.rows.isEmpty || !list.fault.isEmpty
        guard lists(row, config), again || !known else { return }
        guard !list.busy else {
            if agent { lists[key]?.next = config }
            return
        }
        let target = profile
        list.asked.insert(config.model)
        list.busy = true
        list.fault = ""
        lists[key] = list
        Task { [list] in
            var next = await fetched(row, config, list, target, again)
            let later = lists[key]?.next
            next.next = nil
            lists[key] = next
            if let later { listModels(later) }
            guard let first = next.rows.first, config.model.isEmpty, target == profile, connection(row).model.isEmpty else { return }
            var chosen = connection(row)
            chosen.model = first.selfID
            keep(row, chosen)
        }
    }

    private func fetched(_ row: Record, _ config: Connection, _ list: Listed, _ target: String, _ again: Bool) async -> Listed {
        var next = list
        next.busy = false
        do {
            let values = config.json.with(["provider": row.selfID])
            if row.text("kind") == "agent" {
                let reply = try await send(native("acp", ["values": values.with(["pcSecret": pcSecret(), "fresh": "\(again)"])]), target)
                next.take(reply)
            } else { next.take(try await send(native("models", ["values": values]), target)) }
        } catch {
            next.fault = error.localizedDescription
            next.asked.remove(config.model)
        }
        return next
    }

    func keep(_ row: Record, _ next: Connection) {
        attempt {
            let id = row.selfID
            let key = "\(id).\(profile)"
            if !ready(row, next) {
                unsaved[key] = next
                if !next.model.isEmpty { remember(nil, [id: next.model]) }
                listModels(next)
                let saved = try connections.option(profile, id, services())
                if !next.token.isEmpty || saved.map({ !ready(row, $0) }) ?? false { try connections.hold(profile, id, services(), next) }
                return
            }
            if standard.isEmpty && fitting != id || wanted == id || standard == id {
                try stand(next)
                wanted = ""
            } else {
                try connections.write("option.\(id).\(profile)", next)
                remember(nil, [id: next.model])
            }
            unsaved[key] = nil
            listModels(next)
        }
    }

    func forget(_ row: Record) {
        attempt {
            let id = row.selfID
            let stood = standard == id
            try connections.write("option.\(id).\(profile)", nil)
            if let current = try? connections.read(profile), current.selection(services()) == id { try connections.write(profile, nil) }
            remember(stood ? "" : nil, [id: ""])
            unsaved["\(id).\(profile)"] = nil
        }
    }

    func dropKey(_ served: Served) {
        var bare = served.own
        bare.token = ""
        guard served.kind == "api" else { return keep(served.row, bare) }
        attempt {
            if let current = try? connections.read(profile), current.selection(services()) == served.id { try connections.write(profile, bare, unfinished: true) }
            try connections.write("option.\(served.id).\(profile)", bare, unfinished: true)
            unsaved["\(served.id).\(profile)"] = nil
        }
    }

    func botPick(_ bot: String) -> Record { base.obj("seats").obj("bots").obj(bot) }

    func seatAsk(_ entries: [String: Any?] = [:]) -> Record {
        let standard = Seat(m: self).served()
        let known: [Record] = services().map { ["service": $0.selfID, "model": connection($0).model] }
        return native("seat", ["standard": standard.ready ? standard.id : "", "service": standard.id, "known": known]).with(entries)
    }

    func choosePick(_ bot: String, _ chat: String, _ pick: Record) {
        let ask = seatAsk(["chosen": pick.with(["bot": bot, "chat": chat])])
        let seats = base.obj("seats")
        changeSeats(ask, seats.with(["bots": seats.obj("bots").with([bot: pick])]))
    }

    private func changeSeats(_ ask: Record, _ next: Record) {
        picks += 1
        keepSeats(next)
        let target = profile
        let before = picking
        picking = run { [self] in
            await before?.value
            do {
                let seats = try await send(ask, target)
                if target == profile { keepSeats(seats) }
            } catch {
                if target == profile { try? await load(afterPicks: false) }
                throw error
            }
        }
    }

    func seatsMoved(_ target: String) async -> Record? {
        guard !mirrored else { return nil }
        let head = "talk.\(target)."
        var picks: Record = [:]
        for (name, saved) in prefs.dictionaryRepresentation() where name.hasPrefix(head) {
            if let text = saved as? String, let pick = try? parsed(text) { picks[String(name.dropFirst(head.count))] = pick.compactMapValues { $0 as? String } }
        }
        let stood = unsettled()
        guard !picks.isEmpty || stood != nil || base.obj("seats").flag("moves") && Seat(m: self).served().ready else { return nil }
        guard let seats = try? await send(seatAsk(["picks": picks, "standing": stood]), target) else { return nil }
        for name in picks.keys { prefs.removeObject(forKey: head + name) }
        return seats
    }

    private func unsettled() -> Record? {
        guard !base.obj("seats").flag("settled") else { return nil }
        do { _ = try connections.read(profile) } catch { return nil }
        var models: Record = [:]
        for row in services() {
            let saved = (try? connections.option(profile, row.selfID, services())) ?? nil
            if let saved { models[row.selfID] = saved.model }
        }
        return ["service": standard, "models": models, "moved": true]
    }

    func usable(_ config: Connection) -> Bool {
        services().first { $0.selfID == config.selection(services()) }.map { ready($0, config) } ?? true
    }

    func openaiKey() -> String { ((try? connections.option(profile, "openai", services())) ?? nil)?.token ?? "" }

    func ownChoices() -> Record {
        var own: Record = [:]
        for bot in shell.rows("bots") {
            let talk = Talk(self, bot.selfID)
            let served = talk.served()
            if let config = served.config { own[bot.selfID] = talk.fields(served, config) }
        }
        return own
    }
}

@MainActor struct Seat {
    let m: Mobile
    var talk: Talk? = nil
    var mind: String? = nil
    var fit = ""

    private var fits: Bool { !fit.isEmpty && m.services().contains { $0.selfID == fit } }

    var isRoot: Bool { talk == nil && mind == nil }

    private var place: String { fits ? m.fitKey(fit) : mind ?? talk.map { m.mindKey($0.bot, $0.id) } ?? m.mindKey() }

    func served() -> Served {
        if m.mirrored { return m.servedByPc(place) }
        return fits ? m.placed(["service": fit], true) : m.placed(talk?.pick ?? [:], talk?.insists ?? false)
    }

    func service(_ id: String) {
        if m.mirrored { return m.askMind(place, ["service": id]) }
        guard let row = m.services().first(where: { $0.selfID == id }) else { return }
        if let talk { talk.choose(["service": id, "model": nil, "effort": nil]) }
        else {
            m.wanted = id
            m.keep(row, m.connection(row))
        }
        m.listModels(m.connection(row))
    }

    func model(_ id: String, then: (@MainActor () -> Void)? = nil) {
        if m.mirrored { return m.askMind(place, ["model": id], then: then) }
        defer { then?() }
        let served = served()
        if let talk { talk.choose(["model": id, "effort": nil]) }
        if talk == nil || served.own.model.isEmpty {
            var next = served.own
            next.model = id
            m.keep(served.row, next)
        } else if served.own.agent {
            var next = served.own
            next.model = id
            m.listModels(next)
        }
    }

    func effort(_ id: String) {
        if m.mirrored { return m.askMind(place, ["effort": id]) }
        if let talk { talk.choose(["effort": id]) }
        else {
            let served = served()
            m.run { [m] in
                _ = try await m.send(m.seatAsk(["picked": json(["service": served.id, "model": served.model, "effort": id])]))
                try await m.load()
            }
        }
    }

    func param(_ id: String, _ value: String) {
        if m.mirrored { return m.askMind(place, ["param": ["id": id, "value": value]]) }
        m.tune(served(), id, value)
    }
}

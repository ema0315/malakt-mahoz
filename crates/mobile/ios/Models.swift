import Foundation

private let FIRST = "claude"
let agents: Set<String> = ["agent", "acp", "wss"]

struct Served {
    let row: Record
    let own: Connection
    let ready: Bool
    let model: String
    let effort: String

    var id: String { row.selfID }
    var kind: String { row.text("kind") }
    var name: String { own.called ?? row.text("name") }
    var config: Connection? { ready ? own : nil }
}

struct Listed {
    var rows: [Record] = []
    var efforts: [String] = []
    var busy = false
    var fault = ""
    var current = ""
    var usage = ""
}

extension Mobile {
    func services() -> [Record] { base.rows("services") }

    func connection(_ row: Record) -> Connection {
        let id = row.selfID
        if let kept = unsaved["\(id).\(profile)"] { return kept }
        if let saved = try? connections.option(profile, id, services()) { return saved }
        return Connection.make(row)
    }

    func called(_ row: Record) -> String {
        (row.text("kind") == "custom" ? connection(row).called : nil) ?? row.text("name")
    }

    func ready(_ row: Record, _ config: Connection) -> Bool {
        do {
            try config.validate()
            switch row.text("kind") {
            case "plan": return try connections.read("plan.\(profile)") != nil
            case "api": return !config.token.isEmpty
            default: return true
            }
        } catch { return false }
    }

    private func listKey(_ config: Connection) -> String { "\(profile).\(config.selection(services())).\(config.endpoint)" }

    func listed(_ config: Connection) -> Listed? { lists[listKey(config)] }

    func models(_ config: Connection) -> [Record] {
        let row = services().first { $0.selfID == config.selection(services()) }
        let fetched = listed(config)?.rows ?? []
        return fetched.isEmpty ? row?.rows("models") ?? [] : fetched
    }

    func modelName(_ config: Connection, _ model: String) -> String {
        switch model {
        case "": return "未選択"
        case "default":
            let current = listed(config)?.current ?? ""
            return current.isEmpty || current == "default" ? "標準のモデル" : current
        default: return models(config).first { $0.selfID == model }?.text("name") ?? model
        }
    }

    func listModels(_ config: Connection, again: Bool = false) {
        let id = config.selection(services())
        guard let row = services().first(where: { $0.selfID == id }) else { return }
        let open: Bool
        switch row.text("kind") {
        case "plan": open = ((try? connections.read("plan.\(profile)")) ?? nil) != nil
        case "api": open = !config.token.isEmpty
        case "local", "custom": open = config.endpoint.hasPrefix("https://")
        default: open = ready(row, config)
        }
        let key = listKey(config)
        let list = lists[key] ?? Listed()
        guard open, !list.busy, again || (list.rows.isEmpty && list.fault.isEmpty) else { return }
        let target = profile
        lists[key] = Listed(rows: list.rows, efforts: list.efforts, busy: true, current: list.current, usage: list.usage)
        Task {
            let next = await fetched(row, config, list, target)
            lists[key] = next
            guard let first = next.rows.first, config.model.isEmpty, target == profile, connection(row).model.isEmpty else { return }
            var chosen = connection(row)
            chosen.model = first.selfID
            keep(row, chosen)
        }
    }

    private func fetched(_ row: Record, _ config: Connection, _ list: Listed, _ target: String) async -> Listed {
        var next = Listed(rows: list.rows, efforts: list.efforts, current: list.current, usage: list.usage)
        do {
            let values = config.json.with(["provider": row.selfID])
            if agents.contains(row.text("kind")) {
                let reply = try await send(native("acp", ["values": values]), target)
                next.efforts = reply.strings("efforts")
                next.current = reply.text("current")
                next.usage = reply.text("acpUsage")
                var rows: [Record] = [["id": "default", "name": "標準のモデル", "group": "おすすめ"]]
                for name in reply.strings("models") where name != "default" { rows.append(["id": name, "name": name, "group": "利用可能なモデル"]) }
                next.rows = rows
            } else {
                next.rows = try await send(native("models", ["values": values]), target).rows("models")
            }
        } catch { next.fault = error.localizedDescription }
        return next
    }

    func keep(_ row: Record, _ next: Connection) {
        attempt {
            let id = row.selfID
            let key = "\(id).\(profile)"
            if !ready(row, next) {
                unsaved[key] = next
                listModels(next)
                return
            }
            let current = (try? connections.read(profile)) ?? nil
            if current == nil || wanted == id || current?.selection(services()) == id {
                try connections.choose(profile, services(), next)
                wanted = ""
            } else { try connections.write("option.\(id).\(profile)", next) }
            unsaved[key] = nil
            listModels(next)
        }
    }

    func forget(_ row: Record) {
        attempt {
            let id = row.selfID
            try connections.write("option.\(id).\(profile)", nil)
            if let current = try? connections.read(profile), current.selection(services()) == id { try connections.write(profile, nil) }
            unsaved["\(id).\(profile)"] = nil
        }
    }

    func dropKey(_ served: Served) {
        var bare = served.own
        bare.token = ""
        guard served.kind == "api" else { return keep(served.row, bare) }
        attempt {
            if let current = try? connections.read(profile), current.selection(services()) == served.id { try connections.write(profile, bare) }
            try connections.write("option.\(served.id).\(profile)", bare)
            unsaved["\(served.id).\(profile)"] = nil
        }
    }

    func usable(_ config: Connection) -> Bool {
        services().first { $0.selfID == config.selection(services()) }.map { ready($0, config) } ?? true
    }

    func ownChoices() -> Record {
        var own: Record = [:]
        for bot in shell.rows("bots") {
            let talk = Talk(self, bot.selfID)
            let served = talk.served()
            let picked = talk.pick.text("service") + talk.pick.text("model") + talk.pick.text("effort")
            if !picked.isEmpty, let config = served.config { own[bot.selfID] = talk.fields(served, config) }
        }
        return own
    }
}

@MainActor struct Seat {
    let m: Mobile
    var talk: Talk? = nil
    var kept = ""

    func served() -> Served {
        let services = m.services()
        let saved = (try? m.connections.read(m.profile)) ?? nil
        let chosen = talk?.pick.text("service") ?? ""
        let current = saved?.selection(services) ?? ""
        let standard = !m.wanted.isEmpty ? m.wanted : current.isEmpty ? FIRST : current
        let wanted = chosen.isEmpty ? standard : chosen
        let row = services.first { $0.selfID == wanted } ?? services.first ?? [:]
        let own = m.connection(row)
        let bot = chosen.isEmpty ? talk?.form?.text("botModel") ?? kept : ""
        let model = [talk?.pick.text("model") ?? "", bot, own.model].first { !$0.isEmpty } ?? ""
        let effort = [talk?.pick.text("effort") ?? "", m.base.text("effort"), "default"].first { !$0.isEmpty } ?? ""
        return Served(row: row, own: own, ready: m.ready(row, own), model: model, effort: effort)
    }

    func service(_ id: String) {
        guard let row = m.services().first(where: { $0.selfID == id }) else { return }
        if let talk { talk.choose(["service": id, "model": nil, "effort": nil]) }
        else {
            m.wanted = id
            m.keep(row, m.connection(row))
        }
        m.listModels(m.connection(row))
    }

    func model(_ id: String) {
        let served = served()
        if let talk { talk.choose(["model": id]) }
        if talk == nil || served.own.model.isEmpty {
            var next = served.own
            next.model = id
            m.keep(served.row, next)
        }
    }

    func effort(_ id: String) {
        if let talk { talk.choose(["effort": id]) }
        else { m.act("put", ["kind": "settings", "id": "", "key": "AiEffort", "value": id == "default" ? "" : id]) }
    }
}

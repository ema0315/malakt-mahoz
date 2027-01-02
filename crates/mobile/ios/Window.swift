import SwiftUI

struct Place: Hashable {
    var kind = "home"
    var id = ""
    var chat = ""

    init(_ kind: String = "home", _ id: String = "", _ chat: String = "") {
        self.kind = kind
        self.id = id
        self.chat = chat
    }

    init(_ row: Record) { self.init(row.text("kind").isEmpty ? "home" : row.text("kind"), row.selfID, row.text("chat")) }

    var json: Record { ["kind": kind, "id": id, "chat": chat] }
    var tabbed: Bool { ["terminal", "browser"].contains(kind) }
    var page: Place { tabbed ? Place("terminal") : self }
}

@MainActor final class Window: ObservableObject, Identifiable {
    nonisolated let key = UUID().uuidString
    nonisolated var id: String { key }
    @Published private(set) var place: Place
    @Published private(set) var back: [Place] = []
    @Published private(set) var ahead: [Place] = []
    @Published var task = "" {
        willSet { if !task.isEmpty && newValue != task { dismissKeyboard() } }
    }
    @Published var comment = ""
    @Published var menu = false
    @Published var listing = false
    @Published var mine = false
    @Published private var titles: [Place: String] = [:]
    @Published var name = ""
    private static let local: Set<String> = ["open", "limit", "quick"]
    private var seen = ""
    var chats: [String: String] = [:]
    @Published var lists: [String: Record] = [:]
    @Published var picked: [String] = []
    @Published var folded: [String] = []
    @Published private var modes: [String: Compose] = [:]
    @Published var focused = ""
    lazy var terminal = Terminal()
    var browser: Browsing { ((terminal.pane as? Web) ?? terminal.panes.compactMap { $0 as? Web }.last ?? Web()).browsing }

    init(_ place: Place = Place()) {
        self.place = place
        if place.tabbed { terminal.wants(place.kind) }
    }

    var title: String { titles[place] ?? "" }

    func entitle(_ place: Place, _ title: String) { titles[place] = title }

    func composing(_ task: String) -> Compose { modes[task] ?? Compose() }

    func compose(_ task: String, _ mode: Compose, focus: Bool = true) {
        modes[task] = mode
        focused = focus ? task : ""
    }

    func go(_ next: Place) {
        menu = false
        task = ""
        guard next != place else { return }
        back.append(place)
        ahead = []
        shift(next)
    }

    func swap(_ next: Place) { place = next }

    func leave(_ gone: Set<String>) {
        let left = { (spot: Place) in spot.kind == "list" && gone.contains(spot.id) }
        if back.contains(where: left) { back.removeAll(where: left) }
        if ahead.contains(where: left) { ahead.removeAll(where: left) }
        if left(place) {
            task = ""
            shift(Place())
        }
    }

    @discardableResult
    func move(_ backward: Bool) -> Bool {
        if backward {
            guard let next = back.popLast() else { return false }
            ahead.append(place)
            shift(next)
        } else {
            guard let next = ahead.popLast() else { return false }
            back.append(place)
            shift(next)
        }
        return true
    }

    private func carry(_ next: Place) {
        if place.kind == "list" { seen = place.id }
        guard next.kind == "list", !seen.isEmpty, seen != next.id else { return }
        let from = query(seen).filter { !Window.local.contains($0.key) }
        lists[next.id] = query(next.id).filter { Window.local.contains($0.key) }.merged(from)
    }

    private func shift(_ next: Place) {
        dismissKeyboard()
        carry(next)
        place = next
        if next.tabbed { terminal.wants(next.kind) }
        listing = false
        picked = []
    }

    func fold(_ id: String) {
        if folded.contains(id) { folded.removeAll { $0 == id } } else { folded.append(id) }
    }

    func query(_ scope: String) -> Record { lists[scope] ?? [:] }

    func ask(_ scope: String, _ set: Record) { lists[scope] = query(scope).merged(set) }

    func arrange(_ set: Record, _ mine: Bool?) {
        if let mine { self.mine = mine }
        guard !set.isEmpty else { return go(Place("home")) }
        if place.kind != "list" { go(back.last { $0.kind == "list" } ?? Place("list", "all")) }
        task = ""
        ask(place.id, set)
    }

    func record() -> Record {
        json([
            "place": place.json, "task": task, "name": name, "back": back.map(\.json), "ahead": ahead.map(\.json), "lists": lists, "chats": chats,
        ])
    }

    @discardableResult
    func restore(_ record: Record) -> Window {
        place = Place(record.obj("place"))
        task = record.text("task")
        name = record.text("name")
        back = record.rows("back").map { Place($0) }
        ahead = record.rows("ahead").map { Place($0) }
        lists = record.obj("lists").compactMapValues { $0 as? Record }
        chats = record.obj("chats").compactMapValues { $0 as? String }
        if place.tabbed { terminal.turn(place.kind) }
        return self
    }

    @discardableResult
    func earlier(_ record: Record) -> Window {
        place = Window.moved(record.obj("location"), record)
        name = record.text("name")
        back = record.rows("back").map { Window.moved($0, record) }
        ahead = record.rows("forward").map { Window.moved($0, record) }
        var kept: Record = [:]
        if !record.text("query").isEmpty { kept["q"] = record.text("query") }
        if let tab = ["open": "open", "home": "open", "finished": "closed"][record.text("filter")] { kept["tab"] = tab }
        if let sort = ["priority": 1, "new": 2][record.text("order")] { kept["sort"] = sort }
        let space = record.text("workspace")
        if !kept.isEmpty { lists[space.isEmpty ? "all" : space] = kept }
        if place.tabbed { terminal.turn(place.kind) }
        return self
    }

    static func moved(_ location: Record, _ record: Record = [:]) -> Place {
        switch location.text("tab") {
        case "tasks":
            let space = record.text("workspace")
            return Place("list", space.isEmpty ? "all" : space)
        case "bots": return Place("bot", record.text("bot"), record.text("chat"))
        case "more":
            let pages = ["タイマー": "timer", "ポモドーロ": "pomodoro", "ターミナル": "terminal", "ブラウザ": "browser"]
            return Place(pages[location.text("page")] ?? "home")
        default: return Place()
        }
    }

    func copied() -> Window {
        let made = Window().restore(settled(record()) as? Record ?? [:])
        made.chats = [:]
        return made
    }
}

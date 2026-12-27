import SwiftUI

@MainActor final class Strip: ObservableObject {
    enum Piece: Identifiable {
        case tab(Int, String)
        case group(Record, [(Int, String)])

        var id: String {
            switch self {
            case .tab(_, let key): return key
            case .group(let group, _): return "group:\(group.int("id"))"
            }
        }
    }

    let key = UUID().uuidString
    @Published private(set) var groups: [Record] = []
    var order: () -> [String] = { [] }
    var active: () -> String = { "" }
    var lead: ((Record) -> Void)?
    var settle: ([String], String, [String]) -> Void = { _, _, _ in }

    private func ask(_ what: Record) -> Record? {
        try? Rust.call("", what.with(["groups": groups, "order": order(), "active": active()]))
    }

    @discardableResult
    func run(_ what: Record) -> Int {
        if let lead {
            if what.text("strip") != "tidy" { lead(what) }
            return 0
        }
        guard let said = ask(what) else { return 0 }
        groups = said.rows("groups")
        settle(said.strings("order"), said.text("active"), said.strings("closed"))
        return said.int("made")
    }

    func tidy() { if !groups.isEmpty { run(["strip": "tidy"]) } }

    func restore(_ rows: [Record]) { if line(groups) != line(rows) { groups = rows } }

    func group(_ tab: String) -> Record? { groups.first { $0.strings("tabs").contains(tab) } }

    func hides(_ tab: String) -> Bool { group(tab)?.flag("collapsed") ?? false }

    func step(_ from: Int, _ by: Int) -> Int {
        let tabs = order()
        var at = from
        repeat { at = (at + by + tabs.count) % tabs.count } while at != from && hides(tabs[at])
        return at
    }

    var pieces: [Piece] {
        var made: [Piece] = []
        for (index, tab) in order().enumerated() {
            guard let group = group(tab) else {
                made.append(.tab(index, tab))
                continue
            }
            if case .group(let last, let tabs)? = made.last, last.int("id") == group.int("id") {
                made[made.count - 1] = .group(group, tabs + [(index, tab)])
            } else { made.append(.group(group, [(index, tab)])) }
        }
        return made
    }

    func name(_ group: Int) -> String { "group:\(key):\(group)" }

    private func choices(_ m: Mobile, _ what: Record) -> [Choice] {
        m.choices(ask(what)?.rows("items") ?? []) { [self] set in
            if set.has("name") { return m.naming = name(set.int("name")) }
            let made = run(set)
            if made > 0 { m.naming = name(made) }
        }
    }

    func choices(_ m: Mobile, tab: String) -> [Choice] { choices(m, ["strip": "tab_menu", "tab": tab]) }

    func choices(_ m: Mobile, group: Int) -> [Choice] { choices(m, ["strip": "group_menu", "group": group]) }
}

struct StripRow<Tab: View>: View {
    let m: Mobile
    @ObservedObject var strip: Strip
    let gap: CGFloat
    @ViewBuilder let tab: (Int) -> Tab

    var body: some View {
        ForEach(strip.pieces) { piece in
            switch piece {
            case .tab(let index, let key): tab(index).id(key)
            case .group(let group, let tabs):
                let tint = hex(group.text("tint"))
                HStack(spacing: gap) {
                    GroupChip(m: m, strip: strip, group: group, count: tabs.count, tint: tint)
                    if !group.flag("collapsed") { ForEach(tabs, id: \.1) { tab($0.0) } }
                }
                .padding(.leading, 2)
                .background(tint.opacity(0.14), in: Capsule())
                .overlay(Capsule().strokeBorder(tint.opacity(0.7), lineWidth: 1))
            }
        }
    }
}

private struct GroupChip: View {
    let m: Mobile
    let strip: Strip
    let group: Record
    let count: Int
    let tint: Color

    var body: some View {
        let id = group.int("id")
        HStack(spacing: s(1)) {
            Limit(max: 130) {
                Name(m, strip.name(id), group.text("name"), size: Size.XS) { strip.run(["strip": "rename", "group": id, "name": $0]) }
            }
            if group.flag("collapsed") {
                Txt(String(count), size: Size.XS, lines: 1).padding(.horizontal, s(1.5)).background(Color.white.opacity(0.25), in: Capsule())
                    .accessibilityIdentifier("group-count:\(id)")
            }
        }
        .ink(Color.white)
        .padding(.horizontal, s(2.5))
        .frame(height: 26)
        .press("group:\(id)", label: group.text("name"), base: tint, active: tint.opacity(0.7), corner: 13, hold: { m.layers.menu($0, strip.choices(m, group: id), .free) }) {
            strip.run(["strip": "fold", "group": id])
        }
        .padding(.vertical, 2)
    }
}

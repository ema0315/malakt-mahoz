import SwiftUI
import UIKit

struct Flex: Layout {
    let mins: [CGFloat]
    let gap: CGFloat
    let even: Bool

    init(_ mins: [CGFloat], gap: CGFloat = s(3), even: Bool = false) {
        self.mins = mins
        self.gap = gap
        self.even = even
    }

    private func arrange(_ wide: CGFloat, _ count: Int) -> [[(Int, CGFloat)]] {
        let least = (0..<count).map { min($0 < mins.count ? mins[$0] : 0, wide) }
        var lines: [[Int]] = []
        var line: [Int] = []
        var used: CGFloat = 0
        for at in 0..<count {
            let more = least[at] + (line.isEmpty ? 0 : gap)
            if !line.isEmpty && used + more > wide {
                lines.append(line)
                line = []
                used = 0
            }
            used += least[at] + (line.isEmpty ? 0 : gap)
            line.append(at)
        }
        if !line.isEmpty { lines.append(line) }
        return lines.map { row in
            var room = wide - gap * CGFloat(row.count - 1)
            var fixed = Set<Int>()
            while true {
                let share = room / CGFloat(max(1, row.count - fixed.count))
                let wider = row.filter { !fixed.contains($0) && least[$0] > share }
                if wider.isEmpty { break }
                for at in wider {
                    fixed.insert(at)
                    room -= least[at]
                }
            }
            let share = room / CGFloat(max(1, row.count - fixed.count))
            return row.map { ($0, fixed.contains($0) ? least[$0] : share) }
        }
    }

    private func height(_ view: LayoutSubview, _ wide: CGFloat) -> CGFloat { view.sizeThatFits(ProposedViewSize(width: wide, height: nil)).height }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let ideal = mins.reduce(0, +) + gap * CGFloat(max(0, mins.count - 1))
        let wide = proposal.width.map { $0.isFinite ? $0 : ideal } ?? ideal
        let lines = arrange(wide, subviews.count)
        let highs = lines.map { row in row.map { height(subviews[$0.0], $0.1) }.max() ?? 0 }
        return CGSize(width: wide, height: highs.reduce(0, +) + gap * CGFloat(max(0, highs.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var top = bounds.minY
        for row in arrange(bounds.width, subviews.count) {
            let highs = row.map { height(subviews[$0.0], $0.1) }
            let high = highs.max() ?? 0
            var left = bounds.minX
            for (index, item) in row.enumerated() {
                let own = even ? high : highs[index]
                subviews[item.0].place(at: CGPoint(x: left, y: top + high - own), anchor: .topLeading, proposal: ProposedViewSize(width: item.1, height: own))
                left += item.1 + gap
            }
            top += high + gap
        }
    }
}

struct ListPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let scope: String

    var body: some View {
        Reading(m, screen("list", ["scope": scope]).merged(window.query(scope)), left: left) { list in
            ListBody(m: m, window: window, scope: scope, list: list)
        }
    }

    @MainActor private func left() async -> Bool {
        guard window.place == Place("list", scope) else { return true }
        guard m.space(scope) != nil, let now = try? await m.read(screen("shell")) else { return false }
        return !now.rows("workspaces").contains { $0.selfID == scope }
    }
}

private extension Dictionary where Key == String, Value == Any {
    var rowKey: String { text("kind") + selfID + text("depth") }
}

private struct ListBody: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let scope: String
    let list: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ScrollViewReader { reader in
            aimed(reader)
                .afloat { Controls(m: m, window: window, scope: scope, list: list) }
        }
    }

    private func aimed(_ reader: ScrollViewProxy) -> some View {
        settled
            .onAppear { point(reader) }
            .onChange(of: m.tutorialAim) { _ in point(reader) }
            .onChange(of: m.tutorial.text("task")) { _ in point(reader) }
    }

    private var settled: some View {
        scrolled
            .accessibilityIdentifier("list")
            .onAppear { settle(list.strings("visible")) }
            .onChange(of: list.strings("visible")) { settle($0) }
            .onChange(of: window.place) { _ in settle(list.strings("visible")) }
    }

    private var scrolled: some View {
        Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(1.25)) {
                head
                entries
            }
            .padding(EdgeInsets(top: s(1.5), leading: EDGE, bottom: s(1.5), trailing: EDGE))
        }
    }

    @ViewBuilder private var head: some View {
        if !list.rows("crumbs").isEmpty || !list.text("date").isEmpty || list.maybe("space") != nil {
            Head(m: m, window: window, list: list, scope: scope)
        }
    }

    private var entries: some View {
        let cards: Bool = Look.cards
        let gap: CGFloat = cards ? s(1.25) : 0
        return LazyVStack(alignment: .leading, spacing: gap) {
            notes(cards)
            tasks
            more
            adding(cards)
        }
        .modifier(Sliced(on: !cards))
        .id("list-body")
    }

    @ViewBuilder private func notes(_ cards: Bool) -> some View {
        if !window.picked.isEmpty { BulkBar(m: m, window: window, list: list).padding(s(2)).modifier(Carded(on: cards)) }
        ForEach(list.strings("faults"), id: \.self) { Txt($0, color: C.danger).wide().padding(s(2)).modifier(Carded(on: cards)) }
        if list.rows("rows").isEmpty { blank }
    }

    private var tasks: some View {
        let first: String? = pointed
        return ForEach(list.rows("rows"), id: \.rowKey) { row in
            entry(row, first: row.selfID == first)
        }
    }

    @ViewBuilder private func entry(_ row: Record, first: Bool) -> some View {
        if first {
            TutorialHint(m: m, tag: "tutorial-complete", text: tr("状態を押して完了にする")).padding(.horizontal, s(3)).padding(.top, s(2)).wide()
        }
        line(row, pointed: first)
    }

    @ViewBuilder private var more: some View {
        if list.flag("more") && m.tutorial.text("task") != "add" {
            Color.clear.wide().frame(height: 1).id("more:\(list.rows("rows").count)").onAppear(perform: grow)
        }
    }

    @ViewBuilder private func adding(_ cards: Bool) -> some View {
        if m.edits {
            VStack(alignment: .leading, spacing: 0) {
                if m.tutorial.text("task") == "add" {
                    TutorialHint(m: m, tag: "tutorial-add", text: tr("ここに書いて Enter")).padding(.horizontal, s(3)).padding(.top, s(2)).wide()
                }
                QuickAdd(m: m, drafts: m.drafts, window: window, scope: scope, list: list).id("quick-row")
            }
            .modifier(Carded(on: cards))
        }
    }

    private func point(_ reader: ScrollViewProxy) {
        guard m.tutorialAim, m.tutorial.text("task") == "add", window.place == Place("list", scope) else { return }
        DispatchQueue.main.async {
            m.tutorialAim = false
            withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo("list-body", anchor: .bottom) }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
                withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo("quick-row", anchor: .bottom) }
            }
        }
    }

    private func grow() { window.ask(scope, ["limit": window.query(scope).int("limit", 60) + 60]) }

    private func settle(_ visible: [String]) {
        guard window.place == Place("list", scope) else { return }
        let kept = window.picked.filter { visible.contains($0) }
        if kept != window.picked { window.picked = kept }
    }

    private var blank: some View {
        VStack(spacing: s(2)) {
            Quiet(list.text("empty"), size: Size.SM)
            if list.flag("filtered") {
                Btn(tr("絞り込みを解除"), size: .s) {
                    window.lists[scope] = window.query(scope).filter { ["tab", "open", "sort", "descending", "quick"].contains($0.key) }
                }
            }
        }
        .padding(.vertical, s(8)).wide(.center).modifier(Carded(on: Look.cards))
    }

    private var pointed: String? {
        guard m.tutorial.text("task") == "complete" else { return nil }
        return list.rows("rows").first { $0.text("kind") != "folder" && !$0.flag("closed") }?.selfID
    }

    @ViewBuilder private func line(_ row: Record, pointed: Bool) -> some View {
        if row.text("kind") == "folder" { FolderRow(m: m, window: window, scope: scope, row: row, card: Look.cards) }
        else { TaskRow(m: m, window: window, list: list, scope: scope, row: row, card: Look.cards, among: list.flag("byHand") ? list.strings("visible") : [], pointed: pointed) }
    }
}

private struct Controls: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let scope: String
    let list: Record

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Filters(m: m, window: window, scope: scope, list: list)
            TabStrip(window: window, scope: scope, list: list)
        }
        .pane(Round.pane, thick: .menu)
        .padding(.horizontal, EDGE).padding(.bottom, s(1.5))
    }
}

extension Mobile {
    func newTask(_ window: Window, _ scope: String) {
        act("add_task", ["scope": scope, "title": "", "quick": Record()]) { [self] done in
            window.ask(scope, ["tab": done.text("tab")])
            naming = done.selfID
            window.task = done.selfID
        }
    }
}

private struct Head: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let list: Record
    let scope: String

    var body: some View {
        let crumbs = list.rows("crumbs")
        Wrap {
            if !crumbs.isEmpty { Crumbs(m: m, window: window, crumbs: crumbs) }
            if !list.text("date").isEmpty {
                HStack(spacing: s(1)) {
                    Quiet(tr("基準日"), size: Size.SM)
                    Txt(list.text("date"), lines: 1)
                }
            }
            Push()
            if let space = list.maybe("space") {
                Cluster {
                    Btn(icon: "sliders-horizontal", fill: .ghost, size: .s, tip: tr("タスク追加時の初期値")) { m.spaceSettings(space.selfID) }
                    Btn(icon: "download", fill: .ghost, size: .s, tip: tr("エクスポート")) { m.export("malakt-mahoz-\(today()).zip", edit("export")) }
                    Btn(icon: "upload", fill: .ghost, size: .s, tip: tr("インポート")) { Picker.files(m) { urls in if let url = urls.first { m.importTasks(url, scope) } } }
                    Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("削除")) { m.deleteWorkspace(space.selfID) }
                }
            }
        }
        .wide()
    }
}

private struct Crumbs: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let crumbs: [Record]
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    var body: some View {
        let _ = look
        let hidden = crumbs.count > 4 ? 1..<(crumbs.count - 2) : 0..<0
        Side {
            HStack(spacing: s(0.5)) {
                ForEach(Array(crumbs.indices), id: \.self) { index in
                    if hidden.contains(index) {
                        if index == hidden.lowerBound {
                            mark
                            Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: tr("上の階層"), place: { rect in
                                m.layers.menu(rect, crumbs[hidden].map { row in Choice(row.text("name")) { window.go(Place("list", row.selfID)) } })
                            })
                        }
                    } else {
                        if index > 0 { mark }
                        step(crumbs[index], last: index == crumbs.count - 1)
                    }
                }
            }
        }
    }

    private var mark: some View { Icon("chevron-right", size: rem(0.875), tint: C.mutedText) }

    @ViewBuilder private func step(_ crumb: Record, last: Bool) -> some View {
        let label = HStack(spacing: s(1.5)) {
            Icon(crumb.text("icon"), size: u(14), tint: hue(crumb.text("tint"), C.foreground))
            Limit(max: 240) { Txt(crumb.text("name"), size: Size.BASE, color: last ? ink ?? C.foreground : C.mutedText, lines: 1) }
        }
        .padding(.horizontal, s(1.5)).padding(.vertical, s(0.5))
        if last { label } else { label.press("crumb:\(crumb.selfID)", corner: Round.md) { window.go(Place("list", crumb.selfID)) } }
    }
}

private struct TabStrip: View {
    @ObservedObject var window: Window
    let scope: String
    let list: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ViewThatFits(in: .horizontal) {
            HStack(spacing: s(1)) { tabs(s(3)) }
            HStack(spacing: 0) { tabs(s(1)) }
            Wrap(gap: s(1)) { tabs(s(1)) }
        }
        .padding(s(2))
        .wide()
    }

    private func tabs(_ side: CGFloat) -> some View {
        ForEach(list.rows("tabs"), id: \.selfID) { tab in
            TabLook(tab.text("name"), tab.text("icon"), tab.flag("on"), count: tab.int("count"), tag: "list-tab:\(tab.selfID)", side: side) {
                window.ask(scope, ["tab": tab.selfID, "status": ""])
            }
        }
    }
}

struct TabLook: View {
    private let name: String
    private let icon: String
    private let on: Bool
    private let count: Int?
    private let tag: String
    private let side: CGFloat
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ name: String, _ icon: String, _ on: Bool, count: Int? = nil, tag: String? = nil, side: CGFloat = s(3), run: @escaping () -> Void) {
        self.side = side
        self.name = name
        self.icon = icon
        self.on = on
        self.count = count
        self.tag = tag ?? name
        self.run = run
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(1.5)) {
            if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: on ? C.primary : C.mutedText) }
            Txt(name, color: on ? C.accentText : C.mutedText, bold: on, lines: 1)
            if let count { Txt(String(count), color: C.mutedText, lines: 1) }
        }
        .padding(.horizontal, side).padding(.vertical, s(1.5))
        .frame(minHeight: 36)
        .marked(on)
        .press(tag, base: on ? C.accent : .clear, active: C.pressed, corner: Round.md, on: on, run: run)
    }
}

extension View {
    func marked(_ on: Bool) -> some View {
        overlay(alignment: .bottom) {
            if on { RoundedRectangle(cornerRadius: u(2), style: .circular).fill(C.primary).frame(height: u(2.5)).padding(.horizontal, u(6)).allowsHitTesting(false) }
        }
    }
}

private struct Filters: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let scope: String
    let list: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let query = window.query(scope).text("q")
        let filters = list.rows("filters")
        VStack(alignment: .leading, spacing: s(2)) {
            Side {
                HStack(spacing: s(2)) {
                    ForEach(filters.filter { $0.selfID != "sort" }, id: \.selfID) { filter in
                        HStack(spacing: 0) {
                            Select(filter.flag("active") ? "\(filter.text("name")) \(filter.text("value"))" : filter.text("name"), tag: "filter:\(filter.selfID)", raised: true) { rect in
                                m.setMenu(rect, filter.rows("menu")) { window.ask(scope, $0) }
                            }
                            if filter.flag("clearable") && filter.flag("active") {
                                Clear(name: filter.text("name")) { window.ask(scope, filter.obj("clear")) }
                            }
                        }
                    }
                }
                .padding(.horizontal, s(3))
                .frame(minHeight: TOUCH)
            }
            .wide()
            HStack(spacing: s(2)) {
                Entry(query, hint: tr("キーワード"), tip: tr("検索"), tag: "list-search", icon: "search", clear: true, action: .search) { window.ask(scope, ["q": $0]) }
                if let sort = filters.first(where: { $0.selfID == "sort" }) {
                    Btn(icon: "arrow-up-down", fill: .ghost, tip: "\(sort.text("name")) \(sort.text("value"))", tag: "filter:sort") { rect in
                        m.setMenu(rect, sort.rows("menu")) { window.ask(scope, $0) }
                    }
                }
            }
            .padding(.horizontal, s(3))
        }
        .padding(.top, s(1.5)).wide().bottomLine()
    }
}

private struct Clear: View {
    let name: String
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Icon("x", size: grip(s(3.5)), tint: C.mutedText).frame(width: TOUCH, height: TOUCH)
            .press("clear:\(name)", label: tr("{name} を消す", ["name": name]), corner: 99, run: run)
    }
}

struct Select: View {
    private let value: String
    private let tag: String
    private let tip: String
    private let icon: String
    private let small: Bool
    private let enabled: Bool
    private let wide: Bool
    private let raised: Bool
    private let dot: Color?
    private let note: String
    private let whole: Bool
    private let open: (CGRect) -> Void
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    init(
        _ value: String, tag: String? = nil, tip: String = "", icon: String = "", small: Bool = false, enabled: Bool = true, wide: Bool = false,
        raised: Bool = false, dot: Color? = nil, note: String = "", whole: Bool = false, open: @escaping (CGRect) -> Void
    ) {
        self.dot = dot
        self.note = note
        self.whole = whole
        self.value = value
        self.tag = tag ?? value
        self.tip = tip
        self.icon = icon
        self.small = small
        self.enabled = enabled
        self.wide = wide
        self.raised = raised
        self.open = open
    }

    var body: some View {
        let _ = look
        HStack(spacing: 0) {
            HStack(spacing: s(2)) {
                if let dot { Circle().fill(dot).frame(width: s(2.5), height: s(2.5)) }
                if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: C.mutedText) }
                Txt(value, lines: whole ? nil : 1, leading: 1.25).layoutPriority(1)
                if !note.isEmpty { Quiet(note, lines: 1) }
            }
            if wide { Spacer(minLength: 0) }
            Icon("chevron-down", size: rem(raised ? 0.75 : 0.875), tint: raised ? ink ?? C.foreground : C.mutedText).padding(.leading, s(raised ? 1 : 2))
        }
        .padding(.horizontal, (small ? s(2) : s(2.5)) + 1)
        .frame(minHeight: small ? rem(1.5) : rem(2))
        .press(tag, label: tip.isEmpty ? "" : "\(tip) \(value)", enabled: enabled, base: C.field, active: C.pressed, corner: Round.md, at: open)
        .overlay(Frame(color: raised ? C.border : C.input, corner: Round.md))
        .opacity(enabled ? 1 : 0.5)
    }
}

private struct BulkBar: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let list: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let ids = window.picked
        let all = list.strings("visible")
        let bulk = list.obj("bulk")
        Wrap {
            Txt(tr("{count} 件を選択中", ["count": ids.count]), lines: 1)
            ForEach(bulk.rows("status"), id: \.name) { row in Chip(row.text("name"), false) { change(["status": row["value"]]) } }
            ForEach(bulk.rows("priority"), id: \.name) { row in Chip(row.text("name"), false) { change(["priority": row["value"]]) } }
            Btn(tr("期限"), size: .s) { m.bulkDue(ids) }
            Btn(tr("担当"), size: .s) { m.bulkPeople(ids) }
            Btn(tr("ラベル"), size: .s) { m.bulkLabels(ids) }
            Btn(tr("移動"), size: .s) { m.moveTasks(ids) }
            Btn(tr("削除"), fill: .dangerFramed, size: .s) {
                m.deleteTasks(ids, shared: list.strings("linked").contains { ids.contains($0) })
            }
            Btn(tr("すべて選択"), fill: .ghost, size: .s, tag: "pick-all", enabled: ids.count < all.count) { window.picked = all }
            Btn(tr("選択を解除"), fill: .ghost, size: .s) { window.picked = [] }
        }
        .wide().padding(s(2))
        .background(C.secondary)
        .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
    }

    private func change(_ to: [String: Any?]) { m.act("bulk", ["ids": window.picked, "to": json(to)]) }
}

extension Dictionary where Key == String, Value == Any {
    var name: String { text("name") }
}

private struct FolderRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let scope: String
    let row: Record
    let card: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = row.selfID
        let open = row.flag("open")
        HStack(spacing: s(2)) {
            Icon(open ? "chevron-down" : "chevron-right", size: grip(rem(0.875)), tint: C.mutedText).frame(width: TOUCH, height: TOUCH)
                .press("fold:\(id)", label: open ? tr("折りたたむ") : tr("展開"), corner: Round.md, run: fold).padding(.trailing, s(1))
            Icon(row.text("icon"), size: u(14), tint: hue(row.text("tint"), C.foreground))
            Txt(row.text("name"), bold: true, lines: 1)
            Quiet(row.text("count"), size: Size.SM, lines: 1).layoutPriority(1)
            Spacer(minLength: 0)
        }
        .padding(.leading, s(3) + u(24) * CGFloat(row.int("depth"))).padding(.trailing, s(3))
        .frame(minHeight: u(44) * Look.rows - (card ? 2 : 1))
        .bottomLine(nil, !card)
        .press("folder:\(id)", active: C.accent.opacity(0.6), corner: card ? Round.lg : 0, hold: { rect in
            m.layers.menu(rect, [Choice(tr("開く"), run: go), Choice(open ? tr("折りたたむ") : tr("展開"), run: fold)], .free)
        }, run: go)
        .modifier(Carded(on: card))
    }

    private func go() { window.go(Place("list", row.selfID)) }

    private func fold() {
        let now = window.query(scope).strings("open")
        let id = row.selfID
        window.ask(scope, ["open": now.contains(id) ? now.filter { $0 != id } : now + [id]])
    }
}

private struct Carded: ViewModifier {
    let on: Bool
    func body(content: Content) -> some View { if on { content.pane(Round.lg) } else { content } }
}

private struct Sliced: ViewModifier {
    let on: Bool
    func body(content: Content) -> some View { if on { content.pane(long: true) } else { content } }
}

private struct TaskRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let list: Record
    let scope: String
    let row: Record
    let card: Bool
    let among: [String]
    let pointed: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = row.selfID
        let lit = window.picked.contains(id) || window.task == id
        head
        .wide()
        .padding(.horizontal, s(2))
        .padding(.vertical, s(1.5))
        .frame(minHeight: u(64) * Look.cardRows - (card ? 0 : 1))
        .bottomLine(nil, !card)
        .press("task:\(id)", base: lit ? C.accent.opacity(0.4) : .clear, active: C.accent.opacity(0.6), corner: card ? Round.lg : 0, hold: { rect in
            m.menuOf(rect, "task", ["id": id, "among": among], .free)
        }) { window.task = id }
        .modifier(Carded(on: card))
    }

    private var head: some View {
        let id = row.selfID
        let picked = window.picked.contains(id)
        return HStack(alignment: .top, spacing: s(2)) {
            Check(picked, tip: tr("「{title}」を選択", ["title": row.text("title")]), tag: "pick:\(id)") {
                if picked { window.picked.removeAll { $0 == id } } else { window.picked.append(id) }
            }
            .frame(width: rem(1), alignment: .leading)
            VStack(alignment: .leading, spacing: s(1)) {
                title
                cells
                Marks(window: window, row: row)
            }
            .wide()
            .padding(.leading, u(24) * CGFloat(row.int("depth")) + (row.flag("sub") ? u(16) : 0))
        }
    }

    private var title: some View {
        let closed = row.flag("closed")
        return HStack(spacing: s(2)) {
            if m.handed(row.selfID).flag("busy") { Spinner(rem(0.875)) }
            Txt(row.text("title"), color: closed ? C.mutedText : nil, bold: true, strike: closed)
            if row.flag("readonly") { Icon("lock", size: u(12), tint: C.mutedText) }
            if row.flag("repeat") { Icon("repeat", size: rem(0.75), tint: C.mutedText) }
        }
    }

    private var cells: some View {
        Wrap(gap: s(1)) { ForEach(row.rows("cells"), id: \.selfID) { cell($0) } }
    }

    private func columnMenu(_ column: String) -> (CGRect) -> Void {
        { rect in m.setMenu(rect, list.obj("columnMenus").rows(column)) { window.ask(scope, $0) } }
    }

    @ViewBuilder private func cell(_ cell: Record) -> some View {
        let id = row.selfID
        let column = cell.selfID
        let hold = columnMenu(column)
        switch column {
        case "status":
            Cell("status:\(id)", hold: hold, { m.menuOf($0, "status", ["id": id]) }) { StatusBadge(cell.obj("status")) }
                .overlay { if pointed { Capsule().strokeBorder(C.primary, lineWidth: 2).allowsHitTesting(false) } }
        case "priority": Cell("priority:\(id)", hold: hold, { m.menuOf($0, "priority", ["id": id]) }) { PriorityLabel(cell.obj("priority")) }
        case "assignee": Cell("people:\(id)", hold: hold, { m.menuOf($0, "people", ["id": id]) }) { People(people: cell.rows("people")) }
        case "due":
            Cell("due:\(id)", hold: hold, { m.pickDate($0, id, "due", cell.text("value")) }) {
                Txt(cell.obj("due").text("text"), color: C.tone(cell.obj("due").text("tone")), lines: 1)
            }
        case "comments":
            Cell("comments:\(id)", tip: tr("最新のコメントを開く"), hold: hold, { _ in open(cell.text("comment")) }) {
                HStack(spacing: s(1)) {
                    Icon("message-square", size: rem(0.875), tint: C.mutedText)
                    Quiet(cell.text("text"), size: Size.SM, lines: 1)
                }
            }
        case "last_comment":
            Cell("last_comment:\(id)", hold: hold, { _ in open(cell.text("comment")) }) { Limit(max: 240) { Quiet(cell.text("text"), size: Size.SM, lines: 1) } }
        case "estimate": Cell("estimate:\(id)", hold: hold, { m.pickEstimate($0, id, cell.text("value")) }) { Quiet(cell.text("text"), size: Size.SM, lines: 1) }
        default: Cell("\(column):\(id)", hold: hold, hold) { Quiet(cell.text("text"), size: Size.SM, lines: 1) }
        }
    }

    private func open(_ comment: String) {
        window.comment = comment
        window.task = row.selfID
    }
}

struct Cell<Content: View>: View {
    private let tag: String
    private let tip: String
    private let hold: ((CGRect) -> Void)?
    private let open: (CGRect) -> Void
    private let content: Content
    @Environment(\.look) private var look

    init(_ tag: String, tip: String = "", hold: ((CGRect) -> Void)? = nil, _ open: @escaping (CGRect) -> Void, @ViewBuilder content: () -> Content) {
        self.tag = tag
        self.tip = tip
        self.hold = hold
        self.open = open
        self.content = content()
    }

    var body: some View {
        let _ = look
        content.ink(C.secondaryText).environment(\.leading, 1.25)
            .padding(.horizontal, s(2)).padding(.vertical, s(0.5)).frame(minHeight: rem(1.5))
            .press(tag, label: tip, active: C.pressed, corner: Round.md, hold: hold, at: open)
    }
}

struct People: View {
    let people: [Record]
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if people.isEmpty { Quiet(tr("未割り当て"), size: Size.SM, lines: 1) } else {
            Wrap(gap: s(2.5), gapY: s(1)) {
                ForEach(Array(people.indices), id: \.self) { index in
                    HStack(spacing: s(1.5)) {
                        Avatar(people[index])
                        Txt(people[index].text("name"), lines: 1)
                    }
                }
            }
        }
    }
}

private struct Marks: View {
    @ObservedObject var window: Window
    let row: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let home = row.maybe("home")
        let labels = row.strings("labels")
        let percent = row.int("percent")
        let linked = row.int("linked")
        let columns = row.rows("columns")
        if home != nil || !labels.isEmpty || percent > 0 || linked > 0 || !columns.isEmpty {
            Wrap(gap: s(1)) {
                if let home { place(home) }
                ForEach(Array(labels.indices), id: \.self) { Tag(text: labels[$0]) }
                if percent > 0 {
                    HStack(spacing: s(1)) {
                        Percent(percent, u(48))
                        Quiet("\(percent)%", lines: 1)
                    }
                }
                if linked > 0 {
                    HStack(spacing: s(1)) {
                        Icon("link", size: rem(0.75), tint: C.mutedText)
                        Quiet(tr("同期 {n}", ["n": linked]), lines: 1)
                    }
                }
                ForEach(columns, id: \.name) { Quiet("\($0.text("name")) \($0.text("value"))", lines: 1) }
            }
        }
    }

    private func place(_ home: Record) -> some View {
        Limit(max: rem(16)) {
            HStack(spacing: s(1)) {
                Icon(home.text("icon"), size: u(12), tint: hue(home.text("tint"), C.foreground))
                Quiet(home.text("name"), lines: 1)
            }
            .padding(.horizontal, s(1.5))
            .press("home:\(row.selfID)", corner: Round.md) { window.go(Place("list", home.selfID)) }
        }
    }
}

private struct Tag: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Txt(text, size: Size.XS, lines: 1).padding(.horizontal, s(2) + 1).padding(.vertical, 1)
            .background(Capsule(style: .circular).fill(C.secondary))
            .overlay(Capsule(style: .circular).strokeBorder(C.foreground.opacity(0.2), lineWidth: 1))
    }
}

private struct QuickAdd: View {
    @ObservedObject var m: Mobile
    @ObservedObject var drafts: Drafts
    @ObservedObject var window: Window
    let scope: String
    let list: Record
    @State private var focus = Focus()
    @Environment(\.look) private var look

    private var key: String { "add:\(scope)" }

    var body: some View {
        let _ = look
        let quick = list.obj("quick")
        let due = quick.obj("due")
        VStack(alignment: .leading, spacing: s(2)) {
            HStack(spacing: s(2)) {
                Entry(drafts[key], hint: tr("タスクを追加…"), tip: tr("タスクを追加"), tag: "quick-add", icon: "plus", focus: focus, done: add) { drafts[key] = $0 }
                Btn(tr("追加"), fill: .primary, tag: "quick-submit", enabled: !drafts[key].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, run: add)
            }
            Wrap(gap: s(1)) {
                Cell("quick-status", { m.setMenu($0, quick.rows("statusMenu"), set) }) { StatusBadge(quick.obj("status")) }
                Cell("quick-priority", { m.setMenu($0, quick.rows("priorityMenu"), set) }) { PriorityLabel(quick.obj("priority")) }
                Cell("quick-people", { m.setMenu($0, quick.rows("peopleMenu"), set) }) { People(people: quick.rows("people")) }
                Cell("quick-due", pick) { Txt(due.text("text"), color: C.tone(due.text("tone")), lines: 1) }
            }
        }
        .wide()
        .padding(.horizontal, s(3)).padding(.vertical, s(2))
        .onChange(of: list.rows("rows").count) { _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { if let view = focus.view, view.isFirstResponder { reveal(view) } }
        }
    }

    private func pick(_ rect: CGRect) {
        let quick = list.obj("quick")
        let space = ["all", "unfiled"].contains(scope) ? nil : scope
        m.pickDate(rect, quick.text("dueValue"), json(["field": "due", "workspace": space])) { due in
            set(["quick": quick.obj("value").with(["due": due])])
        }
    }

    private func add() {
        let title = drafts[key].trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        drafts[key] = ""
        m.act("add_task", ["scope": scope, "title": title, "quick": list.obj("quick").obj("value")]) { done in
            window.ask(scope, ["tab": done.text("tab"), "quick": Record()])
            m.arrange(done.selfID, comment: false)
        }
    }

    private func set(_ change: Record) {
        window.ask(scope, change)
        m.act("quick", ["scope": scope, "quick": change.obj("quick")])
    }
}

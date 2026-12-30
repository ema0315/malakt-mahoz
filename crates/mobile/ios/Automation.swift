import SwiftUI
import UIKit

private var titles: [String: String] { ["rule": tr("スキル", of: "all"), "routine": tr("ルーティン", of: "all"), "schedule": tr("定時タスク", of: "all"), "catch": tr("ルール", of: "all")] }

extension Mobile {
    func automation(_ kind: String, _ workspace: String) {
        let name = space(workspace)?.text("name") ?? ""
        let title = titles[kind] ?? ""
        layers.dialog(name.isEmpty ? title : tr("「{name}」の{title}", ["name": name, "title": title]), width: u(560)) { [self] _ in
            Automation(m: self, kind: kind, workspace: workspace, picker: false).padding(.bottom, s(1))
        }
    }

    func drop(_ kind: String, _ id: String) {
        act("drop", ["kind": kind, "id": id])
    }
}

struct Beside: Layout {
    let lead: CGFloat
    let gap: CGFloat
    let least: CGFloat
    var drop: CGFloat = 0
    var level = false

    private func drops(_ wide: CGFloat, _ items: Subviews) -> (CGFloat, CGFloat) {
        guard level else { return (drop, 0) }
        let name = items[0].dimensions(in: ProposedViewSize(width: lead, height: nil))
        let value = items[1].dimensions(in: ProposedViewSize(width: wide - lead - gap, height: nil))
        let (first, second) = (name[VerticalAlignment.firstTextBaseline], value[VerticalAlignment.firstTextBaseline])
        guard first < name.height, second < value.height else { return (drop, 0) }
        return (max(0, second - first), max(0, first - second))
    }

    private func parted(_ wide: CGFloat) -> Bool { wide - lead - gap >= least }

    private func width(_ proposal: ProposedViewSize, _ items: Subviews) -> CGFloat {
        if let wide = proposal.width, wide.isFinite { return wide }
        return lead + gap + items[1].sizeThatFits(.unspecified).width
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard subviews.count == 2 else { return .zero }
        let wide = width(proposal, subviews)
        if parted(wide) {
            let left = subviews[0].sizeThatFits(ProposedViewSize(width: lead, height: nil))
            let right = subviews[1].sizeThatFits(ProposedViewSize(width: wide - lead - gap, height: nil))
            let (down, under) = drops(wide, subviews)
            return CGSize(width: wide, height: max(left.height + down, right.height + under))
        }
        let whole = ProposedViewSize(width: wide, height: nil)
        return CGSize(width: wide, height: subviews[0].sizeThatFits(whole).height + s(1) + subviews[1].sizeThatFits(whole).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        if parted(bounds.width) {
            let (down, under) = drops(bounds.width, subviews)
            subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.minY + down), anchor: .topLeading, proposal: ProposedViewSize(width: lead, height: nil))
            let right = CGPoint(x: bounds.minX + lead + gap, y: bounds.minY + under)
            subviews[1].place(at: right, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width - lead - gap, height: nil))
            return
        }
        let whole = ProposedViewSize(width: bounds.width, height: nil)
        subviews[0].place(at: bounds.origin, anchor: .topLeading, proposal: whole)
        let below = bounds.minY + subviews[0].sizeThatFits(whole).height + s(1)
        subviews[1].place(at: CGPoint(x: bounds.minX, y: below), anchor: .topLeading, proposal: whole)
    }
}

struct Lined<Content: View>: View {
    private let name: String
    private let content: Content
    @Environment(\.look) private var look

    init(_ name: String, @ViewBuilder content: () -> Content) {
        self.name = name
        self.content = content()
    }

    var body: some View {
        let _ = look
        Beside(lead: u(88), gap: s(2), least: u(100), level: true) {
            Quiet(name, size: Size.SM).padding(.top, s(1))
            ZStack(alignment: .topLeading) { content }
        }
    }
}

struct Typed: View {
    private let value: String
    private let hint: String
    private let tip: String
    private let tag: String
    private let lines: Int
    private let small: Bool
    private let mono: Bool
    private let kind: UIKeyboardType
    private let focus: Focus?
    private let all: Bool
    private let must: Bool
    private let high: CGFloat?
    private let put: (String) -> Void
    @State private var text: String
    @State private var loaded: String

    init(
        _ value: String, hint: String = "", tip: String, tag: String, lines: Int = 1, small: Bool = true, mono: Bool = false,
        kind: UIKeyboardType = .default, focus: Focus? = nil, all: Bool = false, must: Bool = false, high: CGFloat? = nil, put: @escaping (String) -> Void
    ) {
        self.value = value
        self.hint = hint
        self.tip = tip
        self.tag = tag
        self.lines = lines
        self.small = small
        self.mono = mono
        self.kind = kind
        self.focus = focus
        self.all = all
        self.must = must
        self.high = high
        self.put = put
        _text = State(initialValue: value)
        _loaded = State(initialValue: value)
    }

    var body: some View {
        entry.onChange(of: value) { next in
            if text == loaded { text = next }
            loaded = next
        }
    }

    private var entry: some View {
        Entry(
            text, hint: hint, tip: tip, tag: tag, small: small, mono: mono, focus: focus, all: all, kind: kind, lines: lines,
            most: high.map { Int(($0 - s(3)) / rem(1.25)) }, high: high ?? 0, leave: save, done: lines > 1 ? nil : { dismissKeyboard() }
        ) { text = $0 }
    }

    private func save() {
        guard text != loaded else { return }
        let next = lines > 1 ? text : text.trimmingCharacters(in: .whitespacesAndNewlines)
        if must && next.isEmpty {
            text = value
            loaded = value
            return
        }
        loaded = text
        put(next)
    }
}

struct Fold: View {
    let open: Bool
    @Environment(\.look) private var look

    init(_ open: Bool) { self.open = open }

    var body: some View {
        let _ = look
        Icon(open ? "chevron-down" : "chevron-right", size: rem(0.875), tint: C.mutedText)
    }
}

func roomy(_ least: CGFloat) -> CGFloat { Look.big ? letters(Size.BASE) * 8 : least }

struct Shared: Layout {
    let gap: CGFloat
    let least: CGFloat

    private func parted(_ wide: CGFloat, _ trail: CGSize) -> Bool { trail.width == 0 || wide - gap - trail.width >= least }

    private func room(_ wide: CGFloat, _ trail: CGSize) -> CGFloat {
        trail.width == 0 || !parted(wide, trail) ? wide : wide - gap - trail.width
    }

    private func width(_ proposal: ProposedViewSize, _ items: Subviews, _ trail: CGSize) -> CGFloat {
        if let wide = proposal.width, wide.isFinite { return wide }
        return items[0].sizeThatFits(.unspecified).width + gap + trail.width
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard subviews.count == 2 else { return .zero }
        let trail = subviews[1].sizeThatFits(.unspecified)
        let wide = width(proposal, subviews, trail)
        let head = subviews[0].sizeThatFits(ProposedViewSize(width: room(wide, trail), height: nil))
        return CGSize(width: wide, height: parted(wide, trail) ? max(head.height, trail.height) : head.height + trail.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let trail = subviews[1].sizeThatFits(.unspecified)
        let whole = ProposedViewSize(width: room(bounds.width, trail), height: nil)
        let right = CGPoint(x: bounds.maxX, y: parted(bounds.width, trail) ? bounds.midY : bounds.maxY)
        subviews[1].place(at: right, anchor: parted(bounds.width, trail) ? .trailing : .bottomTrailing, proposal: .unspecified)
        if parted(bounds.width, trail) { subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: whole) }
        else { subviews[0].place(at: bounds.origin, anchor: .topLeading, proposal: whole) }
    }
}

struct Folding<Head: View, Trail: View, Inside: View>: View {
    private let tag: String
    private let first: Bool
    private let open: Bool
    private let top: CGFloat
    private let turn: () -> Void
    private let head: Head
    private let trail: Trail
    private let inside: Inside
    @Environment(\.look) private var look

    init(
        _ tag: String, first: Bool, open: Bool, top: CGFloat = s(1), turn: @escaping () -> Void, @ViewBuilder head: () -> Head, @ViewBuilder trail: () -> Trail,
        @ViewBuilder inside: () -> Inside
    ) {
        self.tag = tag
        self.first = first
        self.open = open
        self.top = top
        self.turn = turn
        self.head = head()
        self.trail = trail()
        self.inside = inside()
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            Shared(gap: s(1), least: roomy(u(60))) {
                HStack(spacing: s(2)) {
                    Fold(open)
                    head
                }
                HStack(spacing: s(1)) { trail }
            }
            .padding(.horizontal, s(3)).padding(.vertical, s(0.5))
            .frame(minHeight: u(36))
            .press(tag, active: C.muted, state: .folds(open)) {
                dismissKeyboard()
                withAnimation(quint(0.2)) { turn() }
            }
            Unfold(open) { inside.wide().padding(EdgeInsets(top: top, leading: s(3), bottom: s(3), trailing: s(3))) }
        }
        .padding(.top, first ? 0 : 1)
        .background(open ? C.accent.opacity(0.4) : Color.clear)
        .overlay(alignment: .top) { if !first { Rule() } }
    }
}

struct Unfold<Inside: View>: View {
    private let open: Bool
    private let inside: () -> Inside

    init(_ open: Bool, @ViewBuilder inside: @escaping () -> Inside) {
        self.open = open
        self.inside = inside
    }

    var body: some View {
        ZStack(alignment: .top) {
            if open { inside().wide().transition(.opacity) }
        }
        .wide()
        .clipShape(Rectangle().inset(by: -s(2)))
    }
}

struct Automation: View {
    @ObservedObject var m: Mobile
    let kind: String
    let picker: Bool
    @State private var scope: String
    @State private var open = ""
    @State private var focus = Focus()
    @Environment(\.look) private var look

    init(m: Mobile, kind: String, workspace: String, picker: Bool) {
        self.m = m
        self.kind = kind
        self.picker = picker
        _scope = State(initialValue: workspace)
    }

    private var place: String? { scope.isEmpty ? nil : scope }

    var body: some View {
        let _ = look
        Reading(m, screen("auto", ["kind": kind, "workspace": place])) { shown in
            VStack(alignment: .leading, spacing: s(2)) {
                top(shown)
                list(shown.rows("rows"), shown.rows("lost"))
            }
        }
    }

    private func top(_ shown: Record) -> some View {
        let chosen = shown.obj("scope")
        return Shared(gap: s(1), least: roomy(u(120))) {
            HStack(spacing: 0) {
                if picker && !chosen.isEmpty {
                    Central(chosen.text("name"), tag: "\(kind)-scope", tip: tr("ワークスペース"), wide: true) { rect in
                        m.setMenu(rect, chosen.rows("menu")) { next in
                            dismissKeyboard()
                            open = ""
                            scope = next.text("scope")
                        }
                    }
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: s(1)) {
                if !shown.text("import").isEmpty {
                    Btn(shown.text("import"), "upload", fill: .ghost, size: .s, tag: "\(kind)-import", whole: true) {
                        dismissKeyboard()
                        let place = self.place
                        Picker.files(m, many: true, original: true) { m.importRules($0, place) }
                    }
                }
                Btn(icon: "plus", fill: .ghost, size: .s, tip: shown.text("add"), tag: "\(kind)-add", run: add)
            }
        }
    }

    @ViewBuilder private func list(_ rows: [Record], _ lost: [Record]) -> some View {
        if !rows.isEmpty || !lost.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(rows, id: \.selfID) { row in
                    let id = row.selfID
                    AutoRow(
                        m: m, kind: kind, row: row, workspace: scope, first: id == rows.first?.selfID, open: open == id, focus: focus
                    ) { open = open == id ? "" : id }
                }
                ForEach(Array(lost.indices), id: \.self) { index in Lost(m: m, row: lost[index], first: rows.isEmpty && index == 0) }
            }
            .panel(.clear, C.border, Round.md)
        }
    }

    private func add() {
        dismissKeyboard()
        m.act("make", ["kind": kind, "workspace": place]) { made in
            open = made.selfID
            focus.request()
        }
    }
}

private struct Lost: View {
    @ObservedObject var m: Mobile
    let row: Record
    let first: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Icon("trash", size: rem(0.875), tint: C.mutedText)
            Quiet(row.text("name"), size: Size.SM, lines: 1).wide()
            Btn(icon: "rotate-ccw", fill: .ghost, size: .xs, tip: tr("戻す"), tag: "restore:\(row.text("name"))") { m.act(row.obj("act")) }
        }
        .padding(.horizontal, s(3))
        .frame(minHeight: u(36))
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule() } }
    }
}

private struct AutoRow: View {
    @ObservedObject var m: Mobile
    let kind: String
    let row: Record
    let workspace: String
    let first: Bool
    let open: Bool
    let focus: Focus
    let turn: () -> Void
    @Environment(\.look) private var look

    private var id: String { row.selfID }
    private var on: Bool { row.flag("enabled") }

    var body: some View {
        let _ = look
        Folding("\(kind):\(id)", first: first, open: open, top: kind == "rule" ? 0 : s(1), turn: turn) {
            head
        } trail: {
            state
            if row.flag("run") { run }
            if open && !row.flag("fixed") { Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("削除"), tag: "\(kind)-delete:\(id)") { m.drop(kind, id) } }
            else { Color.clear.frame(width: TOUCH, height: TOUCH) }
        } inside: {
            VStack(alignment: .leading, spacing: s(2)) {
                ForEach(row.rows("fields"), id: \.selfID) { field in AutoField(m: m, row: field, tag: "\(kind)-\(field.selfID)", tall: kind == "rule") }
            }
        }
    }

    @ViewBuilder private var head: some View {
        if open && !row.flag("fixed") {
            Typed(row.text("name"), tip: row.text("tip"), tag: "\(kind)-name", small: false, focus: focus, all: true, must: true) { next in
                m.act("put", ["kind": kind, "id": id, "key": "name", "value": next])
            }
            .padding(.leading, u(-8)).padding(.trailing, s(1))
        } else {
            Wrap(gap: s(2), gapY: 0) {
                if row.flag("fixed") { Icon("folder", size: rem(0.875), tint: C.mutedText) }
                Txt(row.text("name"), color: on ? nil : C.mutedText)
                if !row.text("note").isEmpty { Quiet(row.text("note"), lines: 1) }
            }
            .wide()
        }
    }

    private var state: some View {
        let state = row.obj("state")
        return Btn(
            state.text("text"), fill: .ghost, size: .xs, tip: state.text("tip"), tag: "\(kind)-state:\(id)", tint: on ? nil : C.mutedText, more: true,
            place: { m.setMenu($0, state.rows("menu")) { _ in } }
        )
        .fixedSize()
    }

    @ViewBuilder private var run: some View {
        if m.talks.values.contains(where: { $0.running && $0.routine == id }) {
            Shimmer(tr("実行中")).fixedSize()
        } else {
            Btn(icon: "play", fill: .ghost, size: .xs, tip: tr("今すぐ実行"), tag: "routine-run:\(id)") {
                dismissKeyboard()
                m.runRoutine(row.text("bot"), id, workspace)
            }
        }
    }
}

struct AutoField: View {
    @ObservedObject var m: Mobile
    let row: Record
    let tag: String
    var tall = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if row.text("name").isEmpty { control } else { Lined(row.text("name")) { control } }
    }

    @ViewBuilder private var control: some View {
        switch row.text("look") {
        case "menu": menu
        case "words":
            if row.flag("quiet") { Quiet(row.text("value")).wide() } else { Txt(row.text("value")).wide() }
        case "text": Typed(row.text("value"), hint: row.text("hint"), tip: row.text("name"), tag: tag) { m.put(row, $0) }
        case "area":
            Typed(row.text("value"), hint: row.text("hint"), tip: row.text("name"), tag: tag, lines: tall ? 2 : 3, small: !tall, high: tall ? u(120) : nil) { m.put(row, $0) }
        case "urls": Added(m: m, row: row, tag: tag, most: u(220)) { urls }
        case "tags": Added(m: m, row: row, tag: tag, most: u(168)) { tags }
        case "files": Kept(m: m, row: row, tag: tag)
        default: Added(m: m, row: row, tag: tag, most: .infinity) { subtasks }
        }
    }

    private var menu: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Wrap(gap: s(2), gapY: s(1)) {
                MenuFace(row, tag) { m.setMenu($0, row.rows("menu")) { _ in } }
                if !row.text("note").isEmpty { Quiet(row.text("note"), size: Size.SM) }
            }
            ForEach(Array(row.rows("roles").indices), id: \.self) { index in
                let role = row.rows("roles")[index]
                HStack(spacing: s(2)) {
                    Txt(role.text("name"), lines: 1)
                    Btn(
                        role.text("text"), "users", fill: .ghost, size: .xs, tip: tr("{name} の役", ["name": role.text("name")]), tag: "\(tag)-role:\(role.text("name"))",
                        more: true, place: { m.setMenu($0, role.rows("menu")) { _ in } }
                    )
                }
            }
        }
    }

    private func drop(_ value: Any) { m.put(row.with(["field": "\(row.selfID).remove"]), value) }

    @ViewBuilder private var urls: some View {
        ForEach(row.rows("rows"), id: \.selfID) { url in
            Limit(max: u(260)) {
                HStack(spacing: s(1)) {
                    Icon(url.text("icon"), size: rem(0.875))
                    Txt(url.text("text"), lines: 1)
                    RemoveX(tr("URL を外す"), tag: "\(tag)-remove:\(url.selfID)") { drop(url.selfID) }
                }
                .padding(.leading, s(2)).padding(.trailing, s(0.5)).padding(.vertical, s(0.5))
                .panel(C.raised, C.border, Round.md)
            }
        }
    }

    @ViewBuilder private var tags: some View {
        if !row.text("note").isEmpty { Quiet(row.text("note"), size: Size.SM) }
        ForEach(row.rows("rows"), id: \.selfID) { label in
            HStack(spacing: s(0.5)) {
                Txt(label.text("text"), color: C.secondaryText, lines: 1)
                RemoveX(tr("ラベル「{name}」を外す", ["name": label.text("text")]), tag: "\(tag)-remove:\(label.selfID)") { drop(label.selfID) }
            }
            .padding(.leading, s(2.5)).padding(.trailing, s(0.5)).padding(.vertical, s(0.5))
            .background(Capsule(style: .circular).fill(C.secondary))
        }
        if let reset = row.maybe("reset") {
            Btn(reset.text("name"), fill: .ghost, size: .xs, tag: "\(tag)-reset") { m.act(reset.obj("act")) }
        }
    }

    @ViewBuilder private var subtasks: some View {
        let rows = row.rows("rows")
        ForEach(Array(rows.indices), id: \.self) { index in
            HStack(spacing: s(2)) {
                Icon("circle", size: rem(0.875), tint: C.mutedText)
                Txt(rows[index].text("text"), lines: 1).wide()
                RemoveX(tr("サブタスク「{name}」を外す", ["name": rows[index].text("text")]), tag: "\(tag)-remove:\(index)") { drop(index) }
            }
            .wide()
        }
    }
}

struct MenuFace: View {
    private let row: Record
    private let tag: String
    private let place: (CGRect) -> Void
    @Environment(\.look) private var look

    init(_ row: Record, _ tag: String, place: @escaping (CGRect) -> Void) {
        self.row = row
        self.tag = tag
        self.place = place
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            if let face = row.maybe("face") { Face(face, rem(1)) } else { Icon(row.text("icon"), size: rem(0.875), tint: C.mutedText) }
            Txt(row.text("text"), lines: 1, leading: 1.25)
            Icon("chevron-down", size: rem(0.875), tint: C.mutedText)
        }
        .padding(.horizontal, s(2) + 1)
        .frame(minHeight: rem(1.5))
        .press(tag, label: "\(row.text("name")): \(row.text("text"))", base: C.raised, active: C.pressed, corner: Round.md, at: place)
        .overlay(Frame(color: C.input, corner: Round.md))
    }
}

private struct Added<Content: View>: View {
    @ObservedObject private var m: Mobile
    private let row: Record
    private let tag: String
    private let most: CGFloat
    private let content: Content
    @State private var text = ""

    init(m: Mobile, row: Record, tag: String, most: CGFloat, @ViewBuilder content: () -> Content) {
        self.m = m
        self.row = row
        self.tag = tag
        self.most = most
        self.content = content()
    }

    var body: some View {
        if most.isFinite {
            Wrap(gap: s(1.5)) {
                content
                input.frame(width: most)
            }
        } else {
            VStack(alignment: .leading, spacing: s(1)) {
                content
                input
            }
        }
    }

    private var input: some View {
        Entry(text, hint: row.text("hint"), tag: tag, small: true, kind: row.text("look") == "urls" ? .URL : .default, leave: add, done: add) { text = $0 }
    }

    private func add() {
        let next = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !next.isEmpty else { return }
        text = ""
        m.put(row, next)
    }
}

private struct Kept: View {
    @ObservedObject var m: Mobile
    let row: Record
    let tag: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let schedule = row.text("schedule")
        VStack(alignment: .leading, spacing: s(1)) {
            ForEach(row.rows("rows"), id: \.selfID) { file in
                HStack(spacing: s(2)) {
                    Txt(file.text("text"), lines: 1).wide()
                    Quiet(file.text("size"), lines: 1).fixedSize()
                    Btn(tr("外す"), fill: .ghost, size: .xs, tip: tr("「{name}」を外す", ["name": file.text("text")]), tag: "\(tag)-remove:\(file.selfID)") {
                        m.detach(file.selfID, schedule, schedule: true)
                    }
                }
            }
            Btn(tr("ファイルを添付"), "paperclip", fill: .ghost, size: .xs, tag: "\(tag)-add") {
                Picker.files(m, many: true) { m.attach($0, schedule, schedule: true) }
            }
        }
        .wide()
    }
}

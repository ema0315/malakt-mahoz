import SwiftUI
import UIKit

extension Mobile {
    func setMenu(_ at: CGRect, _ rows: [Record], _ set: @escaping (Record) -> Void) { layers.menu(at, choices(rows, set)) }

    func pickDate(_ at: CGRect, _ id: String, _ field: String, _ value: String) {
        layers.popup(at, edge: u(8)) { [self] layer in
            DatePopover(m: self, value: value, about: ["task": id, "field": field]) { [self] next in
                act("date", ["id": id, "field": field, "value": next])
                if next.isEmpty { layers.close(layer) }
            }
        }
    }

    func pickDate(_ at: CGRect, _ value: String, _ about: Record = [:], change: @escaping (String) -> Void) {
        layers.popup(at, edge: u(8)) { [self] layer in
            DatePopover(m: self, value: value, about: about) { [self] next in
                change(next)
                if next.isEmpty { layers.close(layer) }
            }
        }
    }

    func pickEstimate(_ at: CGRect, _ id: String, _ value: String) {
        layers.popup(at, edge: u(8)) { [self] layer in EstimatePopover(m: self, layer: layer, id: id, value: value) }
    }

    func spaceIcon(_ id: String) {
        guard let space = space(id) else { return }
        let name = palette.first { $0.1 == space.text("tint") }?.0 ?? ""
        iconDialog(tr("「{name}」のアイコン", ["name": space.text("name")]), space.text("icon"), name) { [self] icon, color in
            act("workspace_icon", ["id": id, "icon": icon, "color": color.isEmpty ? nil : color])
        }
    }

    func iconDialog(_ title: String, _ icon: String, _ color: String, change: @escaping (String, String) -> Void) {
        layers.dialog(title, width: 540, tall: true, bare: true) { [self] _ in IconPicker(self, icon, color, change: change) }
    }

    func moveTasks(_ ids: [String], done: @escaping () -> Void = {}) {
        layers.dialog(tr("タスクを移動")) { [self] layer in
            Reading(self, screen("places")) { [self] places in
                VStack(alignment: .leading, spacing: s(0.5)) {
                    ForEach(places.rows("rows"), id: \.selfID) { place in
                        PlaceRow(place) { [self] in
                            layers.close(layer)
                            act("move", ["ids": ids, "workspace": place.selfID.isEmpty ? nil : place.selfID]) { [self] _ in
                                window.picked = []
                                done()
                            }
                        }
                    }
                }
            }
        }
    }

    func linkTask(_ id: String) {
        layers.dialog(tr("ほかのワークスペースと同期")) { [self] layer in
            Reading(self, screen("linkable", ["id": id])) { [self] places in
                Linkable(places: places.rows("rows")) { [self] place in
                    layers.close(layer)
                    act("link", ["id": id, "workspace": place])
                }
            }
        }
    }

    func bulkDue(_ ids: [String]) { layers.dialog(tr("期限をまとめて変更")) { [self] in BulkDue(m: self, layer: $0, ids: ids) } }

    func bulkPeople(_ ids: [String]) { layers.dialog(tr("担当者をまとめて変更")) { [self] in BulkPeople(m: self, layer: $0, ids: ids) } }

    func bulkLabels(_ ids: [String]) { layers.dialog(tr("ラベルをまとめて変更")) { [self] in BulkLabels(m: self, layer: $0, ids: ids) } }

    func spaceSettings(_ id: String) {
        guard let name = space(id)?.text("name") else { return }
        layers.dialog(tr("「{name}」の設定", ["name": name]), bare: true) { [self] layer in
            Reading(self, screen("space", ["id": id])) { [self] shown in SpaceForm(self, layer, id, shown) }
        }
    }

    func tickets(_ id: String) {
        layers.dialog(tr("完了チケット")) { [self] _ in
            Reading(self, screen("tickets", ["id": id])) { [self] shown in Tickets(m: self, id: id, shown: shown) }
        }
    }

    func notices() {
        layers.dialog(tr("通知"), bare: true) { [self] layer in
            Reading(self, screen("notices")) { [self] shown in Notices(m: self, layer: layer, shown: shown) }
        }
    }

    func unfinished() {
        layers.dialog(tr("書きかけ"), bare: true) { [self] layer in Unfinished(m: self, drafts: drafts, layer: layer) }
    }

    func history(_ id: String) {
        layers.dialog(tr("変更履歴"), width: u(600), bare: true) { [self] _ in Reading(self, screen("history", ["id": id])) { History(shown: $0) } }
    }

    func changeStatus(_ id: String) {
        layers.dialog(tr("状態を変更")) { [self] layer in
            Reading(self, screen("task", ["id": id])) { [self] task in ChangeStatus(self, layer, id, task) }
        }
    }

    func stats(_ scope: String) {
        let title: String
        switch scope {
        case "all": title = tr("すべてのタスクの統計")
        case "unfiled": title = tr("未所属のタスクの統計")
        default: title = tr("「{name}」の統計", ["name": space(scope)?.text("name") ?? ""])
        }
        layers.dialog(title, width: u(760)) { [self] _ in Stats(m: self, scope: scope) }
    }
}

private struct DatePopover: View {
    let m: Mobile
    let about: Record
    let change: (String) -> Void
    @State private var now: String

    init(m: Mobile, value: String, about: Record, change: @escaping (String) -> Void) {
        self.m = m
        self.about = about
        self.change = change
        _now = State(initialValue: value)
    }

    var body: some View {
        Popover(most: u(340), pad: s(2)) {
            DatePicker(m, now, about) { next in
                now = next
                change(next)
            }
        }
    }
}

struct DatePicker: View {
    private let m: Mobile
    private let value: String
    private let about: Record
    private let clear: Bool
    private let change: (String) -> Void
    @State private var date: String?
    @State private var time: String?
    @State private var month: String?
    @Environment(\.look) private var look

    init(_ m: Mobile, _ value: String, _ about: Record = [:], clear: Bool = true, change: @escaping (String) -> Void) {
        self.m = m
        self.value = value
        self.about = about
        self.clear = clear
        self.change = change
    }

    private var day: String { String(value.prefix(10)).replacingOccurrences(of: "-", with: "/") }
    private var clock: String { String(value.dropFirst(11)) }

    private var ask: Record {
        screen("days", ["value": value, "date": date ?? day, "time": time ?? clock, "month": month]).merged(about)
    }

    var body: some View {
        let _ = look
        Reading(m, ask) { days in
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: s(3)) {
                    typed(days)
                    Wrap(gap: s(1.5)) {
                        ForEach(days.rows("quick"), id: \.name) { day in
                            Pill(day.text("name"), day.flag("on")) {
                                month = nil
                                change(day.text("value"))
                            }
                        }
                    }
                    VStack(alignment: .leading, spacing: 0) {
                        head(days)
                        grid(days).padding(.top, s(1))
                        notes(days)
                    }
                    times(days)
                }
                if clear { ClearRow { change("") }.padding(.top, s(2)) }
            }
            .wide()
        }
        .onChange(of: value) { _ in
            date = nil
            time = nil
        }
    }

    private func apply(_ days: Record) {
        let typed = (date ?? "").trimmingCharacters(in: .whitespaces).isEmpty ? "" : days.text("typed")
        let timed = (time ?? "").trimmingCharacters(in: .whitespaces).isEmpty ? "" : days.text("typedTime")
        if !typed.isEmpty { change(typed) } else if !timed.isEmpty { change(timed) }
    }

    private func typed(_ days: Record) -> some View {
        HStack(alignment: .top, spacing: s(2)) {
            VStack(alignment: .leading, spacing: s(1)) {
                FieldLabel(tr("日付"))
                Entry(date ?? day, tip: tr("日付"), tag: "date", small: true, kind: .numbersAndPunctuation, done: { apply(days) }) { date = $0 }
                Hint(hint: days.obj("dateHint"))
            }
            VStack(alignment: .leading, spacing: s(1)) {
                FieldLabel(tr("時刻（任意）"))
                Entry(time ?? clock, tip: tr("時刻"), tag: "time", small: true, enabled: !value.isEmpty, kind: .numbersAndPunctuation, done: { apply(days) }) { time = $0 }
                Hint(hint: days.obj("timeHint"))
            }
            .frame(width: u(128))
        }
    }

    private func head(_ days: Record) -> some View {
        Wrap(gap: s(1)) {
            HStack(spacing: s(0.5)) {
                Txt(days.text("title"), bold: true, lines: 1)
                Icon("chevron-down", size: rem(0.875), tint: C.mutedText)
            }
            .padding(.leading, s(2)).padding(.trailing, s(1.5))
            .frame(minHeight: s(8))
            .press("month", corner: Round.md, at: { rect in
                m.layers.menu(rect, days.rows("months").map { row in Choice(row.text("name"), "", row.flag("on")) { month = row.text("value") } })
            })
            Push()
            HStack(spacing: s(1)) {
                Plain(tr("今日")) { _ in month = days.text("now") }
                Turn(icon: "chevron-left", tip: tr("前の月")) { month = days.text("before") }
                Turn(icon: "chevron-right", tip: tr("次の月")) { month = days.text("after") }
            }
        }
    }

    private func grid(_ days: Record) -> some View {
        let names = days.strings("weekdays")
        let cells = days.rows("days")
        return VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(Array(names.indices), id: \.self) { at in
                    Txt(names[at], size: Size.XS, color: at == 0 ? sunday : at == 6 ? saturday : C.mutedText, bold: true, align: .center).wide(.center).padding(.vertical, s(1))
                }
            }
            ForEach(Array(stride(from: 0, to: cells.count, by: 7)), id: \.self) { from in
                HStack(spacing: 0) {
                    ForEach(from..<min(from + 7, cells.count), id: \.self) { at in
                        let day = cells[at]
                        let first = !day.flag("band") || at == from || !cells[at - 1].flag("band")
                        let last = !day.flag("band") || at == from + 6 || !cells[at + 1].flag("band")
                        DayCell(day: day, first: first, last: last) { change(day.text("value")) }
                    }
                }
            }
        }
    }

    @ViewBuilder private func notes(_ days: Record) -> some View {
        let holidays = days.rows("holidays")
        let legend = days.rows("legend")
        ZStack(alignment: .topLeading) {
            if holidays.isEmpty { Quiet(days.text("noHoliday")) } else {
                Wrap(gap: s(3), gapY: s(0.5)) {
                    ForEach(Array(holidays.indices), id: \.self) { at in
                        HStack(spacing: s(1)) {
                            Txt(holidays[at].text("day"), size: Size.XS, color: sunday, bold: true)
                            Txt(holidays[at].text("name"), size: Size.XS)
                        }
                    }
                }
            }
        }
        .padding(.top, s(1.5))
        if !legend.isEmpty {
            Wrap(gap: s(3), gapY: 0) {
                ForEach(legend, id: \.name) { mark in
                    HStack(spacing: s(1)) {
                        if mark.text("kind") == "base" { Capsule(style: .circular).fill(C.primary).frame(width: s(3), height: s(0.5)) }
                        else { RoundedRectangle(cornerRadius: s(0.5), style: .circular).fill(C.accent).frame(width: s(3), height: u(10)) }
                        Quiet(mark.text("name"))
                    }
                }
            }
            .padding(.top, s(1))
        }
    }

    private func times(_ days: Record) -> some View {
        Wrap(gap: s(1.5)) {
            FieldLabel(tr("時刻")).padding(.trailing, s(0.5))
            ForEach(days.rows("times"), id: \.name) { at in Pill(at.text("name"), at.flag("on"), enabled: !at.isNull("value")) { change(at.text("value")) } }
        }
        .wide().padding(.top, s(2.5)).topLine()
    }
}

private struct ClearRow: View {
    let run: () -> Void

    var body: some View { Plain(tr("クリア")) { _ in run() }.wide().padding(.top, s(2)).topLine() }
}

private struct Turn: View {
    let icon: String
    let tip: String
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Icon(icon, size: grip(rem(0.875)), tint: C.foreground)
            .frame(width: TOUCH, height: TOUCH)
            .press(tip, label: tip, base: C.raised, active: C.pressed, corner: Round.md, run: run)
            .overlay(Frame(color: C.input, corner: Round.md))
    }
}

private var sunday: Color { hex(Look.dark ? "#f58f9c" : "#be3348") }
private var saturday: Color { hex(Look.dark ? "#8cc6f0" : "#2b67a3") }

private struct Hint: View {
    let hint: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Txt(hint.text("text"), size: Size.XS, color: C.tone(hint.text("tone")), bold: hint.text("tone") == "danger").frame(minHeight: s(4))
    }
}

private struct DayCell: View {
    let day: Record
    let first: Bool
    let last: Bool
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let on = day.flag("on")
        let other = day.flag("other")
        let left = first ? Round.md : 0, right = last ? Round.md : 0
        let tone = day.text("tone")
        let ink = tone == "danger" ? sunday : tone == "info" ? saturday : C.foreground
        Txt(day.text("day"), color: on ? C.primaryText : ink, bold: on || other, lines: 1)
            .frame(maxWidth: .infinity)
            .frame(minHeight: s(8))
            .overlay(alignment: .topTrailing) {
                if !day.text("holiday").isEmpty {
                    Circle().fill(on ? C.primaryText : sunday).frame(width: s(1.5), height: s(1.5))
                        .padding(.top, s(1)).padding(.trailing, u(6)).allowsHitTesting(false)
                }
            }
            .overlay(alignment: .bottom) {
                if day.flag("base") {
                    Capsule(style: .circular).fill(on ? C.primaryText : C.primary).frame(height: s(0.5))
                        .padding(.horizontal, s(2)).padding(.bottom, s(1)).allowsHitTesting(false)
                }
            }
            .press("day:\(String(day.text("value").prefix(10)))", label: String(day.text("value").prefix(10)), base: on ? C.primaryFill : .clear, active: C.pressed, corner: Round.md, on: on, run: run)
            .overlay { if day.flag("today") { Frame(color: on ? C.primaryText.opacity(0.8) : C.foreground.opacity(0.6), corner: Round.md, width: 2) } }
            .opacity(day.flag("out") && !on ? 0.45 : 1)
            .padding(1)
            .background(other ? C.accent : day.flag("band") ? C.accent.opacity(0.5) : .clear)
            .clipShape(Corners(left, right, right, left))
    }
}

private struct EstimatePopover: View {
    @ObservedObject var m: Mobile
    let layer: MenuLayer
    let id: String
    @State private var text: String
    @State private var kept: String
    @Environment(\.look) private var look

    init(m: Mobile, layer: MenuLayer, id: String, value: String) {
        self.m = m
        self.layer = layer
        self.id = id
        _text = State(initialValue: value)
        _kept = State(initialValue: value)
    }

    var body: some View {
        let _ = look
        Popover(most: u(320), pad: s(2)) {
            Reading(m, screen("estimate", ["text": text])) { shown in
                VStack(alignment: .leading, spacing: s(3)) {
                    VStack(alignment: .leading, spacing: s(1)) {
                        Entry(
                            text, tip: tr("予想工数"), tag: "estimate", small: true, leave: { if shown.flag("readable") { save(text) } }, done: { done(shown) }
                        ) { text = $0 }
                        Hint(hint: shown.obj("hint"))
                    }
                    Wrap(gap: s(1.5)) {
                        ForEach(shown.rows("common"), id: \.name) { time in Pill(time.text("name"), time.flag("on")) { save(time.text("name")) } }
                    }
                    HStack(alignment: .top, spacing: s(2)) { ForEach(shown.rows("units"), id: \.name) { unit($0) } }
                        .padding(.top, s(2.5)).topLine()
                    ClearRow {
                        save("")
                        m.layers.close(layer)
                    }
                }
                .wide()
            }
        }
    }

    private func unit(_ unit: Record) -> some View {
        let name = unit.text("name")
        let count = unit.int("count")
        return VStack(spacing: s(0.5)) {
            FieldLabel(name)
            HStack(spacing: s(0.5)) {
                Btn(icon: "minus", fill: .ghost, size: .xs, tip: tr("{name}を減らす", ["name": name]), enabled: count > 0) { save(unit.text("less")) }
                Txt(String(count), color: count == 0 ? C.mutedText : nil, align: .center).frame(minWidth: u(22))
                Btn(icon: "plus", fill: .ghost, size: .xs, tip: tr("{name}を増やす", ["name": name])) { save(unit.text("more")) }
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func done(_ shown: Record) {
        guard shown.flag("readable") else { return }
        save(text)
        m.layers.close(layer)
    }

    private func save(_ next: String) {
        text = next
        guard next != kept else { return }
        kept = next
        m.act("estimate", ["id": id, "text": next])
    }
}

let palette: [(String, String)] = [
    ("red", "#e5484d"), ("orange", "#f76b15"), ("yellow", "#d99a00"), ("green", "#30a46c"),
    ("teal", "#12a594"), ("blue", "#3e63dd"), ("purple", "#8e4ec6"), ("pink", "#d6409f"),
]

func hexOf(_ color: String) -> Color { palette.first { $0.0 == color }.map { hex($0.1) } ?? C.foreground }

struct IconPicker: View {
    private let m: Mobile
    private let change: (String, String) -> Void
    @State private var icon: String
    @State private var color: String
    @State private var query = ""
    @State private var category: Int?
    @State private var limit = 120
    @Environment(\.look) private var look

    init(_ m: Mobile, _ icon: String, _ color: String, change: @escaping (String, String) -> Void) {
        self.m = m
        self.change = change
        _icon = State(initialValue: icon)
        _color = State(initialValue: color)
    }

    var body: some View {
        let _ = look
        Reading(m, screen("glyphs", ["q": query, "category": category, "limit": limit])) { found in
            VStack(alignment: .leading, spacing: s(3)) {
                tools(found).padding(.horizontal, s(4))
                Glyphs(names: found.strings("own") + found.strings("icons"), icon: icon, tint: hexOf(color), limit: limit, more: { limit += 120 }) {
                    pick($0, color)
                }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func tools(_ found: Record) -> some View {
        VStack(alignment: .leading, spacing: s(3)) {
            Wrap(gap: s(1)) {
                Swatch(C.foreground, color.isEmpty, tr("標準")) { pick(icon, "") }
                ForEach(found.rows("colors"), id: \.name) { row in
                    Swatch(hex(row.text("tint")), color == row.text("name"), row.text("name")) { pick(icon, row.text("name")) }
                }
            }
            Entry(query, tip: tr("アイコンを検索"), tag: "icon-search", icon: "search", clear: true) {
                query = $0
                limit = 120
            }
            Wrap(gap: s(1)) {
                ForEach(found.rows("categories"), id: \.name) { row in
                    let at = row.int("value")
                    Btn(icon: row.text("icon"), fill: .ghost, size: .l, tip: row.text("name"), on: category == at) { category = category == at ? nil : at }
                }
                Push()
                Btn(icon: "image-plus", fill: .ghost, size: .l, tip: tr("画像を追加"), run: photo)
            }
        }
    }

    private func pick(_ next: String, _ tint: String) {
        icon = next
        color = tint
        change(next, tint)
    }

    private func photo() {
        Picker.photo(m) { data, _ in
            m.run {
                guard let image = Shrink.image(data, 512)?.pngData() else { throw Failure(tr("画像を読み込めませんでした")) }
                let folder = try Folder.fresh()
                defer { Folder.remove(folder) }
                let file = folder.appendingPathComponent("icon.png")
                try image.write(to: file)
                let name = try await m.send(edit("add_icon", ["path": file.path])).text("name")
                await Art.fetch([name])
                pick(name, color)
            }
        }
    }
}

private struct Glyphs: View {
    let names: [String]
    let icon: String
    let tint: Color
    let limit: Int
    let more: () -> Void
    let pick: (String) -> Void
    @State private var ready: [String]?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Scroll(fill: true) {
            VStack(alignment: .leading, spacing: 0) {
                if let ready {
                    if ready.isEmpty { Quiet(tr("見つかりません。"), size: Size.SM) }
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: u(52), maximum: u(52)), spacing: s(1), alignment: .leading)], alignment: .leading, spacing: s(1)) {
                        ForEach(ready, id: \.self) { cell($0) }
                        if ready.count >= limit { Color.clear.frame(width: u(52), height: u(52)).id("more:\(limit)").onAppear(perform: more) }
                    }
                }
            }
            .wide()
            .padding(.horizontal, s(4))
        }
        .task(id: names) {
            await Art.fetch(names)
            if !Task.isCancelled { ready = names }
        }
    }

    private func cell(_ name: String) -> some View {
        Icon(name, size: u(36), tint: tint).frame(width: u(52), height: u(52))
            .press("icon:\(name)", label: name, corner: Round.md, on: icon == name) { pick(name) }
            .overlay(Frame(color: icon == name ? C.foreground : .clear, corner: Round.md))
    }
}

struct Swatch: View {
    private let color: Color
    private let on: Bool
    private let tip: String
    private let size: CGFloat
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ color: Color, _ on: Bool, _ tip: String, _ size: CGFloat = u(24), run: @escaping () -> Void) {
        self.color = color
        self.on = on
        self.tip = tip
        self.size = size
        self.run = run
    }

    var body: some View {
        let _ = look
        Circle().fill(color).frame(width: size, height: size).frame(width: u(40), height: u(40)).allowsHitTesting(false)
            .press("color:\(tip)", label: tip, active: C.secondaryHover, corner: Round.md, on: on, run: run)
            .overlay(Frame(color: on ? C.foreground : .clear, corner: Round.md))
    }
}

private struct Linkable: View {
    let places: [Record]
    let pick: (String) -> Void

    var body: some View {
        let same = places.filter { $0.flag("same") }
        let rest = places.filter { !$0.flag("same") }
        VStack(alignment: .leading, spacing: s(3)) {
            if places.isEmpty { Quiet(tr("同期できるワークスペースがありません。"), size: Size.SM) }
            if !same.isEmpty {
                Quiet(tr("基準日が同じ"), size: Size.SM)
                chips(same)
                if !rest.isEmpty { Quiet(tr("その他"), size: Size.SM) }
            }
            if !rest.isEmpty { chips(rest) }
        }
    }

    private func chips(_ rows: [Record]) -> some View {
        Wrap(gap: s(1)) { ForEach(rows, id: \.selfID) { place in Chip(place.text("name"), false) { pick(place.selfID) } } }
    }
}

private struct BulkDue: View {
    let m: Mobile
    let layer: DialogLayer
    let ids: [String]
    @State private var value = ""

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            DatePicker(m, value, clear: false) { value = $0 }
            Foot {
                Btn(tr("キャンセル")) { m.layers.close(layer) }
                Btn(tr("期限なしにする")) { save("") }
                Btn(tr("変更する"), fill: .primary, enabled: !value.isEmpty) { save(value) }
            }
        }
    }

    private func save(_ due: String) {
        m.layers.close(layer)
        m.act("bulk", ["ids": ids, "to": json(["due": due.isEmpty ? nil : due])])
    }
}

private struct BulkPeople: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let ids: [String]
    @State private var mode = 0
    @State private var chosen: [String] = []

    private var scope: String { m.window.place.kind == "list" ? m.window.place.id : "all" }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            HStack(spacing: s(1)) {
                Chip(tr("追加"), mode == 0) { mode = 0 }
                Chip(tr("外す"), mode == 1) { mode = 1 }
                Chip(tr("置き換え"), mode == 2) { mode = 2 }
            }
            Reading(m, screen("list", ["scope": scope, "limit": 0])) { list in
                Wrap(gap: s(1)) {
                    ForEach(list.rows("everyone"), id: \.selfID) { person in
                        let id = person.selfID
                        Chip(person.text("name"), chosen.contains(id)) {
                            if chosen.contains(id) { chosen.removeAll { $0 == id } } else { chosen.append(id) }
                        }
                    }
                }
            }
            Foot {
                Btn(tr("キャンセル")) { m.layers.close(layer) }
                Btn(tr("変更する"), fill: .primary) {
                    m.layers.close(layer)
                    m.act("bulk", ["ids": ids, "to": ["people": ["mode": mode, "ids": chosen] as Record] as Record])
                }
            }
        }
    }
}

private struct BulkLabels: View {
    let m: Mobile
    let layer: DialogLayer
    let ids: [String]
    @State private var add = true
    @State private var text = ""

    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            HStack(spacing: s(1)) {
                Chip(tr("追加"), add) { add = true }
                Chip(tr("外す"), !add) { add = false }
            }
            Entry(text, tip: tr("ラベル"), done: save) { text = $0 }
            Foot {
                Btn(tr("キャンセル")) { m.layers.close(layer) }
                Btn(tr("変更する"), fill: .primary, enabled: !blank, run: save)
            }
        }
        .holds(layer, !text.isEmpty)
    }

    private func save() {
        guard !blank else { return }
        m.layers.close(layer)
        m.act("bulk", ["ids": ids, "to": ["labels": ["add": add, "text": text] as Record] as Record])
    }
}

struct Opener<Front: View>: View {
    private let value: String
    private let icon: String
    private let tag: String
    private let run: () -> Void
    private let front: Front
    private let hug: Bool
    @Environment(\.look) private var look

    init(_ value: String, _ icon: String = "", tag: String? = nil, hug: Bool = false, run: @escaping () -> Void, @ViewBuilder front: () -> Front) {
        self.hug = hug
        self.value = value
        self.icon = icon
        self.tag = tag ?? value
        self.run = run
        self.front = front()
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            front
            if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: C.mutedText) }
            if hug { Txt(value) } else { Txt(value).wide() }
            Icon("chevron-right", size: rem(0.875), tint: C.mutedText)
        }
        .padding(.horizontal, s(Front.self == EmptyView.self ? 3 : 2) + 1)
        .frame(minHeight: s(8))
        .press(tag, active: icon.isEmpty ? C.pressed : C.muted, corner: Round.md, run: run)
        .overlay(Frame(color: C.input, corner: Round.md))
    }
}

extension Opener where Front == EmptyView {
    init(_ value: String, _ icon: String = "", tag: String? = nil, hug: Bool = false, run: @escaping () -> Void) {
        self.init(value, icon, tag: tag, hug: hug, run: run) { EmptyView() }
    }
}

struct DateField: View {
    private let value: String
    private let tag: String
    private let none: String
    private let open: (CGRect) -> Void
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    init(_ value: String, _ tag: String, none: String = tr("未設定"), open: @escaping (CGRect) -> Void) {
        self.value = value
        self.tag = tag
        self.none = none
        self.open = open
    }

    var body: some View {
        let _ = look
        Txt(value.isEmpty ? none : value.replacingOccurrences(of: "-", with: "/"), color: value.isEmpty ? C.mutedText : ink ?? C.foreground, lines: 1)
            .padding(.horizontal, s(2))
            .frame(minHeight: s(6))
            .press(tag, active: C.pressed, corner: Round.md, at: open)
    }
}

struct Part<Content: View>: View {
    private let name: String
    private let content: Content

    init(_ name: String, @ViewBuilder content: () -> Content) {
        self.name = name
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Txt(name)
            content
        }
        .wide()
    }
}

private struct SpaceForm: View {
    @ObservedObject private var m: Mobile
    private let layer: DialogLayer
    private let id: String
    private let shown: Record
    @State private var date: String
    @State private var people: [String]
    @State private var links: [String]
    @State private var kind: String
    @State private var days: String
    @State private var fixed: String
    @State private var time: String
    @State private var priority: String
    @State private var labels: String
    @State private var text: String
    @State private var folder: String
    @Environment(\.look) private var look

    init(_ m: Mobile, _ layer: DialogLayer, _ id: String, _ shown: Record) {
        self.m = m
        self.layer = layer
        self.id = id
        self.shown = shown
        let due = shown.obj("due")
        _date = State(initialValue: shown.text("date"))
        _people = State(initialValue: shown.rows("people").filter { $0.flag("on") }.map(\.selfID))
        _links = State(initialValue: shown.rows("links").filter { $0.flag("on") }.map(\.selfID))
        _kind = State(initialValue: due.text("kind"))
        _days = State(initialValue: due.text("days"))
        _fixed = State(initialValue: due.text("date"))
        _time = State(initialValue: due.text("time"))
        _priority = State(initialValue: shown.text("priority"))
        _labels = State(initialValue: shown.text("labels"))
        _text = State(initialValue: shown.text("description"))
        _folder = State(initialValue: shown.text("folder"))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(3)) {
            Scroll { form.padding(.horizontal, s(4)) }
            foot.padding(.horizontal, s(4))
        }
        .holds(layer, typed)
    }

    private var typed: Bool {
        let due = shown.obj("due")
        func on(_ rows: String) -> Set<String> { Set(shown.rows(rows).filter { $0.flag("on") }.map(\.selfID)) }
        let picked = date != shown.text("date") || Set(people) != on("people") || Set(links) != on("links") || priority != shown.text("priority")
        let dated = kind != due.text("kind") || days != due.text("days") || fixed != due.text("date") || time != due.text("time")
        let written = labels != shown.text("labels") || text != shown.text("description") || folder != shown.text("folder")
        return picked || dated || written
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            Part(tr("基準日")) { DateField(date, "space-date") { rect in m.pickDate(rect, date) { date = $0 } } }
            Rule()
            Part(tr("担当者")) {
                if shown.rows("people").isEmpty { Quiet(tr("担当者はまだいません。"), size: Size.SM) }
                Wrap(gap: s(1)) {
                    ForEach(shown.rows("people"), id: \.selfID) { row in Chip(row.text("name"), people.contains(row.selfID)) { people = turned(people, row.selfID) } }
                }
            }
            due
            Part(tr("優先度")) {
                Wrap(gap: s(1)) {
                    ForEach(shown.rows("priorities"), id: \.name) { row in Chip(row.text("name"), priority == row.text("value")) { priority = row.text("value") } }
                }
            }
            Part(tr("ラベル")) { Entry(labels, hint: tr("「、」で区切って入力"), tip: tr("ラベル")) { labels = $0 } }
            Part(tr("説明の雛形")) { Entry(text, hint: tr("説明の雛形"), lines: 3, high: u(96)) { text = $0 } }
            automation
        }
        .wide()
    }

    private func turned(_ list: [String], _ item: String) -> [String] { list.contains(item) ? list.filter { $0 != item } : list + [item] }

    private var both: String { [fixed, time].filter { !$0.isEmpty }.joined(separator: " ") }

    private var due: some View {
        Part(tr("期限")) {
            Wrap(gap: s(1)) { ForEach(shown.rows("dues"), id: \.name) { row in Chip(row.text("name"), kind == row.text("value")) { kind = row.text("value") } } }
            if kind == "relative" {
                Quiet(tr("基準日からの日数と時刻"), size: Size.SM)
                Entry(days, hint: "0", tip: tr("日数"), kind: .numbersAndPunctuation) { days = $0 }
                Entry(time, hint: "18:00", tip: tr("時刻"), kind: .numbersAndPunctuation) { time = $0 }
            }
            if kind == "fixed" {
                DateField(both, "space-due") { rect in
                    m.pickDate(rect, both) { next in
                        let parts = next.split(separator: " ", maxSplits: 1).map(String.init)
                        fixed = parts.first ?? ""
                        time = parts.count > 1 ? parts[1] : ""
                    }
                }
            }
            if kind != "relative", kind != "fixed" { Color.clear.frame(width: 0, height: 0) }
        }
    }

    @ViewBuilder private var automation: some View {
        Part(tr("スキル")) { Opener(shown.text("rules"), "scroll-text", tag: "space-rules") { m.automation("rule", id) } }
        HStack(alignment: .top, spacing: s(2)) {
            Part(tr("ルーティン")) { Opener(shown.text("routines"), "calendar-clock", tag: "space-routines") { m.automation("routine", id) } }
            Part(tr("定時タスク")) { Opener(shown.text("schedules"), "alarm-clock", tag: "space-schedules") { m.automation("schedule", id) } }
        }
        Part(tr("所要時間の基準")) {
            Select(shown.text("basis"), tag: "space-basis", icon: "timer", small: true) { m.menuOf($0, "workspace_basis", ["id": id]) }
        }
        if shown.flag("terminal") {
            Part(tr("ターミナルのフォルダー")) { Entry(folder, hint: "~/work/project", tip: tr("ターミナルのフォルダー"), tag: "space-folder") { folder = $0 } }
        }
        if !shown.rows("links").isEmpty {
            Part(tr("同期するワークスペース")) {
                Wrap(gap: s(1)) {
                    ForEach(shown.rows("links"), id: \.selfID) { row in Chip(row.text("name"), links.contains(row.selfID)) { links = turned(links, row.selfID) } }
                }
            }
        }
    }

    private var foot: some View {
        Foot {
            Plain(tr("キャンセル"), tall: true) { _ in m.layers.close(layer) }
            Btn(tr("保存"), fill: .primary) {
                m.act("save_space", [
                    "id": id, "date": date, "people": people, "links": links, "due": kind, "days": days, "fixed": fixed, "time": time,
                    "priority": Int(priority), "labels": labels, "description": text, "before": shown.obj("before"),
                    "folder": folder == shown.text("folder") ? nil : folder,
                ]) { _ in m.layers.close(layer) }
            }
        }
    }
}

private struct Tickets: View {
    @ObservedObject var m: Mobile
    let id: String
    let shown: Record
    @State private var chosen: String?
    @State private var made: Record?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let who = shown.rows("who")
        let person = chosen ?? who.first?.selfID ?? ""
        let active = shown.int("active")
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(1)) {
                Txt(tr("完了にする担当者"))
                Wrap(gap: s(1)) {
                    ForEach(who, id: \.selfID) { one in
                        Chip(one.text("name"), person == one.selfID) {
                            chosen = one.selfID
                            made = nil
                        }
                    }
                }
            }
            if let made { issued(made) }
            HStack(spacing: s(2)) {
                Quiet(tr("未使用のチケット: {n} 枚", ["n": active]), size: Size.SM).wide()
                if active > 0 { Btn(tr("すべて取り消す"), size: .s) { m.act("revoke_tickets", ["id": id]) { _ in made = nil } } }
                Btn(tr("発行"), fill: .primary) { m.act("issue_ticket", ["id": id, "person": person.isEmpty ? nil : person]) { made = $0 } }
            }
        }
    }

    private func issued(_ ticket: Record) -> some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Txt(tr("発行しました。チケットは今だけ表示されます。"))
            Txt(ticket.text("secret"), mono: true).accessibilityIdentifier("ticket")
            Quiet(tr("使い方: malakt-mahoz redeem <チケット> --message \"完了報告\"　（{until} まで有効）", ["until": ticket.text("until")]), size: Size.SM)
            Btn(tr("コピー"), size: .s) { m.copy(ticket.text("secret")) }
        }
        .wide()
        .padding(s(2))
        .background(C.secondary)
        .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
    }
}

private struct Notices: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let shown: Record
    @State private var fresh: Set<String> = []
    @State private var opened = ""
    @State private var gone: Set<String> = []
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let rows = shown.rows("rows").filter { !gone.contains($0.selfID) }
        VStack(alignment: .leading, spacing: s(3)) {
            if rows.isEmpty { Quiet(shown.text("empty"), size: Size.SM).padding(.horizontal, s(4)) }
            Limit(min: 460, high: u(420)) {
                Scroll {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(rows, id: \.selfID) { notice in
                            if heading(notice, rows) { Quiet(section(notice)).padding(.leading, s(2)).padding(.top, s(2)) }
                            Flicked(ready: { m.layers.top(layer) }, remove: { remove(notice.selfID) }) { line(notice) }
                                .transition(.asymmetric(insertion: .identity, removal: .move(edge: .leading).combined(with: .opacity)))
                        }
                    }
                    .wide().padding(.horizontal, s(4))
                }
            }
        }
        .onAppear {
            fresh = Set(rows.filter { $0.flag("unread") }.map { $0.selfID })
            if shown.int("unread") > 0 { m.act("read_notices") }
        }
        .onChange(of: shown.rows("rows").map(\.selfID)) { gone.formIntersection($0) }
    }

    private func remove(_ id: String) {
        withAnimation(Look.still ? nil : quint(0.2)) { _ = gone.insert(id) }
        m.run {
            do {
                _ = try await m.send(edit("remove_notice", ["id": id]))
                try await m.load()
            } catch {
                gone.remove(id)
                throw error
            }
        }
    }

    private func new(_ notice: Record) -> Bool { notice.flag("unread") || fresh.contains(notice.selfID) }

    private func section(_ notice: Record) -> String { new(notice) ? shown.text("new") : notice.text("day") }

    private func heading(_ notice: Record, _ rows: [Record]) -> Bool {
        guard let index = rows.firstIndex(where: { $0.selfID == notice.selfID }), index > 0 else { return true }
        return section(rows[index - 1]) != section(notice)
    }

    private func line(_ notice: Record) -> some View {
        let id = notice.selfID
        let full = notice.isNull("full") ? "" : notice.text("full")
        let ink = new(notice) ? C.foreground : C.mutedText
        return HStack(alignment: .top, spacing: s(2)) {
            Circle().fill(new(notice) ? C.primary : .clear).frame(width: s(1.5), height: s(1.5)).padding(.top, s(2))
            ZStack {
                Icon(notice.text("icon"), size: s(4), tint: full.isEmpty ? C.mutedText : C.danger)
            }
            .frame(width: s(6))
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: s(2)) {
                    Txt(notice.text("title"), color: ink, lines: opened == id ? nil : 1).wide()
                    if !notice.isNull("many") {
                        Txt(String(notice.int("many")), color: C.dangerText)
                            .padding(.horizontal, s(2))
                            .background(C.danger, in: Capsule())
                    }
                    Quiet(notice.text(new(notice) ? "stamp" : "clock"))
                }
                if opened == id {
                    if !notice.text("body").isEmpty { Txt(notice.text("body"), color: ink) }
                    HStack(spacing: s(1)) {
                        Spacer(minLength: 0)
                        if !notice.isNull("place") {
                            Btn(notice.text("place_name"), size: .s) { m.settings(notice.text("place")) }
                        }
                        Btn("", "copy", fill: .ghost, size: .s, tip: tr("コピー")) { m.copy(full) }
                    }
                } else if !notice.text("summary").isEmpty {
                    Quiet(notice.text("summary"), lines: 1)
                }
            }
            .wide()
        }
        .padding(.horizontal, s(2))
        .padding(.vertical, s(1))
        .press("notice:\(id)", base: .clear, active: C.secondaryHover, corner: Round.md) {
            m.act("read_notice", ["id": id])
            if !full.isEmpty {
                opened = opened == id ? "" : id
                return
            }
            m.layers.close(layer)
            if let next = notice.maybe("go") { m.go(next) }
        }
        .accessibilityAction(named: Text(verbatim: tr("削除"))) { remove(id) }
    }
}

private struct Flicked<Content: View>: View {
    let ready: () -> Bool
    let remove: () -> Void
    @ViewBuilder let content: Content
    @State private var slide: CGFloat = 0

    var body: some View {
        content
            .offset(x: slide)
            .background(alignment: .trailing) {
                if slide < 0 {
                    Icon("trash", size: s(4), tint: C.dangerText)
                        .frame(width: -slide)
                        .frame(maxHeight: .infinity)
                        .background(C.danger)
                        .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
                        .accessibilityHidden(true)
                }
            }
            .background(Pull(
                narrow: true,
                ready: { way, _ in way == .left && ready() },
                start: { _, _ in },
                drag: { slide = min(0, $0) },
                release: { far, speed in
                    if Fling.opens(-far, -speed) { remove() } else { withAnimation(Look.still ? nil : quint(0.2)) { slide = 0 } }
                }
            ))
    }
}

private struct Unfinished: View {
    @ObservedObject var m: Mobile
    @ObservedObject var drafts: Drafts
    let layer: DialogLayer
    @State private var going = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, native("earlier", ["drafts": drafts.left])) { shown in
            let rows = shown.rows("drafts")
            Limit(min: 460, high: u(520)) {
                Scroll {
                    VStack(alignment: .leading, spacing: s(3)) {
                        ForEach(Array(rows.enumerated()), id: \.offset) { index, row in card(index, row) }
                    }
                    .wide()
                    .padding(.horizontal, s(4))
                }
            }
        }
        .onChange(of: drafts.left.count) { if $0 == 0 { m.layers.close(layer) } }
    }

    private func card(_ index: Int, _ about: Record) -> some View {
        Card {
            Txt(about.text("title"), lines: 1)
            ForEach(Array(about.rows("rows").enumerated()), id: \.offset) { _, row in
                VStack(alignment: .leading, spacing: s(0.5)) {
                    FieldLabel(row.text("name"))
                    Txt(row.text("text"))
                }
            }
            HStack(spacing: s(2)) {
                Spacer(minLength: 0)
                Btn(tr("破棄"), size: .s, tag: "draft-drop:\(index)") { drop(index) }
                Btn(tr("続ける"), fill: .primary, size: .s, tag: "draft-go:\(index)") { go(index, about.text("title")) }
            }
        }
    }

    private func drop(_ index: Int) {
        guard !going, drafts.left.indices.contains(index) else { return }
        m.attempt { try drafts.drop(drafts.left[index]) }
    }

    private func go(_ index: Int, _ title: String) {
        guard !going, drafts.left.indices.contains(index) else { return }
        let draft = drafts.left[index]
        going = true
        m.run {
            defer { going = false }
            let made = try await m.send(native("resume", ["draft": draft]))
            try drafts.drop(draft)
            try await m.load()
            m.layers.close(layer)
            let id = made.selfID
            switch made.text("kind") {
            case "task":
                m.window.menu = false
                m.window.task = id
            case "workspace": m.window.go(Place("list", id))
            case "bot": m.window.go(Place("bot", id))
            case "artifact": m.window.go(Place("artifact", id))
            default: break
            }
        }
    }
}

private struct History: View {
    let shown: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let rows = shown.rows("rows")
        Limit(min: u(600), high: u(520)) {
            Scroll {
                VStack(alignment: .leading, spacing: s(3)) {
                    if rows.isEmpty { Quiet(shown.text("empty"), size: Size.SM) }
                    LazyVStack(alignment: .leading, spacing: s(3)) { ForEach(Array(rows.indices), id: \.self) { change(rows[$0]) } }
                    if !shown.text("older").isEmpty {
                        Quiet(shown.text("older")).wide().padding(.horizontal, s(3) + 1).padding(.vertical, s(2) + 1)
                            .overlay(Frame(color: C.border, corner: Round.md))
                    }
                }
                .wide()
                .padding(.horizontal, s(4))
            }
        }
    }

    private func change(_ row: Record) -> some View {
        let fields = row.rows("fields")
        return VStack(alignment: .leading, spacing: s(1.5)) {
            Wrap(gap: s(3), gapY: 0) {
                Txt(row.text("name"), bold: true)
                Push()
                Quiet(row.text("time"), size: Size.SM, lines: 1)
            }
            if let who = row.maybe("who") {
                HStack(spacing: s(1.5)) {
                    Speaker(who, who.has("motion") ? u(24) : s(6))
                    Txt(who.text("name"), size: Size.XS, bold: true, lines: 1)
                }
            }
            if fields.isEmpty { Quiet(shown.text("same")) }
            else { VStack(alignment: .leading, spacing: s(2)) { ForEach(Array(fields.indices), id: \.self) { field(fields[$0]) } } }
        }
        .wide()
        .padding(s(3))
        .panel(C.inner, C.border, Round.lg)
    }

    private func field(_ field: Record) -> some View {
        let tone = C.tone(field.text("tone"))
        let blocks = field.rows("blocks")
        return VStack(alignment: .leading, spacing: s(1.5)) {
            HStack(spacing: s(2)) {
                Txt(field.text("kind"), size: Size.XS, color: tone, bold: true, lines: 1)
                    .padding(.horizontal, s(1.5)).background(Capsule(style: .circular).fill(tone.opacity(0.15)))
                Txt(field.text("name"), size: Size.XS, bold: true)
            }
            ForEach(Array(blocks.indices), id: \.self) { DiffBlock(block: blocks[$0]) }
        }
        .wide()
        .padding(s(2))
        .panel(C.raised, C.border, Round.md)
    }
}

private struct DiffBlock: View {
    let block: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let tone = C.tone(block.text("tone"))
        let font = Look.face(letters(Size.XS))
        let gap = max(0, letters(Size.XS) * 1.618 - font.lineHeight)
        Text(words(tone))
            .font(Font(font as CTFont))
            .foregroundColor(C.foreground)
            .lineSpacing(gap)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .padding(.vertical, gap / 2)
            .wide()
            .padding(.horizontal, s(2.5)).padding(.vertical, s(1.5))
            .panel(tone.opacity(0.05), tone.opacity(0.3), Round.md)
    }

    private func words(_ tone: Color) -> AttributedString {
        var made = AttributedString()
        for part in block.rows("parts") {
            var piece = AttributedString(part.text("text"))
            if part.flag("mark") {
                piece.swiftUI.foregroundColor = tone
                piece.swiftUI.backgroundColor = tone.opacity(0.2)
            }
            made.append(piece)
        }
        return made
    }
}

private struct ChangeStatus: View {
    @ObservedObject private var m: Mobile
    private let layer: DialogLayer
    private let id: String
    private let task: Record
    @State private var next: String

    private static var names: [(String, String)] { [("needs_action", tr("未着手")), ("in_process", tr("進行中")), ("completed", tr("完了")), ("cancelled", tr("中止"))] }

    init(_ m: Mobile, _ layer: DialogLayer, _ id: String, _ task: Record) {
        self.m = m
        self.layer = layer
        self.id = id
        self.task = task
        _next = State(initialValue: task.flag("closed") ? "needs_action" : "completed")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            Txt(tr("新しい状態"), bold: true)
            Wrap(gap: s(1)) { ForEach(ChangeStatus.names, id: \.0) { row in Chip(row.1, next == row.0) { next = row.0 } } }
            Txt(next == "completed" ? tr("完了報告（任意）") : tr("コメント（任意）"), bold: true)
            Composer(m, "status:\(id)", task.rows("mentions"), "")
            Foot {
                Btn(tr("キャンセル")) { m.layers.close(layer) }
                Btn(tr("{status}にする", ["status": ChangeStatus.names.first { $0.0 == next }?.1 ?? ""]), fill: .primary, tag: "status-submit", run: send)
            }
        }
    }

    private func send() {
        let key = "status:\(id)"
        m.act("status", ["id": id, "status": next, "body": m.drafts[key]]) { done in
            m.drafts[key] = ""
            m.layers.close(layer)
            m.said(id, done)
        }
    }
}

private struct Stats: View {
    let m: Mobile
    let scope: String
    @State private var period = Record()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("stats", ["scope": scope]).merged(period)) { stats in
            let charts = stats.rows("charts")
            VStack(alignment: .leading, spacing: s(4)) {
                Wrap(gap: s(2)) {
                    Wrap(gap: s(1)) {
                        ForEach(stats.rows("periods"), id: \.name) { row in Chip(row.text("name"), row.flag("on")) { period = row.obj("set") } }
                    }
                    Select(stats.text("basis"), tag: "stats-basis", icon: "timer", small: true, whole: true) { m.menuOf($0, stats.obj("basisMenu").text("of"), ["id": stats.obj("basisMenu").text("id")]) }
                }
                VStack(alignment: .leading, spacing: s(4)) {
                    VStack(alignment: .leading, spacing: s(2)) { tiles(stats) }
                    if let first = charts.first {
                        VStack(alignment: .leading, spacing: s(3)) {
                            legend(stats)
                            Bars(chart: first)
                            if charts.count > 1 {
                                Flex(charts.dropFirst().map { _ in u(220) }, gap: s(6), even: true) { ForEach(charts.dropFirst(), id: \.name) { Bars(chart: $0) } }
                            }
                        }
                    }
                    tables(stats)
                }
                .padding(.trailing, s(3))
            }
            .padding(.bottom, s(1))
        }
    }

    private func tiles(_ stats: Record) -> some View {
        let groups = stats.grid("tiles")
        return ForEach(Array(groups.indices), id: \.self) { at in
            Flex(groups[at].map { _ in u(120) }, gap: s(2), even: true) {
                ForEach(groups[at], id: \.name) { tile in
                    VStack(alignment: .leading, spacing: s(0.5)) {
                        Quiet(tile.text("name"))
                        Txt(tile.text("value"), size: Size.XL)
                        if !tile.text("note").isEmpty { Quiet(tile.text("note")) }
                    }
                    .wide()
                    .padding(s(3) + 1)
                    .frame(maxHeight: .infinity, alignment: .top)
                    .overlay(Frame(color: C.border, corner: Round.md))
                }
            }
        }
    }

    private func legend(_ stats: Record) -> some View {
        Wrap(gap: s(4)) {
            ForEach(stats.rows("legend"), id: \.name) { mark in
                HStack(spacing: s(1.5)) {
                    RoundedRectangle(cornerRadius: u(2), style: .circular)
                        .fill(barTone(mark.text("tone")))
                        .frame(width: u(10), height: u(10))
                    Quiet(mark.text("name"))
                }
            }
        }
    }

    private func tables(_ stats: Record) -> some View {
        let tables = (stats["tables"] as? [Any] ?? []).map { table in (table as? [Any] ?? []).map { $0 as? [String] ?? [] } }
        return ForEach(Array(tables.indices), id: \.self) { StatTable(rows: tables[$0]) }
    }
}

private func barTone(_ tone: String) -> Color { tone == "muted" ? C.mutedText.opacity(0.35) : C.tone(tone) }

private struct Bars: View {
    let chart: Record
    @Environment(\.look) private var look

    private var high: CGFloat { u(88) - 1 }

    private func names(_ bars: [Record], _ step: Int, _ rows: Int) -> some View {
        VStack(spacing: 0) {
            ForEach(0..<rows, id: \.self) { (line: Int) in
                HStack(spacing: u(2)) {
                    ForEach(Array(bars.indices), id: \.self) { (at: Int) in
                        let shown: Bool = (bars.count - 1 - at) % step == 0 && at % rows == line
                        Color.clear.frame(minWidth: 0, maxWidth: .infinity).frame(height: letters(Size.XS) * 1.618)
                            .overlay { if shown { Quiet(bars[at].text("name"), lines: 1).fixedSize() } }
                    }
                }
            }
        }
    }

    var body: some View {
        let _ = look
        let bars = chart.rows("bars")
        let step = max(1, (bars.count + 7) / 8)
        let rows = step == 1 && bars.count > 4 && Look.wide < 600 ? 2 : 1
        VStack(alignment: .leading, spacing: s(1.5)) {
            HStack(alignment: .firstTextBaseline, spacing: s(2)) {
                Txt(chart.text("name")).wide()
                Quiet(chart.text("mostLabel"), lines: 1).layoutPriority(1)
            }
            HStack(alignment: .bottom, spacing: u(2)) { ForEach(Array(bars.indices), id: \.self) { bar(bars[$0]) } }
                .frame(height: high, alignment: .bottom).wide().bottomLine()
            names(bars, step, rows)
        }
    }

    private func bar(_ row: Record) -> some View {
        let parts = [("plain", "muted"), ("over", "danger"), ("within", "success")].filter { row.int($0.0) > 0 }
        return VStack(spacing: u(2)) {
            ForEach(parts, id: \.0) { part in
                barTone(part.1).frame(height: high * CGFloat(row.int(part.0)) / CGFloat(max(1, chart.int("most"))))
            }
        }
        .frame(minWidth: 0, maxWidth: .infinity)
        .clipShape(Corners(u(4), u(4), 0, 0))
    }
}

private struct StatTable: View {
    let rows: [[String]]
    private let widths: [CGFloat] = [70, 120, 120, 110]
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    init(rows: [[String]]) { self.rows = rows }

    var body: some View {
        let _ = look
        Side {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.indices), id: \.self) { at in line(rows[at], at == 0).padding(.vertical, s(1)).bottomLine() }
            }
        }
    }

    private func line(_ row: [String], _ head: Bool) -> some View {
        let size = head ? Size.XS : Size.SM
        let color = head ? C.mutedText : ink ?? C.foreground
        return HStack(spacing: 0) {
            ForEach(Array(row.indices), id: \.self) { at in
                Txt(row[at], size: size, color: color, bold: head)
                    .frame(width: rem((at == 0 ? u(110) : u(widths[min(at - 1, widths.count - 1)]) * 0.8) / 17.6), alignment: at == 0 ? .leading : .trailing)
            }
        }
    }
}

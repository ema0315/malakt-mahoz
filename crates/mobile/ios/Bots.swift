import SwiftUI
import UIKit

struct BotsEditor: View {
    @ObservedObject var m: Mobile
    @State private var open: String
    @State private var bodies: [String: Record] = [:]
    @State private var focus = Focus()
    @Environment(\.look) private var look

    init(m: Mobile, about: String) {
        self.m = m
        _open = State(initialValue: about)
    }

    var body: some View {
        let _ = look
        Reading(m, screen("bots")) { shown in
            let rows = shown.rows("rows")
            VStack(alignment: .leading, spacing: s(2)) {
                Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("bot を追加"), tag: "bot-add", run: add).wide(.trailing)
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows, id: \.selfID) { bot in
                        let id = bot.selfID
                        BotRow(m: m, bot: bot, first: id == rows.first?.selfID, single: rows.count < 2, open: open == id, focus: focus, kept: $bodies[id]) {
                            open = open == id ? "" : id
                        }
                    }
                }
                .panel(.clear, C.border, Round.md)
            }
            .task(id: "\(m.stamp)|\(m.profile)|\(rows.map(\.selfID).joined(separator: " "))") { await prepare(rows.map(\.selfID)) }
        }
    }

    private func prepare(_ ids: [String]) async {
        bodies = bodies.filter { $0.key == open }
        for id in ids where id != open {
            guard let next = try? await m.read(screen("bot", ["id": id])) else { continue }
            guard !Task.isCancelled else { return }
            bodies[id] = next
        }
    }

    private func add() {
        dismissKeyboard()
        m.act("make", ["kind": "bot"]) { made in
            open = made.selfID
            focus.request()
        }
    }
}

private struct BotRow: View {
    @ObservedObject var m: Mobile
    let bot: Record
    let first: Bool
    let single: Bool
    let open: Bool
    let focus: Focus
    @Binding var kept: Record?
    let turn: () -> Void
    @Environment(\.look) private var look

    private var id: String { bot.selfID }

    var body: some View {
        let _ = look
        Folding("bot-row:\(id)", first: first, open: open, top: 0, turn: turn) {
            Face(bot.with(["main": false]), u(24), round: false)
            name
        } trail: {
            star
            if !single {
                if open { Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("削除"), tag: "bot-delete:\(id)", run: remove).reaching(EdgeInsets(top: 11, leading: 5, bottom: 11, trailing: 14)) } else if !Look.big { Color.clear.frame(width: rem(1.25), height: rem(1.25)) }
            }
        } inside: {
            BotBody(m: m, id: id, kept: $kept).id(id)
        }
    }

    @ViewBuilder private var name: some View {
        if open {
            Typed(bot.text("name"), tip: tr("bot の名前"), tag: "bot-name-input", small: false, focus: focus, all: true, must: true) { next in
                m.act("rename_bot", ["id": id, "text": next])
            }
            .padding(.leading, s(1))
        } else { Txt(bot.text("name"), lines: 1).wide() }
    }

    @ViewBuilder private var star: some View {
        if bot.flag("main") {
            MainStar(size: rem(0.875)).frame(width: rem(1.25), height: rem(1.25)).accessibilityElement().accessibilityLabel(tr("メイン"))
        } else if open {
            Btn(icon: "star", fill: .ghost, size: .xs, tip: tr("メインにする"), tag: "bot-main:\(id)", tint: C.mutedText) { m.act("main_bot", ["id": id]) }
        } else if !Look.big { Color.clear.frame(width: rem(1.25), height: rem(1.25)) }
    }

    private func remove() {
        turn()
        m.drop("bot", id, bot.text("name"))
    }
}

private struct Titled<Content: View>: View {
    private let name: String
    private let content: Content

    init(_ name: String, @ViewBuilder content: () -> Content) {
        self.name = name
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Quiet(name)
            content
        }
        .wide()
    }
}

private struct Option<Content: View>: View {
    private let on: Bool
    private let tip: String
    private let tag: String
    private let width: CGFloat
    private let run: () -> Void
    private let content: Content
    @Environment(\.look) private var look

    init(_ on: Bool, _ tip: String, _ tag: String, width: CGFloat = u(40), run: @escaping () -> Void, @ViewBuilder content: () -> Content) {
        self.on = on
        self.tip = tip
        self.tag = tag
        self.width = width
        self.run = run
        self.content = content()
    }

    var body: some View {
        let _ = look
        ZStack { content }.allowsHitTesting(false)
            .frame(width: width, height: u(40))
            .press(tag, label: tip, active: C.secondaryHover, corner: Round.md, on: on, run: run)
            .overlay(Frame(color: on ? C.foreground : .clear, corner: Round.md))
    }
}

private struct BotBody: View {
    @ObservedObject var m: Mobile
    let id: String
    @Binding var kept: Record?

    var body: some View {
        #if NAVIGATION_TEST
        let _ = Drawn.count(kept == nil ? "bot waiting" : "bot ready")
        #endif
        Reading(m, screen("bot", ["id": id]), kept: $kept) { bot in
            VStack(alignment: .leading, spacing: s(3)) {
                Titled(tr("インストラクション")) { orders(bot.obj("instructions")) }
                Titled(tr("アイコン")) { Emblem(m: m, id: id, bot: bot) }
                Titled(tr("背景")) {
                    Backings(m: m, rows: bot.rows("backdrops"))
                    Effects(m: m, rows: bot.rows("effects"))
                    Shades(m: m, groups: bot.grid("shadows"))
                }
                Titled(tr("吹き出し")) {
                    let sides = bot.rows("bubbles")
                    ForEach(Array(sides.indices), id: \.self) { Balloons(m: m, side: sides[$0]) }
                }
                Titled("AI") { Mind(m: m, talk: m.talk(id)) }
                Titled(tr("毎日の声かけ")) {
                    let row = bot.obj("checkIn")
                    Central(row.text("text"), tag: "bot-check-in", tip: "\(row.text("name")):") { m.setMenu($0, row.rows("menu")) { _ in } }
                }
                if !bot.rows("memories").isEmpty { Titled(tr("覚えたこと")) { Facts(m: m, rows: bot.rows("memories")) } }
            }
        }
    }

    private func orders(_ row: Record) -> some View {
        Typed(row.text("value"), hint: tr("例: 敬語で短く答える。タスクの期限には厳しく"), tip: row.text("name"), tag: "bot-instructions", lines: 2, small: false, high: u(140)) { m.put(row, $0) }
    }
}

private struct Emblem: View {
    @ObservedObject var m: Mobile
    let id: String
    let bot: Record
    @Environment(\.look) private var look

    private func keep(_ icon: String, _ color: String) {
        m.act("bot_icon", ["id": id, "icon": icon.isEmpty ? nil : icon, "color": color.isEmpty ? nil : color])
    }

    var body: some View {
        let _ = look
        let face = bot.obj("face")
        let (icon, color) = (bot.text("icon"), bot.text("color"))
        Beside(lead: u(68), gap: s(3), least: u(140)) {
            Face(face.with(["main": false]), u(56), round: false).frame(width: u(68), height: u(68))
                .press("bot-icon", label: tr("アイコンを変える"), base: C.raised, active: C.secondaryHover, corner: Round.md) {
                    m.iconDialog(tr("「{name}」のアイコン", ["name": face.text("name")]), icon.isEmpty ? face.text("icon") : icon, color, change: keep)
                }
                .overlay(Frame(color: C.border, corner: Round.md))
            Wrap(gap: s(1)) {
                Option(color.isEmpty, tr("標準"), "bot-color:標準", run: { keep(icon, "") }) { dot(C.foreground) }
                ForEach(palette, id: \.0) { row in Option(color == row.0, row.0, "bot-color:\(row.0)", run: { keep(icon, row.0) }) { dot(hex(row.1)) } }
            }
        }
    }

    private func dot(_ color: Color) -> some View { Circle().fill(color).frame(width: u(24), height: u(24)) }
}

private struct Backings: View {
    @ObservedObject var m: Mobile
    let rows: [Record]
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Wrap(gap: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                let row = rows[index]
                Option(row.flag("on"), row.text("name"), "bot-backdrop:\(index)", width: u(64), run: { m.act(row.obj("act")) }) { picture(row) }
            }
        }
    }

    private func picture(_ row: Record) -> some View {
        let shape = RoundedRectangle(cornerRadius: u(4), style: .circular)
        return ZStack {
            C.background
            if let look = row.maybe("look") { Scene(look) }
            if !row.text("picture").isEmpty { Icon(row.text("picture"), size: u(58)) }
        }
        .frame(width: u(58), height: u(34))
        .clipShape(shape)
        .overlay(Frame(color: C.border, corner: u(4)))
    }
}

private struct Effects: View {
    @ObservedObject var m: Mobile
    let rows: [Record]
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Wrap(gap: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                let row = rows[index]
                Option(row.flag("on"), row.text("name"), "bot-effect:\(row.text("icon"))", run: { m.act(row.obj("act")) }) {
                    Icon(row.text("icon"), size: u(20))
                }
            }
        }
    }
}

private func opposite(_ code: String) -> Color {
    let value = Int(code.dropFirst(), radix: 16) ?? 0
    let parts = [value >> 16 & 255, value >> 8 & 255, value & 255]
    return (parts.max() ?? 0) + (parts.min() ?? 0) > 255 ? .black : .white
}

private struct Shades: View {
    @ObservedObject var m: Mobile
    let groups: [[Record]]
    @Environment(\.look) private var look

    private func chosen(_ look: String) -> Record { groups.joined().first { $0.text("look") == look && $0.flag("on") } ?? [:] }

    var body: some View {
        let _ = look
        if !groups.isEmpty {
            VStack(alignment: .leading, spacing: s(1)) {
                ForEach(Array(groups.indices), id: \.self) { group in
                    Wrap(gap: s(1)) {
                        ForEach(Array(groups[group].indices), id: \.self) { index in
                            let row = groups[group][index]
                            Option(row.flag("on"), row.text("name"), "bot-\(row.text("look")):\(index)", run: { m.act(row.obj("act")) }) { sample(row) }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func sample(_ row: Record) -> some View {
        let ink = chosen("ink").text("value")
        let shade = chosen("shade").text("value")
        let around = ink.isEmpty ? C.background : opposite(ink)
        let letter = ink.isEmpty ? C.foreground : hex(ink)
        let cast = shade.isEmpty ? around : hex(shade)
        let alpha = chosen("alpha").num("value", 1)
        let base = Halo(color: cast.opacity(alpha), width: CGFloat(chosen("width").num("value", 1.5)), blur: CGFloat(chosen("blur").num("value", 1.5)))
        let own = row.text("value")
        switch row.text("look") {
        case "ink":
            glyph(own.isEmpty ? C.foreground : hex(own), Halo(color: own.isEmpty ? C.background : opposite(own), width: base.width, blur: base.blur), Color(white: 0.5))
        case "shade":
            Circle().fill(own.isEmpty ? around : hex(own)).overlay(Circle().strokeBorder(C.border, lineWidth: 1)).frame(width: u(24), height: u(24))
        case "alpha": glyph(letter, Halo(color: cast.opacity(row.num("value")), width: base.width, blur: base.blur), letter)
        case "width": glyph(letter, Halo(color: base.color, width: CGFloat(row.num("value")), blur: base.blur), letter)
        default: glyph(letter, Halo(color: base.color, width: base.width, blur: CGFloat(row.num("value"))), letter)
        }
    }

    private func glyph(_ ink: Color, _ halo: Halo, _ ground: Color) -> some View {
        Txt("A", size: Size.BASE, color: ink).environment(\.halo, halo)
            .frame(width: u(28), height: u(28))
            .background(ground)
            .clipShape(RoundedRectangle(cornerRadius: u(4), style: .circular))
    }
}

private func shine(_ color: Color) -> Double {
    var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
    UIColor(color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
    let parts = [red, green, blue].map { part -> Double in
        let part = Double(min(1, max(0, part)))
        return part <= 0.03928 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2]
}

private func contrast(_ one: Color, _ other: Color) -> Double {
    let pair = [shine(one), shine(other)].sorted()
    return (pair[1] + 0.05) / (pair[0] + 0.05)
}

private func inkOn(_ fill: Color) -> Color {
    let best = { (one: Color, other: Color) -> Color in contrast(fill, one) >= contrast(fill, other) ? one : other }
    let themed = best(C.foreground, C.background)
    return contrast(fill, themed) >= 4.5 ? themed : best(.black, .white)
}

private struct Balloons: View {
    @ObservedObject var m: Mobile
    let side: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let rows = side.rows("rows")
        let me = side.flag("me")
        HStack(alignment: .top, spacing: s(1)) {
            Icon(side.text("icon"), size: u(18), tint: C.mutedText).frame(width: u(28), height: u(28)).padding(.top, u(6))
                .accessibilityElement().accessibilityLabel(side.text("name"))
            Wrap(gap: s(1)) {
                ForEach(Array(rows.indices), id: \.self) { index in
                    let row = rows[index]
                    if let act = row.maybe("act") {
                        Option(row.flag("on"), side.text("name"), "bot-bubble-\(me ? "me" : "bot"):\(index)", run: { m.act(act) }) { bubble(row, me) }
                    } else {
                        bubble(row, me).frame(width: u(40), height: u(40)).overlay(Frame(color: C.foreground, corner: Round.md))
                    }
                }
            }
        }
    }

    private func bubble(_ row: Record, _ me: Bool) -> some View {
        let own = Look.dark && row.has("dark") ? row.text("dark") : row.text("fill")
        let fill = own.isEmpty ? (me ? C.primary : C.secondary) : hex(own)
        let ink = own.isEmpty ? (me ? C.primaryText : C.foreground) : inkOn(fill)
        return VStack(alignment: .leading, spacing: u(3)) {
            Capsule(style: .circular).fill(ink).frame(width: u(16), height: u(2))
            Capsule(style: .circular).fill(ink).frame(width: u(10), height: u(2))
        }
        .frame(width: u(18), alignment: .leading)
        .frame(width: u(30), height: u(20))
        .panel(fill, C.border, u(9), inset: false)
    }
}

private struct Mind: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk

    var body: some View {
        let seat = Seat(m: m, talk: talk, mind: m.mindKey(talk.bot))
        let served = seat.served()
        let list = m.listed(served.own)
        let agentic = served.own.agent
        VStack(alignment: .leading, spacing: s(1)) {
            Wrap(gap: s(2)) {
                Plain(served.name, mark: served.mark, tag: "bot-service", tip: tr("サービス"), spoken: served.spoken, more: true) { service($0, seat, served) }
                Plain(m.modelName(served.own, served.model), tag: "bot-model", tip: tr("モデル"), more: true) { model($0, seat, served) }
                if let tuned = m.tuned(served) {
                    Plain(tuned, tag: "bot-effort", tip: m.tunedTip(served), more: true) { rect in m.layers.menu(rect, m.tuning(seat.served(), seat)) }
                }
                if agentic || m.mirrored {
                    Btn(icon: "refresh-cw", fill: .ghost, size: .s, tip: tr("モデル一覧を更新"), tag: "bot-models", enabled: m.lists(served.own), busy: list?.busy ?? false) {
                        m.listModels(wanted(served), again: true)
                    }
                }
            }
            if agentic || m.mirrored, let fault = list?.fault, !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger) }
        }
        .onAppear { if !m.mirrored { m.listModels(wanted(served)) } }
        .knowsMind(m, m.mindKey(talk.bot))
    }

    private func wanted(_ served: Served) -> Connection {
        var next = served.own
        next.model = served.model
        return next
    }

    private func service(_ rect: CGRect, _ seat: Seat, _ served: Served) {
        m.layers.popup(rect) { layer in
            ServicePick(m: m, on: served.id) { id in
                m.layers.close(layer)
                m.choose(id, seat)
            }
        }
    }

    private func model(_ rect: CGRect, _ seat: Seat, _ served: Served) {
        m.layers.popup(rect) { layer in
            ModelPick(m: m, config: served.own, on: served.model) { id in
                m.layers.close(layer)
                seat.model(id)
            }
        }
    }
}

private struct Facts: View {
    @ObservedObject var m: Mobile
    let rows: [Record]

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            ForEach(Array(rows.indices), id: \.self) { index in
                HStack(alignment: .top, spacing: s(1)) {
                    Txt(rows[index].text("text")).wide()
                    RemoveX(tr("忘れる"), tag: "bot-forget:\(index)") { m.act(rows[index].obj("act")) }
                }
            }
        }
    }
}

struct PeopleEditor: View {
    @ObservedObject var m: Mobile
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("people")) { shown in
            VStack(alignment: .leading, spacing: s(3)) {
                VStack(alignment: .leading, spacing: s(1)) {
                    ForEach(shown.rows("rows"), id: \.selfID) { PersonRow(m: m, person: $0) }
                }
                Btn(tr("担当者を追加"), "plus", tag: "person-add") {
                    dismissKeyboard()
                    m.act("make", ["kind": "person"]) { m.naming = $0.selfID }
                }
            }
        }
    }
}

private struct PersonRow: View {
    @ObservedObject var m: Mobile
    let person: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = person.selfID
        let name = person.text("name")
        HStack(spacing: s(2)) {
            Name(m, id, name, size: Size.BASE) { m.act("rename_person", ["id": id, "text": $0]) }.wide()
                .padding(.horizontal, s(2) + 1)
                .frame(minHeight: u(34))
                .press("person:\(id)", active: C.muted, corner: Round.md) { m.naming = id }
            if person.flag("self") { Txt(tr("自分"), size: Size.XS, color: C.primary).fixedSize() }
            if let scope = person.maybe("scope") {
                Btn(icon: scope.text("icon"), fill: .ghost, size: .xs, tip: scope.text("text"), tag: "person-scope:\(id)", place: {
                    m.setMenu($0, scope.rows("menu")) { _ in }
                })
            }
            Btn(tr("削除"), fill: .ghost, size: .xs, tag: "person-delete:\(id)") { m.drop("person", id, name) }.fixedSize()
        }
    }
}

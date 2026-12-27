import SwiftUI
import UIKit

private func suggested(_ before: String, _ faces: [Record]) -> [Record] {
    guard !faces.isEmpty, before.contains(where: { "@＠".contains($0) }) else { return [] }
    let names = faces.map { ["name": $0.text("name"), "bot": $0.flag("bot")] as Record }
    return (try? Rust.call("", json(["suggest": "mentions", "before": before, "faces": names])))?.rows("found") ?? []
}

struct Mentions: View {
    let field: Draft
    let people: [Record]
    let pick: (Draft) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let found = suggested(field.before, people)
        if !found.isEmpty { Wrap(gap: s(1)) { ForEach(Array(found.indices), id: \.self) { index in row(found[index]) } } }
    }

    private func row(_ hit: Record) -> some View {
        let person = people[hit.int("at")]
        let name = person.text("name")
        let head = hit.text("before")
        return HStack(spacing: s(1)) {
            Speaker(person.merged(["main": false]), u(18))
            Txt("@" + name, lines: 1)
            if person.flag("main") { MainStar() }
        }
        .padding(.leading, s(1)).padding(.trailing, s(2)).padding(.vertical, s(0.5)).padding(1)
        .press("mention:\(name)", active: C.pressed, corner: Round.md) {
            pick(Draft(head + field.after, NSRange(location: (head as NSString).length, length: 0)))
        }
        .overlay(Frame(color: C.border, corner: Round.md))
    }
}

@MainActor final class Typing: ObservableObject {
    @Published var field = Draft()

    func draft(_ kept: String) -> Draft { kept == field.text ? field : Draft(kept) }
}

struct Calls: View {
    @ObservedObject var drafts: Drafts
    @ObservedObject var caret: Typing
    let key: String
    let skills: [Record]
    @Environment(\.look) private var look

    private var found: [Record] {
        let before = caret.draft(drafts[key]).before
        guard !skills.isEmpty, before.contains(where: { "/／".contains($0) }) else { return [] }
        return (try? Rust.call("", json(["suggest": "calls", "before": before, "names": skills.map { $0.text("name") }])))?.rows("found") ?? []
    }

    var body: some View {
        let _ = look
        let hits = found
        if !hits.isEmpty {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) { ForEach(Array(hits.indices), id: \.self) { index in row(hits[index]) } }
            }
            .frame(height: min(CGFloat(hits.count) * TOUCH, u(192)))
            .accessibilityIdentifier("calls")
        }
    }

    private func row(_ hit: Record) -> some View {
        let skill = skills[hit.int("at")]
        let name = skill.text("name")
        return HStack(spacing: s(2)) {
            Txt("/" + name, lines: 1).layoutPriority(1)
            Quiet(skill.text("about"), lines: 1).wide()
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: TOUCH)
        .press("call:\(name)", active: C.pressed, corner: Round.md) {
            let head = hit.text("before")
            let next = Draft(head + caret.draft(drafts[key]).after, NSRange(location: (head as NSString).length, length: 0))
            caret.field = next
            drafts[key] = next.text
        }
    }
}

private var strong: Color { Oklab.mix(C.border, C.foreground, 0.35) }

private struct Oklab {
    let l, a, b: CGFloat

    init(_ l: CGFloat, _ a: CGFloat, _ b: CGFloat) {
        self.l = l
        self.a = a
        self.b = b
    }

    init(_ color: Color) {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        UIColor(color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        let r = Self.bent(red), g = Self.bent(green), b = Self.bent(blue)
        let x = cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
        let y = cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
        let z = cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
        self.init(
            0.2104542553 * x + 0.7936177850 * y - 0.0040720468 * z, 1.9779984951 * x - 2.4285922050 * y + 0.4505937099 * z,
            0.0259040371 * x + 0.7827717662 * y - 0.8086757660 * z
        )
    }

    var color: Color {
        let x = pow(l + 0.3963377774 * a + 0.2158037573 * b, 3)
        let y = pow(l - 0.1055613458 * a - 0.0638541728 * b, 3)
        let z = pow(l - 0.0894841775 * a - 1.2914855480 * b, 3)
        return Color(
            red: Self.flat(4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z), green: Self.flat(-1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z),
            blue: Self.flat(-0.0041960863 * x - 0.7034186147 * y + 1.7076147010 * z)
        )
    }

    static func mix(_ from: Color, _ to: Color, _ part: CGFloat) -> Color {
        let x = Oklab(from), y = Oklab(to)
        return Oklab(x.l + (y.l - x.l) * part, x.a + (y.a - x.a) * part, x.b + (y.b - x.b) * part).color
    }

    private static func bent(_ value: CGFloat) -> CGFloat { value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4) }

    private static func flat(_ value: CGFloat) -> Double {
        Double(min(1, max(0, value <= 0.0031308 ? value * 12.92 : 1.055 * pow(value, 1 / 2.4) - 0.055)))
    }
}

struct Composer<First: View>: View {
    private let m: Mobile
    @ObservedObject private var drafts: Drafts
    private let key: String
    private let mentions: [Record]
    private let task: String
    private let hint: String
    private let focus: Focus?
    private let start: String
    private let lines: Int
    private let written: (String) -> Void
    private let first: First
    @State private var preview = false
    @State private var lit = false
    @State private var seen: CGFloat = 0
    @State private var own = Focus()
    @State private var field: Draft
    @Environment(\.look) private var look

    init(
        _ m: Mobile, _ key: String, _ mentions: [Record], _ task: String, hint: String = "", focus: Focus? = nil, start: String = "", lines: Int = 4,
        written: @escaping (String) -> Void = { _ in }, @ViewBuilder first: () -> First
    ) {
        self.m = m
        drafts = m.drafts
        self.key = key
        self.mentions = mentions
        self.task = task
        self.hint = hint
        self.focus = focus
        self.start = start
        self.lines = lines
        self.written = written
        self.first = first()
        let kept = m.drafts[key]
        _field = State(initialValue: Draft(kept.isEmpty ? start : kept))
    }

    private var now: Draft {
        let kept = drafts[key]
        return kept == field.text || (kept.isEmpty && field.text == start) ? field : Draft(kept)
    }

    private var held: Focus { focus ?? own }

    private func put(_ next: Draft) {
        let changed = next.text != now.text
        field = next
        drafts[key] = next.text
        if changed { written(next.text) }
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .bottom, spacing: s(1)) {
                    Sheeted(name: tr("書く"), on: !preview, line: lit ? C.ring : strong) { preview = false }
                    Sheeted(name: tr("プレビュー"), on: preview, line: strong) { preview = true }
                }
                .zIndex(1)
                if preview { shown } else { written(lit ? C.ring : strong) }
            }
            if !preview { Mentions(field: now, people: mentions, pick: put) }
            Wrap {
                first
                if !task.isEmpty { Btn(tr("ファイルを添付"), "paperclip", size: .xs, run: attach) }
            }
        }
        .wide()
    }

    private func written(_ line: Color) -> some View {
        let shape = Corners(0, Round.md, Round.md, Round.md)
        return Field(now, hint: hint, tag: "composer", focus: held, lines: lines, most: Int.max, bare: true, change: put)
            .padding(.horizontal, 11).padding(.vertical, 9)
            .background(Touch { _ in held.request() })
            .background(C.field)
            .clipShape(shape)
            .overlay(shape.stroke(line, lineWidth: 1).padding(0.5).allowsHitTesting(false))
            .background(GeometryReader { room in Color.clear.onAppear { seen = room.size.height }.onChange(of: room.size.height) { seen = $0 } })
            .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidBeginEditingNotification)) { if holds($0) { lit = true } }
            .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidEndEditingNotification)) { if holds($0) { lit = false } }
    }

    private func holds(_ note: Notification) -> Bool { (note.object as? UIView).map { $0 === held.view } ?? false }

    private var shown: some View {
        ZStack(alignment: .topLeading) {
            if now.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { Quiet(tr("プレビューするものがありません"), size: Size.SM) } else {
                Reading(m, screen("prose", ["text": now.text])) { Prose(m, $0.rows("blocks")) }
            }
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(2))
        .frame(maxWidth: .infinity, minHeight: (seen > 0 ? seen : u(88)) - 2, alignment: .topLeading)
        .panel(C.raised, strong, Round.md)
    }

    private func attach() {
        Picker.files(m, many: true) { urls in
            m.run {
                for url in urls {
                    let added = try await m.staged(url) { try await m.send(native("attach", ["id": task, "path": $0.path, "schedule": false])) }
                    put(now.line(added.text("text")))
                }
                try await m.load()
            }
        }
    }
}

extension Composer where First == EmptyView {
    init(
        _ m: Mobile, _ key: String, _ mentions: [Record], _ task: String, hint: String = "", focus: Focus? = nil, start: String = "", lines: Int = 4,
        written: @escaping (String) -> Void = { _ in }
    ) {
        self.init(m, key, mentions, task, hint: hint, focus: focus, start: start, lines: lines, written: written) { EmptyView() }
    }
}

private struct Sheeted: View {
    let name: String
    let on: Bool
    let line: Color
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Txt(name, color: on ? C.foreground : C.mutedText, bold: true, lines: 1)
            .padding(.horizontal, s(3) + 1).padding(.vertical, s(1)).padding(.top, 1)
            .background(alignment: .bottom) { if on { SheetMark() } }
            .press(name, label: name, base: on ? C.accent : .clear, active: C.pressed, on: on, run: run)
            .clipShape(Corners(Round.md, Round.md, 0, 0))
            .overlay { if on { SheetEdge(corner: Round.md).stroke(line, lineWidth: 1).allowsHitTesting(false) } }
            .padding(.bottom, on ? -1 : 0)
    }
}

struct SheetEdge: Shape {
    let corner: CGFloat

    func path(in rect: CGRect) -> Path {
        let left = rect.minX + 0.5, right = rect.maxX - 0.5, top = rect.minY + 0.5
        let round = corner - 0.5
        var path = Path()
        path.move(to: CGPoint(x: left, y: rect.maxY))
        path.addLine(to: CGPoint(x: left, y: top + round))
        path.addArc(center: CGPoint(x: left + round, y: top + round), radius: round, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        path.addLine(to: CGPoint(x: right - round, y: top))
        path.addArc(center: CGPoint(x: right - round, y: top + round), radius: round, startAngle: .degrees(270), endAngle: .degrees(360), clockwise: false)
        path.addLine(to: CGPoint(x: right, y: rect.maxY))
        return path
    }
}

struct SheetMark: View {
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Capsule(style: .circular).fill(C.primary).frame(height: u(2.5)).padding(.horizontal, u(6) + 1).allowsHitTesting(false)
    }
}

struct Dot: View {
    private let on: Bool
    private let tip: String
    private let tag: String
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ on: Bool, _ tip: String, _ tag: String, run: @escaping () -> Void) {
        self.on = on
        self.tip = tip
        self.tag = tag
        self.run = run
    }

    var body: some View {
        let _ = look
        ZStack { if on { Icon("check", size: s(3.5), tint: C.successText) } }
            .frame(width: s(5), height: s(5))
            .press(tag, label: tip, base: on ? C.success : C.raised, active: C.success.opacity(0.3), corner: 99, on: on, run: run)
            .overlay(Circle().strokeBorder(on ? C.success : C.mutedText.opacity(0.6), lineWidth: 1).allowsHitTesting(false))
    }
}

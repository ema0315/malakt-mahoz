import AVFoundation
import MediaPlayer
import SwiftUI
import UIKit

private let PANEL: Color = hex("#0b0b0e")
private let LAMP_WORK: Color = hex("#ffb224")
private let LAMP_REST: Color = hex("#4ade80")
private let CARD_TOP: Color = hex("#2b2b30")
private let CARD_BOTTOM: Color = hex("#1f1f23")
private let CARD_INK: Color = hex("#f4f4f5")
private let TOMATO: Color = hex("#e5432e")
private let UNRIPE: Color = hex("#5fb04a")
private let LEAF: Color = hex("#2f7d3a")
private let VERMILION: Color = hex("#d9412b")
private let PRESETS = [60, 180, 300, 600, 1800]

private let DOTS: [[Int]] = [
    [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e], [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e], [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
    [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e], [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02], [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
    [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e], [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
    [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
]
private let SEGMENTS = [0b1111110, 0b0110000, 0b1101101, 0b1111001, 0b0110011, 0b1011011, 0b1011111, 0b1110000, 0b1111111, 0b1111011]

struct ClockDress {
    let back: String
    let accent: Color?
    let ink: Color?
    let font: String

    init(_ row: Record = Record()) {
        back = row.text("back")
        accent = row.text("accent").isEmpty ? nil : hex(row.text("accent"))
        ink = row.text("ink").isEmpty ? nil : hex(row.text("ink"))
        font = row.text("font")
    }

    func face(_ size: CGFloat) -> UIFont {
        switch font {
        case "sans": return Look.face(size)
        case "serif": return mincho(size)
        case "bold": return Look.face(size, bold: true)
        case "light": return .systemFont(ofSize: size, weight: .light)
        default: return Look.face(size, mono: true)
        }
    }

    func brush(_ size: CGFloat) -> UIFont { font.isEmpty ? mincho(size) : face(size) }

    func ground(_ face: String) -> String { back.isEmpty ? face : ["progress": "minimal"][back] ?? back }
}

@MainActor enum Chime {
    private(set) static var players: [String: AVAudioPlayer] = [:]
    private static var rung = Set<String>()
    private static var turns: [String: Int] = [:]

    static func heard(_ m: Mobile, _ state: Record) {
        for chime in state.rows("chimes") where rung.insert(chime.selfID).inserted { ring(m, chime) }
    }

    static func ring(_ m: Mobile, _ sound: Record) {
        m.run {
            let owner = sound.text("owner")
            let ask = native("clock_sound", ["owner": owner, "field": sound.text("field")])
            let data = try await m.copied(ask) { file, _ in try Data(contentsOf: file) }
            let turn = turns[owner, default: 0] + 1
            turns[owner] = turn
            let next = try await started(data)
            guard turns[owner] == turn else { return stop(next) }
            if let last = players[owner] { stop(last) }
            players[owner] = next
            try await Task.sleep(nanoseconds: 10_000_000_000)
            if players[owner] === next {
                players[owner] = nil
                stop(next)
            }
        }
    }

    private static func started(_ data: Data) async throws -> AVAudioPlayer {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    try AVAudioSession.sharedInstance().setCategory(.playback, options: [.mixWithOthers])
                    let next = try AVAudioPlayer(data: data)
                    next.play()
                    done.resume(returning: next)
                } catch { done.resume(throwing: error) }
            }
        }
    }

    private static func stop(_ player: AVAudioPlayer) { DispatchQueue.global(qos: .userInitiated).async { player.stop() } }
}

struct Moment {
    var label = ""
    var prev = ""
    var secs = 0
    var units: [String] = []
    var countdown = true
    var progress: CGFloat = 0
    var color: Color = .clear
    var work = true
    var dim = false
    var running = false
    var dress = ClockDress()
    var w: CGFloat = 0
    var h: CGFloat = 0

    var share: CGFloat { min(max(progress, 0), 1) }
    var lamp: Color { (dress.accent ?? (work ? LAMP_WORK : LAMP_REST)).opacity(dim ? 0.45 : 1) }
    var ink: Color { dim ? C.mutedText : C.foreground }

    func ink(_ face: String) -> Color {
        if dim { return C.mutedText }
        return dress.ink ?? (["minimal", "jacket", "tomato"].contains(face) ? dress.accent : nil) ?? C.foreground
    }

    func sized(_ size: CGSize) -> Moment {
        var next = self
        next.w = size.width
        next.h = size.height
        return next
    }

    var card: CGFloat {
        let colons = CGFloat(label.filter { $0 == ":" }.count)
        let digits = CGFloat(label.count) - colons
        let units = digits + colons * 0.4 + (digits + colons - 1) * 0.12
        return min(max(min(0.86 * w / max(units, 1), 0.5 * h / 1.45), 20), 140)
    }
}

struct TimeStyle {
    var width: CGFloat?
    var height: CGFloat?
    var font: CGFloat
    var mono = true

    static func fixed(_ width: CGFloat, _ height: CGFloat, _ font: CGFloat) -> TimeStyle { TimeStyle(width: u(width), height: u(height), font: u(font)) }

    static func of(_ face: String, _ r: Moment) -> TimeStyle {
        let long = r.label.count > 5
        switch face {
        case "jacket": return long ? fixed(160, 44, 30) : fixed(160, 52, 42)
        case "analog", "roman", "hourglass", "tomato": return long ? fixed(150, 34, 24) : fixed(150, 36, 28)
        case "dots", "segments": return TimeStyle(font: u(40))
        case "flip": return TimeStyle(height: r.card * 1.45, font: r.card * 1.05)
        case "minimal":
            let font = max(min(0.84 * r.w / (0.6 * CGFloat(max(r.label.count, 1))), 0.5 * r.h), 24)
            return TimeStyle(height: font * 1.1, font: font)
        case "kanji": return TimeStyle(font: u(40), mono: false)
        default: return fixed(176, 52, 40)
        }
    }
}

private struct Brush {
    let to: GraphicsContext

    func stroke(_ points: [CGPoint], _ width: CGFloat, _ color: Color) {
        var path = Path()
        path.addLines(points)
        to.stroke(path, with: .color(color), lineWidth: width)
    }

    func fill(_ points: [CGPoint], _ color: Color) {
        var path = Path()
        path.addLines(points)
        path.closeSubpath()
        to.fill(path, with: .color(color))
    }

    func dot(_ center: CGPoint, _ size: CGFloat, _ color: Color) {
        to.fill(Path(ellipseIn: CGRect(x: center.x - size / 2, y: center.y - size / 2, width: size, height: size)), with: .color(color))
    }
}

private func spot(_ center: CGPoint, _ radius: CGFloat, _ turn: CGFloat) -> CGPoint {
    let angle = 2 * CGFloat.pi * turn - CGFloat.pi / 2
    return CGPoint(x: center.x + radius * cos(angle), y: center.y + radius * sin(angle))
}

private func circle(_ center: CGPoint, _ radius: CGFloat, _ from: CGFloat = 0, _ to: CGFloat = 1) -> [CGPoint] {
    let steps = max(2, Int((abs(to - from) * 120).rounded(.up)))
    return (0...steps).map { spot(center, radius, from + (to - from) * CGFloat($0) / CGFloat(steps)) }
}

private func hands(_ secs: Int, _ countdown: Bool) -> (CGFloat, CGFloat) {
    let minute = CGFloat(max(secs, 0) % 3600) / 3600
    let second = CGFloat(max(secs, 0) % 60) / 60
    if !countdown { return (minute, second) }
    return ((1 - minute).truncatingRemainder(dividingBy: 1), (1 - second).truncatingRemainder(dividingBy: 1))
}

private func bulb(_ depth: CGFloat) -> CGFloat { pow(sin(min(max(depth, 0), 1) * CGFloat.pi / 2), 0.8) }

private func sandLevel(_ share: CGFloat) -> CGFloat {
    let steps = 200
    let widths = (0..<steps).map { bulb((CGFloat($0) + 0.5) / CGFloat(steps)) }
    let whole = widths.reduce(0, +) * min(max(share, 0), 1)
    var sum: CGFloat = 0
    for (at, width) in widths.enumerated() {
        sum += width
        if sum >= whole { return CGFloat(at + 1) / CGFloat(steps) }
    }
    return 1
}

private func serif(_ size: CGFloat) -> UIFont { UIFont(name: "TimesNewRomanPSMT", size: size) ?? .systemFont(ofSize: size) }
private func mincho(_ size: CGFloat) -> UIFont { UIFont(name: "HiraMinProN-W3", size: size) ?? .systemFont(ofSize: size) }

private struct Ring: View {
    let progress: CGFloat
    let color: Color

    var body: some View {
        Canvas { context, size in
            let brush = Brush(to: context)
            let center = CGPoint(x: size.width / 2, y: size.height / 2)
            let radius = (min(size.width, size.height) - u(8)) / 2
            brush.stroke(circle(center, radius), u(8), C.muted)
            if progress > 0 { brush.stroke(circle(center, radius, 0, min(progress, 1)), u(8), color) }
        }
    }
}

private struct Glass: View {
    let progress: CGFloat

    var body: some View {
        Canvas { context, size in
            let brush = Brush(to: context)
            let radius = min(size.width, size.height) / 2
            let center = CGPoint(x: size.width / 2, y: size.height / 2)
            let dark = Look.dark
            let tints = Gradient(colors: [C.background.opacity(dark ? 0.18 : 0.3), C.background.opacity(dark ? 0.5 : 0.62)])
            context.fill(
                Path(ellipseIn: CGRect(origin: .zero, size: size)),
                with: .linearGradient(tints, startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height))
            )
            brush.stroke(circle(center, radius - u(0.75)), u(1.5), Color.white.opacity(dark ? 0.28 : 0.6))
            brush.stroke(circle(center, radius - u(3)), u(1), Color.black.opacity(0.1))
            brush.stroke(circle(center, radius - u(4.5), 0.78, 0.97), u(3), Color.white.opacity(0.75))
            brush.stroke(circle(center, radius - u(4.5), 0.3, 0.44), u(2), Color.white.opacity(0.35))
            if progress > 0 { brush.stroke(circle(center, radius - u(10), 0, min(progress, 1)), u(2.5), Color.white.opacity(0.9)) }
        }
    }
}

private struct Dial: View {
    let r: Moment
    let roman: Bool
    let status: String

    var body: some View {
        let size = max(min(0.9 * r.w, r.h - u(roman ? 64 : 84)), 110)
        ZStack(alignment: .top) {
            Canvas { context, area in draw(Brush(to: context), area) }
            if roman {
                Text(verbatim: status).font(Font(serif(letters(Size.XS)))).foregroundColor(C.mutedText)
                    .padding(.top, size / 2 * 1.26)
            }
        }
        .frame(width: size, height: size)
    }

    private func draw(_ brush: Brush, _ area: CGSize) {
        let center = CGPoint(x: area.width / 2, y: area.height / 2)
        let radius = min(area.width, area.height) / 2 - u(1)
        let ink = C.foreground
        let (minute, second) = hands(r.secs, r.countdown)
        if roman { romanPlate(brush, center, radius, ink) } else { plate(brush, center, radius, ink, minute) }
        let hours = min(r.secs / 3600, 6)
        for at in 0..<max(hours, 0) {
            let across = (CGFloat(at) - CGFloat(hours - 1) / 2) * u(9)
            brush.fill(circle(CGPoint(x: center.x + across, y: center.y - radius * 0.3), u(2.5)), ink.opacity(0.7))
        }
        let reach: CGFloat = roman ? 0.56 : 0.8
        brush.stroke([spot(center, radius * 0.1, minute + 0.5), spot(center, radius * reach, minute)], u(roman ? 3 : 3.5), ink)
        brush.stroke(
            [spot(center, radius * 0.16, second + 0.5), spot(center, radius * (reach + 0.06), second)], u(1.25), roman ? r.color : ink.opacity(0.55)
        )
        brush.fill(circle(center, u(4.5)), ink)
        brush.fill(circle(center, u(1.75)), C.muted)
    }

    private func plate(_ brush: Brush, _ center: CGPoint, _ radius: CGFloat, _ ink: Color, _ minute: CGFloat) {
        brush.fill(circle(center, radius), C.muted.opacity(0.7))
        var from: CGFloat = r.countdown ? minute : 0
        var to: CGFloat = r.countdown ? 1 : minute
        if r.countdown && r.secs % 3600 == 0 {
            from = 0
            to = r.secs > 0 ? 1 : 0
        }
        if to - from > 0.001 { brush.fill([center] + circle(center, radius * 0.86, from, to), r.color.opacity(0.85)) }
        for at in 0..<60 {
            let turn = CGFloat(at) / 60
            let long = at % 5 == 0
            brush.stroke([spot(center, radius * (long ? 0.88 : 0.93), turn), spot(center, radius * 0.97, turn)], u(long ? 2 : 1), ink.opacity(long ? 0.85 : 0.35))
        }
    }

    private func romanPlate(_ brush: Brush, _ center: CGPoint, _ radius: CGFloat, _ ink: Color) {
        brush.stroke(circle(center, radius - u(1)), u(2), ink)
        brush.stroke(circle(center, radius - u(5)), u(0.75), ink.opacity(0.6))
        brush.stroke(circle(center, radius * 0.66), u(0.75), ink.opacity(0.35))
        for at in 0..<60 {
            let turn = CGFloat(at) / 60
            let long = at % 5 == 0
            brush.stroke([spot(center, radius * (long ? 0.6 : 0.63), turn), spot(center, radius * 0.66, turn)], u(long ? 1.5 : 0.75), ink.opacity(long ? 0.8 : 0.4))
        }
        for (at, text) in ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"].enumerated() {
            numeral(brush, center, radius, text, 2 * CGFloat.pi * CGFloat(at + 1) / 12, ink)
        }
    }

    private func numeral(_ brush: Brush, _ center: CGPoint, _ radius: CGFloat, _ text: String, _ angle: CGFloat, _ ink: Color) {
        let height = radius * 0.17
        let gap = 0.16 * height
        func wide(_ letter: Character) -> CGFloat { (letter == "I" ? 0.2 : 0.62) * height }
        let total = text.reduce(CGFloat(0)) { $0 + wide($1) } + gap * CGFloat(text.count - 1)
        func place(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            let along = radius * 0.81 + y
            return CGPoint(x: center.x + along * sin(angle) + x * cos(angle), y: center.y - along * cos(angle) + x * sin(angle))
        }
        let top = height / 2
        let bottom = -height / 2
        let thick = max(radius * 0.026, 1.6)
        let thin = max(radius * 0.011, 0.8)
        var left = -total / 2
        for letter in text {
            let right = left + wide(letter)
            let mid = (left + right) / 2
            if letter == "I" {
                brush.stroke([place(mid, top), place(mid, bottom)], thick, ink)
            } else if letter == "V" {
                brush.stroke([place(left, top), place(mid, bottom)], thick, ink)
                brush.stroke([place(right, top), place(mid, bottom)], thin, ink)
            } else {
                brush.stroke([place(left, top), place(right, bottom)], thick, ink)
                brush.stroke([place(right, top), place(left, bottom)], thin, ink)
            }
            left = right + gap
        }
        let over = 0.12 * height
        for y in [top, bottom] { brush.stroke([place(-total / 2 - over, y), place(total / 2 + over, y)], thin, ink) }
    }
}

private struct Hourglass: View {
    let r: Moment

    var body: some View {
        Canvas { context, area in draw(Brush(to: context), area) }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func draw(_ brush: Brush, _ area: CGSize) {
        let ink = C.foreground
        let tall = min(area.height - u(16), area.width * 1.5)
        let half = tall / 2
        let wide = tall * 0.3
        let neck = u(3)
        let x = area.width / 2
        let y = area.height / 2
        func side(_ depth: CGFloat, _ pad: CGFloat) -> CGFloat { max(neck + (wide - neck) * bulb(depth) - pad, neck * 0.6) }
        func level(_ depth: CGFloat, _ up: Bool) -> CGFloat { up ? y - half * depth : y + half * depth }
        func body(_ from: CGFloat, _ to: CGFloat, _ up: Bool, _ pad: CGFloat) -> [CGPoint] {
            let depths = (0...40).map { from + (to - from) * CGFloat($0) / 40 }
            let left = depths.map { CGPoint(x: x - side($0, pad), y: level($0, up)) }
            return left + depths.reversed().map { CGPoint(x: x + side($0, pad), y: level($0, up)) }
        }
        for up in [true, false] { brush.fill(body(0, 1, up, 0), ink.opacity(0.06)) }
        let sand = sandLevel(1 - r.share)
        if r.share < 1 { brush.fill(body(0, sand * 0.94, true, u(4)), r.color) }
        if r.share > 0 { brush.fill(body(sand * 0.94 + 0.03, 0.97, false, u(4)), r.color) }
        if r.running && r.share > 0 && r.share < 1 {
            brush.stroke([CGPoint(x: x, y: y - neck), CGPoint(x: x, y: level(0.97, false))], u(1.5), r.color)
        }
        for up in [true, false] {
            for sign in [CGFloat(-1), CGFloat(1)] {
                let edge = (0...40).map { step -> CGPoint in
                    let depth = CGFloat(step) / 40
                    return CGPoint(x: x + sign * side(depth, 0), y: level(depth, up))
                }
                brush.stroke(edge, u(2), ink.opacity(0.8))
            }
        }
        for at in [y - half, y + half] {
            let bar = CGRect(x: x - wide - u(8), y: at - u(3.5), width: 2 * wide + u(16), height: u(7))
            brush.to.fill(Path(roundedRect: bar, cornerRadius: u(3.5)), with: .color(ink))
        }
    }
}

private struct Tomato: View {
    let r: Moment

    var body: some View {
        Canvas { context, area in draw(Brush(to: context), area) }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func draw(_ brush: Brush, _ area: CGSize) {
        let left = 1 - r.share
        let color = r.work ? TOMATO : UNRIPE
        let radius = min((area.height - u(30)) / 2, area.width * 0.36)
        let rx = radius * 1.08
        let ry = radius * 0.94
        let x = area.width / 2
        let y = area.height / 2 + u(10)
        func arc(_ from: CGFloat, _ to: CGFloat) -> [CGPoint] {
            (0...96).map { step -> CGPoint in
                let angle = from + (to - from) * CGFloat(step) / 96
                return CGPoint(x: x + rx * cos(angle), y: y + ry * sin(angle))
            }
        }
        brush.fill(arc(0, 2 * CGFloat.pi), color.opacity(0.2))
        if left > 0 {
            let from = asin(min(max(1 - 2 * left, -1), 1))
            brush.fill(arc(from, CGFloat.pi - from), color.opacity(r.dim ? 0.55 : 1))
        }
        let shine = (0...32).map { step -> CGPoint in
            let angle = 2 * CGFloat.pi * CGFloat(step) / 32
            return CGPoint(x: x - rx * 0.42 + rx * 0.2 * cos(angle), y: y - ry * 0.38 + ry * 0.11 * sin(angle))
        }
        brush.fill(shine, Color.white.opacity(0.22))
        let top = CGPoint(x: x, y: y - ry + radius * 0.07)
        brush.stroke([top, CGPoint(x: x + radius * 0.05, y: y - ry - radius * 0.2)], radius * 0.07, LEAF)
        func flat(_ point: CGPoint) -> CGPoint { CGPoint(x: point.x, y: top.y + (point.y - top.y) * 0.55) }
        for at in 0..<5 {
            let turn = CGFloat(at) / 5 + 0.1
            brush.fill(
                [top, flat(spot(top, radius * 0.16, turn - 0.08)), flat(spot(top, radius * 0.4, turn)), flat(spot(top, radius * 0.16, turn + 0.08))], LEAF
            )
        }
    }
}

private struct Glyphs: View {
    let label: String
    let color: Color
    let dots: Bool

    var body: some View {
        Canvas { context, area in draw(Brush(to: context), area) }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func draw(_ brush: Brush, _ area: CGSize) {
        let digit: CGFloat = dots ? 5 / 7 : 0.54
        let colon: CGFloat = dots ? 1 / 7 : 0.16
        let gap: CGFloat = dots ? 1.4 / 7 : 0.16
        let colons = CGFloat(label.filter { $0 == ":" }.count)
        let count = CGFloat(label.count)
        let units = (count - colons) * digit + colons * colon + (count - 1) * gap
        let tall = max(min(area.width / max(units, 0.1), area.height), 7)
        var x = area.width / 2 - units * tall / 2
        let y = area.height / 2 - tall / 2
        for letter in label {
            let wide = (letter == ":" ? colon : digit) * tall
            let box = CGRect(x: x, y: y, width: wide, height: tall)
            if dots { paintDots(brush, letter, box) } else { paintSegments(brush, letter, box) }
            x += wide + gap * tall
        }
    }

    private func paintDots(_ brush: Brush, _ letter: Character, _ box: CGRect) {
        let cell = box.height / 7
        func dot(_ column: Int, _ row: Int, _ on: Bool) {
            let center = CGPoint(x: box.minX + (CGFloat(column) + 0.5) * cell, y: box.minY + (CGFloat(row) + 0.5) * cell)
            if on { brush.dot(center, cell * 1.12, color.opacity(0.14)) }
            brush.dot(center, cell * 0.68, on ? color : Color.white.opacity(0.055))
        }
        guard let digit = letter.wholeNumberValue else {
            for row in [2, 4] { dot(0, row, true) }
            return
        }
        for (row, bits) in DOTS[digit].enumerated() {
            for column in 0..<5 { dot(column, row, (bits >> (4 - column)) & 1 == 1) }
        }
    }

    private func paintSegments(_ brush: Brush, _ letter: Character, _ box: CGRect) {
        func lean(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x + (box.midY - y) * 0.09, y: y) }
        guard let digit = letter.wholeNumberValue else {
            let half = box.width * 0.31
            for at in [0.32, 0.68] {
                let y = box.minY + box.height * CGFloat(at)
                brush.fill(
                    [lean(box.midX - half, y - half), lean(box.midX + half, y - half), lean(box.midX + half, y + half), lean(box.midX - half, y + half)], color
                )
            }
            return
        }
        let thick = box.width * 0.2
        let gap = thick * 0.14
        let k = thick / 2
        func across(_ from: CGFloat, _ to: CGFloat, _ y: CGFloat) -> [CGPoint] {
            let a = from + gap
            let b = to - gap
            return [lean(a, y), lean(a + k, y - k), lean(b - k, y - k), lean(b, y), lean(b - k, y + k), lean(a + k, y + k)]
        }
        func down(_ x: CGFloat, _ from: CGFloat, _ to: CGFloat) -> [CGPoint] {
            let a = from + gap
            let b = to - gap
            return [lean(x, a), lean(x + k, a + k), lean(x + k, b - k), lean(x, b), lean(x - k, b - k), lean(x - k, a + k)]
        }
        let left = box.minX + k
        let right = box.maxX - k
        let top = box.minY + k
        let mid = box.midY
        let bottom = box.maxY - k
        let bars = [
            across(left, right, top), down(right, top, mid), down(right, mid, bottom), across(left, right, bottom), down(left, mid, bottom),
            down(left, top, mid), across(left, right, mid),
        ]
        for (at, bar) in bars.enumerated() { brush.fill(bar, (SEGMENTS[digit] >> (6 - at)) & 1 == 1 ? color : Color.white.opacity(0.05)) }
    }
}

private struct Leaf: View, Animatable {
    let now: String
    let before: String
    let wide: CGFloat
    let font: UIFont
    let ink: Color
    var turn: CGFloat

    nonisolated var animatableData: CGFloat {
        get { turn }
        set { turn = newValue }
    }

    private var tall: CGFloat { wide * 1.45 }
    private var half: CGFloat { tall / 2 }
    private var fold: CGFloat { pow(min(max(turn * 2, 0), 1), 2) }
    private var fall: CGFloat { 1 - pow(1 - min(max(turn * 2 - 1, 0), 1), 2) }

    var body: some View {
        ZStack(alignment: .top) {
            upper(now, half, 0)
            lower(now, half)
            if turn < 1 {
                lower(before, half)
                upper(before, half * (1 - fold), 0.35 * fold)
                lower(now, half * fall)
            }
            Rectangle().fill(Color.black.opacity(0.55)).frame(width: wide, height: 1.25).padding(.top, half - 0.625)
        }
        .frame(width: wide, height: tall, alignment: .top)
        .shadow(color: Color.black.opacity(0.18), radius: 4, x: 0, y: 3)
    }

    private func letter(_ text: String) -> some View {
        Text(verbatim: text).font(Font(font)).foregroundColor(ink).frame(width: wide, height: tall)
    }

    private func upper(_ text: String, _ high: CGFloat, _ shade: Double) -> some View {
        letter(text).offset(y: half).frame(width: wide, height: max(high, 0), alignment: .bottom)
            .background(CARD_TOP).overlay(Color.black.opacity(shade))
            .clipShape(Corners(wide * 0.12, wide * 0.12, 0, 0))
            .frame(height: half, alignment: .bottom)
    }

    private func lower(_ text: String, _ high: CGFloat) -> some View {
        letter(text).offset(y: -half).frame(width: wide, height: max(high, 0), alignment: .top)
            .background(CARD_BOTTOM)
            .clipShape(Corners(0, 0, wide * 0.12, wide * 0.12))
            .padding(.top, half)
    }
}

private struct FlipCard: View {
    let letter: String
    let wide: CGFloat
    let dress: ClockDress
    @State private var before: String
    @State private var turn: CGFloat = 1

    init(letter: String, wide: CGFloat, dress: ClockDress) {
        self.dress = dress
        self.letter = letter
        self.wide = wide
        _before = State(initialValue: letter)
    }

    var body: some View {
        Leaf(now: letter, before: before, wide: wide, font: dress.face(wide * 1.05), ink: dress.ink ?? dress.accent ?? CARD_INK, turn: turn)
            .onChange(of: letter) { _ in
                guard !Look.still else { return }
                turn = 0
                withAnimation(.linear(duration: 0.42)) { turn = 1 }
                let shown = letter
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 430_000_000)
                    before = shown
                }
            }
    }
}

private struct Flip: View {
    let r: Moment

    var body: some View {
        let wide = r.card
        HStack(spacing: wide * 0.12) {
            ForEach(Array(r.label.enumerated()), id: \.offset) { _, letter in
                if letter == ":" {
                    VStack(spacing: wide * 1.45 * 0.2) {
                        Circle().fill(CARD_TOP).frame(width: wide * 0.13, height: wide * 0.13)
                        Circle().fill(CARD_TOP).frame(width: wide * 0.13, height: wide * 0.13)
                    }
                    .frame(width: wide * 0.4)
                } else {
                    FlipCard(letter: String(letter), wide: wide, dress: r.dress)
                }
            }
        }
    }
}

private struct Tategaki: View {
    let r: Moment

    var body: some View {
        let big = r.units.dropLast().map { $0.hasSuffix("時") ? $0 + "間" : $0 }.joined()
        let rows = CGFloat(max(big.count, 4))
        let font = max(min(0.72 * r.h / (rows * 1.12), 0.17 * r.w), 14)
        HStack(alignment: .top, spacing: font * 0.45) {
            column(r.units.last ?? "", font * 0.58, C.mutedText)
            Rectangle().fill((r.dress.accent ?? VERMILION).opacity(0.22)).frame(width: u(2), height: font * 1.12 * rows)
                .overlay(alignment: .top) { Rectangle().fill(r.dress.accent ?? VERMILION).frame(height: font * 1.12 * rows * r.share) }
            column(big, font, r.dress.ink ?? r.ink)
        }
    }

    private func column(_ text: String, _ size: CGFloat, _ color: Color) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(text.enumerated()), id: \.offset) { _, letter in
                Text(verbatim: String(letter)).font(Font(r.dress.brush(size))).foregroundColor(color).frame(height: size * 1.12)
            }
        }
    }
}

private struct Track: View {
    let share: CGFloat
    let color: Color
    let back: Color

    var body: some View {
        GeometryReader { room in
            Capsule(style: .circular).fill(back).overlay(alignment: .leading) {
                Capsule(style: .circular).fill(color).frame(width: room.size.width * share)
            }
        }
        .frame(height: u(3))
        .clipShape(Capsule(style: .circular))
    }
}

private struct Flash: View {
    let color: Color
    let round: Bool
    @State private var out = false

    var body: some View {
        RoundedRectangle(cornerRadius: round ? 2_000 : u(14), style: .circular)
            .strokeBorder(color, lineWidth: 4)
            .padding(out ? -u(10) : 0)
            .opacity(out ? 0 : 1)
            .onAppear { withAnimation(.linear(duration: 0.8).repeatCount(3, autoreverses: false)) { out = true } }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

struct Rounds: Equatable {
    let done: Int
    let all: Int
    let worked: String
}

struct ClockFace: View {
    let face: String
    let base: Moment
    let status: String
    var rounds: Rounds? = nil
    var flash = 0
    var art: UIImage? = nil
    var change: (() -> Void)? = nil
    var editor: ((TimeStyle) -> AnyView)? = nil
    @Environment(\.look) private var look
    @Environment(\.layers) private var layers

    var body: some View {
        let _ = look
        GeometryReader { room in
            frame(base.sized(room.size))
                .frame(width: room.size.width, height: room.size.height)
                .overlay { if flash > 0 && !round { Flash(color: base.color, round: false).id(flash) } }
                .id(face)
                .transition(.opacity)
        }
        .frame(minHeight: u(150))
        .animation(quint(0.22), value: face)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("face:\(face)")
    }

    private var round: Bool { face == "ring" || face == "jacket" }

    @ViewBuilder private func frame(_ r: Moment) -> some View {
        switch face {
        case "jacket": jacket(r)
        case "analog": VStack(spacing: s(1)) { Dial(r: r, roman: false, status: ""); time(r); state(C.mutedText); dots }
        case "roman": VStack(spacing: s(1)) { Dial(r: r, roman: true, status: status); time(r); dots }
        case "hourglass": VStack(spacing: s(1)) { Hourglass(r: r); time(r); state(C.mutedText) }
        case "tomato": VStack(spacing: s(1)) { Tomato(r: r); time(r); state(C.mutedText); dots }
        case "dots", "segments": VStack(spacing: s(2)) { panel(r); dots }
        case "kanji": VStack(spacing: s(3)) { time(r); state(C.mutedText); dots }
        case "flip":
            VStack(spacing: s(3)) {
                state(C.mutedText)
                time(r)
                Track(share: r.share, color: r.color, back: C.muted).frame(width: r.w / 2)
                dots
            }
        case "minimal": VStack(spacing: s(1)) { state(C.mutedText); time(r); dots }
        default: ring(r)
        }
    }

    private func ring(_ r: Moment) -> some View {
        let side = min(u(188), r.w, r.h)
        return ZStack {
            Ring(progress: r.progress, color: r.color)
            VStack(spacing: s(1)) { state(C.mutedText); time(r); dots }
            if flash > 0 { Flash(color: r.color, round: true).id(flash) }
        }
        .frame(width: side, height: side)
    }

    private func jacket(_ r: Moment) -> some View {
        let side = max(min(0.74 * r.w, 0.96 * r.h), 150)
        return ZStack {
            if let art, ["", "jacket"].contains(r.dress.back) {
                GeometryReader { room in
                    let at = room.frame(in: .named("clock"))
                    Image(uiImage: art).resizable().aspectRatio(contentMode: .fill)
                        .frame(width: r.w + s(6), height: max(r.h, r.w)).blur(radius: 24)
                        .offset(x: -at.minX, y: -at.minY)
                }
                .clipShape(Circle())
            }
            Glass(progress: r.progress)
            VStack(spacing: s(1)) { state(C.foreground.opacity(0.75)); time(r); dots }
            if flash > 0 { Flash(color: r.color, round: true).id(flash) }
        }
        .frame(width: side, height: side)
    }

    private func panel(_ r: Moment) -> some View {
        VStack(spacing: s(2)) {
            Txt(status, size: Size.XS, color: r.lamp.opacity(0.7), lines: 1)
            time(r)
            Track(share: r.share, color: r.lamp, back: r.lamp.opacity(0.14))
        }
        .padding(u(14))
        .pane(u(14), tint: PANEL.opacity(Look.solid ? 1 : 0.8), line: Color.white.opacity(0.08))
    }

    private func state(_ color: Color) -> some View { Txt(status, size: Size.SM, color: color, lines: 1).accessibilityIdentifier("clock-status") }

    @ViewBuilder private var dots: some View {
        if let rounds {
            HStack(spacing: s(1)) {
                ForEach(0..<max(rounds.all, 0), id: \.self) { at in
                    if at < rounds.done { Circle().fill(base.color).frame(width: u(7), height: u(7)) }
                    else { Circle().strokeBorder(C.border, lineWidth: 1).frame(width: u(7), height: u(7)) }
                }
            }
            .tap("rounds", label: tr("{done} / {all} 回　{worked}", ["done": rounds.done, "all": rounds.all, "worked": rounds.worked]), more: "", hold: { layers?.tip(rounds.worked, $0) }, at: { layers?.tip(rounds.worked, $0) })
        }
    }

    @ViewBuilder private func time(_ r: Moment) -> some View {
        let style = TimeStyle.of(face, r)
        if let editor {
            editor(style)
        } else if let change {
            digits(r, style).press("time", label: r.label, active: C.muted, corner: Round.md, hold: nil, run: change)
        } else {
            digits(r, style).accessibilityElement(children: .ignore).accessibilityLabel(Text(verbatim: r.label)).accessibilityIdentifier("time")
        }
    }

    @ViewBuilder private func digits(_ r: Moment, _ style: TimeStyle) -> some View {
        switch face {
        case "dots", "segments": Glyphs(label: r.label, color: r.lamp, dots: face == "dots")
        case "flip": Flip(r: r).frame(maxWidth: .infinity)
        case "kanji": Tategaki(r: r)
        default:
            Text(verbatim: r.label).font(Font(r.dress.face(style.font))).foregroundColor(r.ink(face)).lineLimit(1).minimumScaleFactor(0.5)
                .frame(width: style.width, height: style.height)
                .frame(maxWidth: style.width == nil ? .infinity : nil)
        }
    }
}

struct ClockBack: View {
    @ObservedObject var m: Mobile
    let face: String
    let owner: String
    let share: CGFloat
    let color: Color
    var art: UIImage? = nil

    var body: some View {
        if face == "scene" {
            Reading(m, screen("clock_back", ["owner": owner])) { Scene($0) }
        } else if face == "minimal" {
            GeometryReader { room in
                Rectangle().fill(color.opacity(0.16)).frame(height: room.size.height * min(max(share, 0), 1))
                    .frame(maxHeight: .infinity, alignment: .bottom)
            }
        } else if face == "jacket" {
            if let art {
                GeometryReader { room in
                    Image(uiImage: art).resizable().aspectRatio(contentMode: .fill).frame(width: room.size.width, height: room.size.height).clipped()
                        .overlay(LinearGradient(
                            stops: [.init(color: C.background.opacity(0.05), location: 0.35), .init(color: C.background.opacity(0.78), location: 1)],
                            startPoint: .top, endPoint: .bottom
                        ))
                }
            } else {
                ZStack { Icon("music", size: u(170), tint: C.mutedText.opacity(0.14)) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity).background(C.muted.opacity(0.5))
            }
        }
    }
}

@MainActor final class Ticker: ObservableObject {
    @Published private(set) var state = Record()
    @Published private(set) var before: [String: String] = [:]
    @Published private(set) var flash = 0
    private let focus: Bool

    init(_ focus: Bool) { self.focus = focus }

    var running: Bool { state.flag(focus ? "active" : "running") }

    func read(_ m: Mobile, _ command: String? = nil, _ task: String? = nil, _ length: Int? = nil) async throws {
        let was = running
        let next = try await m.send(native("clock", ["command": command, "task": task, "length": length]))
        before = ["timer": state.text("timer"), "focus": state.text("focus")]
        state = next
        if was && !running && command == nil && !Look.still { flash += 1 }
        Chime.heard(m, next)
        if command != nil { try await m.clockChanged() }
    }

    func tick(_ m: Mobile, _ command: String, _ task: String? = nil, _ length: Int? = nil) {
        m.run { [self] in try await read(m, command, task, length) }
    }

    func follow(_ m: Mobile) async {
        repeat {
            do { try await read(m) } catch {
                if !(error is CancellationError) { m.fail(error.localizedDescription) }
                return
            }
            let left = 1_000 - Int(Date().timeIntervalSince1970 * 1_000) % 1_000
            try? await Task.sleep(nanoseconds: UInt64(left + 20) * 1_000_000)
        } while running && !Task.isCancelled
    }
}

private struct ClockBar<Tools: View>: View {
    let title: String
    let back: (() -> Void)?
    let tools: Tools

    init(_ title: String = "", back: (() -> Void)? = nil, @ViewBuilder tools: () -> Tools) {
        self.title = title
        self.back = back
        self.tools = tools()
    }

    var body: some View {
        if let back {
            HStack(spacing: s(0.5)) {
                Btn(icon: "arrow-left", fill: .ghost, size: .xs, tip: tr("戻る"), run: back)
                Txt(title, size: Size.SM, lines: 1).padding(.horizontal, s(1)).wide()
                tools
            }
            .padding(.horizontal, s(1))
            .frame(height: TOUCH)
            .bottomLine()
            .snug()
        } else {
            Cluster { tools }
                .wide(.trailing)
                .padding(.horizontal, 6).padding(.vertical, 6)
                .snug()
        }
    }
}

private extension Mobile {
    func pickFace(_ at: CGRect, _ clock: Ticker, _ key: String) {
        let now = clock.state.text(key)
        let owner = key == "face" ? "timer" : "pomodoro"
        let faces = clock.state.rows(key + "s").map { row in
            Choice(row.text("name"), "", row.selfID == now) { [self] in clock.tick(self, key, row.selfID) }
        }
        run { [self] in
            let rows = try await read(screen("menu", ["of": "clock", "owner": owner])).rows("items")
            layers.menu(at, faces + choices(rows) { [self] in dressClock(owner, $0) })
        }
    }

    func dressClock(_ owner: String, _ next: Record) {
        switch next.text("pick") {
        case "":
            run { [self] in try await styled(edit("clock_style", ["owner": owner, "set": next.obj("set")])) }
        case "background":
            Picker.photo(self) { [self] data, _ in
                run { [self] in
                    guard let image = Shrink.image(data, 2_048)?.jpegData(compressionQuality: 0.9) else { throw Failure(tr("画像を読み込めませんでした")) }
                    let folder = try Folder.fresh()
                    defer { Folder.remove(folder) }
                    let file = folder.appendingPathComponent("background.jpg")
                    try image.write(to: file)
                    try await styled(edit("clock_file", ["owner": owner, "field": "background", "path": file.path]))
                }
            }
        case let field:
            Picker.files(self, [.audio]) { [self] urls in
                guard let url = urls.first else { return }
                run { [self] in
                    _ = try await staged(url) { try await self.styled(edit("clock_file", ["owner": owner, "field": field, "path": $0.path])) }
                }
            }
        }
    }

    func styled(_ ask: Record) async throws {
        let done = try await send(ask)
        try await clockChanged()
        if let ring = done.maybe("ring") { Chime.ring(self, ring) }
    }
}

private struct Toggler: View {
    let running: Bool
    let run: () -> Void

    var body: some View {
        Btn(icon: running ? "pause" : "play", size: .l, tip: running ? tr("一時停止") : tr("開始"), tag: "clock-toggle", corner: 99, run: run)
    }
}

struct TimerPage: View {
    @ObservedObject var m: Mobile
    @StateObject private var clock = Ticker(false)
    @StateObject private var music = Music()
    @State private var editing = false
    @State private var draft = ""
    @State private var focus = Focus()
    @Environment(\.look) private var look

    private var state: Record { clock.state }
    private var countdown: Bool { state.text("mode") != "stopwatch" }
    private var run: String { state.text("run") }
    private var dress: ClockDress { ClockDress(state.obj("style")) }
    private var color: Color { dress.accent ?? (run == "done" ? C.success : C.primary) }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            ClockBar {
                Btn(icon: "hourglass", fill: .ghost, size: .s, tip: tr("カウントダウン"), tag: "countdown", on: countdown) { send("countdown") }
                Btn(icon: "timer", fill: .ghost, size: .s, tip: tr("ストップウォッチ"), tag: "stopwatch", on: !countdown) { send("stopwatch") }
                Btn(icon: "palette", fill: .ghost, size: .s, tip: tr("表示テーマ"), place: { m.pickFace($0, clock, "face") })
            }
            VStack(spacing: s(3)) {
                if state.has("face") { shown } else { Spacer(minLength: 0) }
                presets.frame(minHeight: max(u(28), 32))
                controls
            }
            .padding(s(3))
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ClockBack(m: m, face: dress.ground(state.text("face")), owner: "timer", share: CGFloat(state.num("progress")), color: color, art: music.art))
            .coordinateSpace(name: "clock")
        }
        .task(id: "\(clock.running)|\(m.stamp)|\(m.profile)") { await clock.follow(m) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("timer-page")
    }

    private var moment: Moment {
        Moment(
            label: state.text("timer"), prev: clock.before["timer"] ?? "", secs: state.int("seconds"), units: state.strings("kanji"), countdown: countdown,
            progress: CGFloat(state.num("progress")), color: color, work: run != "done", dim: run == "paused", running: clock.running, dress: dress
        )
    }

    private var shown: some View {
        let change: (() -> Void)? = countdown && !clock.running ? { start() } : nil
        let editor: ((TimeStyle) -> AnyView)? = editing ? { AnyView(field($0)) } : nil
        return ClockFace(
            face: state.text("face"), base: moment, status: state.text("status"), flash: clock.flash, art: music.art, change: change, editor: editor
        )
    }

    private func field(_ style: TimeStyle) -> some View {
        Entry(
            draft, tip: tr("時間"), tag: "timer-input", focus: focus, all: true, kind: .numbersAndPunctuation, size: min(style.font, u(40)) / Look.rem,
            align: .center, leave: { editing = false }, done: commit
        ) { draft = $0 }
        .snug()
        .frame(width: u(176))
    }

    private var presets: some View {
        Wrap(gap: s(1)) {
            if countdown && !clock.running {
                ForEach(PRESETS, id: \.self) { length in
                    Chip(tr("{n} 分", ["n": length / 60]), run == "ready" && state.int("length") == length, tag: "preset:\(length)") {
                        clock.tick(m, "length", nil, length)
                    }
                }
            }
        }
    }

    private var controls: some View {
        HStack(spacing: s(3)) {
            ZStack { Btn(icon: "rotate-ccw", fill: .ghost, tip: tr("リセット"), enabled: run != "ready") { send("reset") } }.frame(width: reach(rem(2)))
            Toggler(running: clock.running) { send(clock.running ? "hold" : "start") }
            ZStack { if countdown { Btn(icon: "plus", fill: .ghost, tip: tr("1 分追加")) { send("add") } } }.frame(width: reach(rem(2)))
        }
    }

    private func send(_ command: String) {
        editing = false
        clock.tick(m, command)
    }

    private func start() {
        draft = state.text("timer")
        editing = true
        focus.request()
    }

    private func commit() {
        guard editing else { return }
        editing = false
        if draft != state.text("timer") { clock.tick(m, "duration", draft) }
    }
}

struct PomodoroPage: View {
    @ObservedObject var m: Mobile
    @StateObject private var clock = Ticker(true)
    @StateObject private var music = Music()
    @State private var page = ""
    @Environment(\.look) private var look

    private var state: Record { clock.state }
    private var run: String { state.text("focusRun") }
    private var rest: Bool { state.flag("rest") }
    private var dress: ClockDress { ClockDress(state.obj("focusStyle")) }
    private var color: Color { dress.accent ?? (rest ? C.success : C.primary) }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            if page == "tasks" {
                ClockBar(tr("タスクを選ぶ"), back: { page = "" }) { EmptyView() }
                FocusTasks(m: m, now: state.text("task")) { id in
                    clock.tick(m, "select", id)
                    page = ""
                }
            } else if page == "settings" {
                ClockBar(tr("ポモドーロの設定"), back: { page = "" }) { EmptyView() }
                FocusSettings(m: m)
            } else {
                ClockBar {
                    Btn(icon: "palette", fill: .ghost, size: .s, tip: tr("表示テーマ"), place: { m.pickFace($0, clock, "focusFace") })
                    Btn(icon: "settings", fill: .ghost, size: .s, tip: tr("設定"), tag: "pomodoro-settings") { page = "settings" }
                }
                main
            }
        }
        .task(id: "\(clock.running)|\(m.stamp)|\(m.profile)") { await clock.follow(m) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pomodoro-page")
    }

    private var moment: Moment {
        Moment(
            label: state.text("focus"), prev: clock.before["focus"] ?? "", secs: state.int("focusSeconds"), units: state.strings("focusKanji"),
            progress: CGFloat(state.num("focusProgress")), color: color, work: !rest, dim: run == "paused", running: clock.running, dress: dress
        )
    }

    private var main: some View {
        VStack(spacing: s(3)) {
            if state.has("focusFace") {
                ClockFace(
                    face: state.text("focusFace"), base: moment, status: state.text("phase") + (run == "paused" ? tr("（一時停止中）") : ""),
                    rounds: Rounds(done: min(state.int("done"), state.int("rounds")), all: state.int("rounds"), worked: state.text("worked")), flash: clock.flash, art: music.art
                )
            } else { Spacer(minLength: 0) }
            FocusTask(m: m, id: state.text("task")) { page = "tasks" }
            controls
            MusicRow(m: m, music: music)
        }
        .padding(s(3))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ClockBack(m: m, face: dress.ground(state.text("focusFace")), owner: "pomodoro", share: CGFloat(state.num("focusProgress")), color: color, art: music.art))
        .coordinateSpace(name: "clock")
    }

    private var controls: some View {
        let fresh = run == "ready" && !rest && state.int("done") == 0
        return HStack(spacing: s(3)) {
            Btn(icon: "square", fill: .ghost, tip: tr("停止"), enabled: !fresh) { clock.tick(m, "stop") }
            Toggler(running: clock.running) { clock.tick(m, clock.running ? "pause" : "work") }
            Btn(icon: "skip-forward", fill: .ghost, tip: tr("次の段へ")) { clock.tick(m, "skip") }
        }
    }
}

private struct FocusTask: View {
    @ObservedObject var m: Mobile
    let id: String
    let run: () -> Void

    var body: some View {
        if id.isEmpty { button(tr("タスクなし")) } else { Reading(m, screen("task", ["id": id])) { button($0.text("title")) } }
    }

    private func button(_ title: String) -> some View { Btn(title, "list-todo", fill: .ghost, size: .s, tag: "pomodoro-task", run: run) }
}

private struct FocusTasks: View {
    @ObservedObject var m: Mobile
    let now: String
    let pick: (String) -> Void
    @State private var query = ""

    var body: some View {
        VStack(spacing: s(2)) {
            Entry(query, hint: tr("タスクを検索"), icon: "search", small: true, clear: true) { query = $0 }
            Scroll(fill: true) {
                Reading(m, screen("list", ["scope": "all", "q": query, "limit": 200])) { list in
                    let tasks = list.rows("rows")
                    LazyVStack(alignment: .leading, spacing: s(0.5)) {
                        row("", tr("タスクなし"), true)
                        ForEach(tasks, id: \.selfID) { row($0.selfID, $0.text("title"), false) }
                    }
                    .wide()
                    .animation(quint(0.16), value: tasks.map(\.selfID))
                }
            }
        }
        .padding(s(2))
    }

    private func row(_ id: String, _ title: String, _ muted: Bool) -> some View {
        HStack(spacing: s(2)) {
            Txt(title, color: muted ? C.mutedText : nil, lines: 1).wide()
            if now == id { Icon("check", size: rem(0.875)) }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1.5))
        .press("focus-task:\(id)", label: title, base: now == id ? C.accent : .clear, active: C.secondaryHover, corner: Round.md, on: now == id) { pick(id) }
    }
}

private struct FocusSettings: View {
    @ObservedObject var m: Mobile
    @State private var values = Record()

    var body: some View {
        Scroll(fill: true) {
            VStack(spacing: s(2)) {
                if !values.isEmpty {
                    minutes(tr("作業"), "work", "work")
                    minutes(tr("休憩"), "short", "short_break")
                    minutes(tr("長い休憩"), "long", "long_break")
                    line(tr("長い休憩までの回数")) { stepper("rounds", "rounds", 12) }
                    line(tr("休憩を自動で始める")) {
                        Toggle(values.flag("auto"), tip: tr("休憩を自動で始める"), tag: "auto_break") { put("auto", "auto_break", $0) }
                    }
                    if values.has("work_media") {
                        Rule()
                        music(tr("作業を始めたときの音楽"), "work_media")
                        music(tr("休憩を始めたときの音楽"), "break_media")
                    }
                }
            }
            .padding(s(3))
        }
        .task(id: m.stamp) {
            if let next = try? await m.send(native("edit", ["kind": "focus"])) { values = next.obj("values") }
        }
    }

    private func line<V: View>(_ label: String, @ViewBuilder _ control: () -> V) -> some View {
        HStack(spacing: s(2)) {
            Txt(label).wide()
            control()
        }
        .frame(minHeight: u(28))
    }

    private func music(_ label: String, _ key: String) -> some View {
        VStack(alignment: .leading, spacing: s(1)) {
            Txt(label)
            Wrap(gap: s(1)) {
                ForEach([("none", tr("なし")), ("play", tr("再生")), ("pause", tr("一時停止"))], id: \.0) { value, name in
                    Chip(name, values.text(key) == value) { put(key, key, value) }
                }
            }
        }
        .wide()
    }

    private func minutes(_ label: String, _ key: String, _ name: String) -> some View { line(label) { stepper(key, name, 180) } }

    private func stepper(_ key: String, _ name: String, _ most: Int) -> some View {
        let rounds = key == "rounds"
        let value = values.int(key)
        let less = max(1, value - (rounds || value <= 5 ? 1 : 5))
        let more = min(most, value + (rounds || value < 5 ? 1 : 5))
        return HStack(spacing: s(1)) {
            Btn(icon: "minus", fill: .ghost, size: .xs, tip: tr("減らす"), tag: "\(name)-down", enabled: value > 1) { put(key, name, less) }
            Txt(rounds ? tr("{n} 回", ["n": value]) : tr("{n} 分", ["n": value]), lines: 1, align: .center).frame(width: u(52))
            Btn(icon: "plus", fill: .ghost, size: .xs, tip: tr("増やす"), tag: "\(name)-up", enabled: value < most) { put(key, name, more) }
        }
    }

    private func put(_ key: String, _ name: String, _ value: Any) {
        values[key] = value
        m.act("put", ["kind": "focus", "key": name, "value": value])
    }
}

@MainActor final class Music: ObservableObject {
    @Published private(set) var title = ""
    @Published private(set) var about = ""
    @Published private(set) var art: UIImage?
    @Published private(set) var playing = false
    private var player: MPMusicPlayerController { .systemMusicPlayer }
    private var watches: [NSObjectProtocol] = []
    private var waiting: Task<Void, Never>?
    static var patience = 3.0

    init() { watch() }

    private func watch() {
        guard watches.isEmpty, MPMediaLibrary.authorizationStatus() == .authorized else { return }
        player.beginGeneratingPlaybackNotifications()
        for name in [Notification.Name.MPMusicPlayerControllerNowPlayingItemDidChange, .MPMusicPlayerControllerPlaybackStateDidChange] {
            watches.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.read() }
            })
        }
        read()
    }

    deinit { for watch in watches { NotificationCenter.default.removeObserver(watch) } }

    private func read() {
        let item = player.nowPlayingItem
        title = item?.title ?? ""
        about = [item?.artist ?? "", item?.albumTitle ?? ""].filter { !$0.isEmpty }.joined(separator: "　")
        art = item?.artwork?.image(at: CGSize(width: 900, height: 900))
        playing = player.playbackState == .playing
    }

    func previous(_ m: Mobile) { press(m) { $0.skipToPreviousItem() } }
    func next(_ m: Mobile) { press(m) { $0.skipToNextItem() } }
    func toggle(_ m: Mobile) { press(m) { if $0.playbackState == .playing { $0.pause() } else { $0.play() } } }

    private func press(_ m: Mobile, _ send: @escaping (MPMusicPlayerController) -> Void) {
        waiting?.cancel()
        waiting = Task { @MainActor in
            if MPMediaLibrary.authorizationStatus() == .notDetermined {
                await withCheckedContinuation { done in MPMediaLibrary.requestAuthorization { @Sendable _ in done.resume() } }
                watch()
            }
            if Task.isCancelled { return }
            let played = player.playbackState == .playing
            let item = player.nowPlayingItem?.persistentID
            send(player)
            if played { return }
            let end = Date().addingTimeInterval(Music.patience)
            while Date() < end {
                if player.playbackState == .playing || player.nowPlayingItem?.persistentID != item { return }
                try? await Task.sleep(nanoseconds: 100_000_000)
                if Task.isCancelled { return }
            }
            m.fail(tr("再生中の音楽がありません"))
        }
    }
}

private struct MusicRow: View {
    let m: Mobile
    @ObservedObject var music: Music

    var body: some View {
        if music.title.isEmpty {
            buttons
        } else {
            HStack(spacing: s(2)) {
                ZStack {
                    if let art = music.art { Image(uiImage: art).resizable().aspectRatio(contentMode: .fill) }
                    else { Icon("music", tint: C.mutedText) }
                }
                .frame(width: u(40), height: u(40)).background(C.muted).clipShape(RoundedRectangle(cornerRadius: u(4), style: .circular))
                VStack(alignment: .leading, spacing: 0) {
                    Txt(music.title, lines: 1)
                    if !music.about.isEmpty { Quiet(music.about, lines: 1) }
                }
                .wide()
                buttons
            }
            .frame(maxWidth: u(320))
        }
    }

    private var buttons: some View {
        HStack(spacing: s(1)) {
            Btn(icon: "skip-back", fill: .ghost, size: .xs, tip: tr("前の曲"), tag: "music-previous", tint: C.mutedText) { music.previous(m) }
            Btn(
                icon: music.title.isEmpty ? "music" : music.playing ? "pause" : "play", fill: .ghost, size: .xs,
                tip: music.playing ? tr("再生中の音楽を一時停止") : tr("再生中の音楽を再生"), tag: "music-toggle", tint: C.mutedText
            ) { music.toggle(m) }
            Btn(icon: "skip-forward", fill: .ghost, size: .xs, tip: tr("次の曲"), tag: "music-next", tint: C.mutedText) { music.next(m) }
        }
    }
}

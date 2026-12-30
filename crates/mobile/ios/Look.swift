import CoreText
import SwiftUI
import UIKit

func hex(_ text: String) -> Color {
    let parts = channels(text)
    return Color(.sRGB, red: parts[0], green: parts[1], blue: parts[2], opacity: parts[3])
}

func hue(_ text: String, _ fallback: Color) -> Color { text.isEmpty ? fallback : hex(text) }

func channels(_ text: String) -> [Double] {
    let digits = text.hasPrefix("#") ? String(text.dropFirst()) : text
    let value = Int(digits.prefix(6), radix: 16) ?? 0
    let alpha = digits.count == 8 ? Int(digits.suffix(2), radix: 16) ?? 255 : 255
    return [Double((value >> 16) & 255) / 255, Double((value >> 8) & 255) / 255, Double(value & 255) / 255, Double(alpha) / 255]
}

func luma(_ text: String) -> Double {
    let parts = channels(text)
    return 0.299 * parts[0] + 0.587 * parts[1] + 0.114 * parts[2]
}

func sheer(_ text: String, over base: String, strength: Double = 1.4) -> (red: Double, green: Double, blue: Double, alpha: Double) {
    let top = channels(text), under = channels(base)
    let gaps = (0..<3).map { (top[$0] - under[$0]) * top[3] }
    let needs = zip(gaps, under).map { gap, from -> Double in
        if gap == 0 { return 0 }
        return gap > 0 ? gap / (1 - from) : -gap / from
    }
    let least = needs.max() ?? 0
    guard least > 0 else { return (under[0], under[1], under[2], 0) }
    let shade = (0..<3).map { min(1, max(0, under[$0] + gaps[$0] / least)) }
    return (shade[0], shade[1], shade[2], min(1, least * strength))
}

func blend(_ text: String, toward goal: String, _ part: Double) -> Color {
    let (from, to) = (channels(text), channels(goal))
    let made = (0..<4).map { from[$0] + (to[$0] - from[$0]) * part }
    return Color(.sRGB, red: made[0], green: made[1], blue: made[2], opacity: made[3])
}

struct Palette {
    let background: Color
    let foreground: Color
    let border: Color
    let input: Color
    let field: Color
    let ring: Color
    let selection: Color
    let primary: Color
    let primaryText: Color
    let primaryPressed: Color
    let secondary: Color
    let secondaryText: Color
    let secondaryHover: Color
    let pressed: Color
    let muted: Color
    let mutedText: Color
    let accent: Color
    let accentText: Color
    let danger: Color
    let dangerText: Color
    let dangerPressed: Color
    let success: Color
    let successText: Color
    let successPressed: Color
    let warning: Color
    let warningText: Color
    let info: Color
    let infoText: Color
    let link: Color
    let popover: Color
    let popoverText: Color
    let sidebar: Color
    let sidebarBorder: Color
    let sidebarAccent: Color
    let listHover: Color
    let listActive: Color
    let rowBorder: Color
    let toggle: Color
    let thumb: Color
    let overlay: Color
    let raised: Color
    let inner: Color
    let veil: Color
    let primaryFill: Color
    let successFill: Color
    let dangerFill: Color
    let rim: [Color]
    let faint: Color
    let deep: Bool
    let high: Color = hex("#b04e1c")
    let medium: Color = hex("#80660d")

    init(_ tokens: Record, dark: Bool = false, solid: Bool = true, sharp: Bool = false) {
        func of(_ key: String) -> Color { hex(tokens.text(key)) }
        func thin(_ key: String, _ base: String = "popover.background") -> Color {
            guard !solid else { return of(key) }
            let made = sheer(tokens.text(key), over: tokens.text(base))
            return Color(.sRGB, red: made.red, green: made.green, blue: made.blue, opacity: made.alpha)
        }
        func strong(_ key: String, _ part: Double) -> Color { blend(tokens.text(key), toward: tokens.text("foreground"), part) }
        func filled(_ key: String) -> Color { of(key).opacity(solid ? 1 : 0.88) }
        let deep = luma(tokens.text("foreground")) > luma(tokens.text("background"))
        self.deep = deep
        background = of("background")
        foreground = of("foreground")
        border = sharp ? strong("border", 0.45) : thin("border")
        input = sharp ? strong("input.border", 0.45) : thin("input.border")
        field = dark ? of("input.border").opacity(0.3) : of("background").opacity(solid ? 1 : 0.42)
        ring = of("ring")
        selection = of("selection.background")
        primary = of("primary.background")
        primaryText = of("primary.foreground")
        primaryPressed = of("primary.active.background")
        secondary = thin("secondary.background")
        secondaryText = of("secondary.foreground")
        secondaryHover = thin("secondary.hover.background")
        pressed = thin("button.active.background")
        muted = thin("muted.background")
        mutedText = sharp ? strong("muted.foreground", 0.5) : of("muted.foreground")
        faint = mutedText.opacity(sharp ? 0.8 : 0.5)
        accent = thin("accent.background")
        accentText = of("accent.foreground")
        danger = of("danger.background")
        dangerText = of("danger.foreground")
        dangerPressed = of("danger.active.background")
        success = of("success.background")
        successText = of("success.foreground")
        successPressed = of("button.success.active.background")
        warning = of("warning.background")
        warningText = of("warning.foreground")
        info = of("info.background")
        infoText = of("info.foreground")
        link = of("link.foreground")
        popover = of("popover.background")
        popoverText = of("popover.foreground")
        sidebar = of("sidebar.background")
        sidebarBorder = sharp ? strong("sidebar.border", 0.45) : thin("sidebar.border")
        sidebarAccent = thin("sidebar.accent.background", "sidebar.background")
        listHover = thin("list.hover.background")
        listActive = thin("list.active.background")
        rowBorder = sharp ? strong("table.row.border", 0.45) : thin("table.row.border")
        toggle = sharp ? strong("switch.background", 0.45) : thin("switch.background")
        thumb = of("scrollbar.thumb.background")
        overlay = solid ? of("overlay") : Color.black.opacity(deep ? 0.14 : 0.05)
        raised = solid ? of("background") : Color.white.opacity(deep ? 0.09 : 0.36)
        inner = solid ? of("popover.background") : Color.white.opacity(deep ? 0.06 : 0.28)
        veil = of("popover.background")
        primaryFill = filled("primary.background")
        successFill = filled("success.background")
        dangerFill = filled("danger.background")
        rim = sharp ? [foreground.opacity(0.5), foreground.opacity(0.5)] : deep ? [Color.white.opacity(0.34), Color.white.opacity(0.08)] : [Color.white.opacity(0.9), Color.white.opacity(0.3)]
    }

    func tone(_ name: String) -> Color {
        switch name {
        case "muted": return mutedText
        case "primary": return primary
        case "info": return info
        case "success": return success
        case "danger": return danger
        case "warning": return warning
        case "high": return high
        case "medium": return medium
        default: return foreground
        }
    }
}

enum Look {
    private static let marks: Set = ["appIcon", "appTint", "homeIcon"]
    private(set) static var data = Record()
    private(set) static var mark = Record()
    private static var palettes = Look.dressed()
    private static var fonts: [String: UIFont] = [:]
    private(set) static var ready = false
    private(set) static var stamp = 0
    static var dark = false
    static var overhead: Bool?
    static var system: CGFloat = 1
    static var path = ""
    static var still = false
    static var solid = false
    static var sharp = false
    static var bold = false
    static var wide: CGFloat = 390
    static var tall: CGFloat = 844
    static var foot: CGFloat = 34
    private(set) static var grip = CGFloat(Buttons.chosen) / 100

    static var dock: CGFloat { min(grip, 1.25) }
    static var colors: Palette { palettes[(dark ? 4 : 0) + (solid ? 2 : 0) + (sharp ? 1 : 0)] }

    private static func dressed(_ next: Record = [:]) -> [Palette] {
        (0..<8).map { Palette(next.obj($0 & 4 > 0 ? "dark" : "light"), dark: $0 & 4 > 0, solid: $0 & 2 > 0, sharp: $0 & 1 > 0) }
    }

    static let room: CGFloat = 1.3
    static var big: Bool { system > room }
    static var rem: CGFloat { 17.6 * CGFloat(data.num("zoom", 100)) / 100 * min(system, room) }
    static func letters(_ size: CGFloat) -> CGFloat { size * rem * pow(max(1, system / room), min(1, Size.SM / size)) }
    static var floating: Bool { data.flag("floating") }
    static var cards: Bool { data.flag("cards") }
    static var beside: Bool { data.flag("beside") }
    static var columns: Int { data.int("columns") }
    static var scene: String { data.text("scene") }
    static var casts: Bool { scene.isEmpty && !solid }
    static var shade: Color { Color(.sRGB, red: 0.16, green: 0.12, blue: 0.24, opacity: colors.deep ? 0.6 : 0.2) }
    static var feel: String { data.text("feel") }
    static var rows: CGFloat { CGFloat(data.num("rows", 1)) }
    static var cardRows: CGFloat { CGFloat(data.num("cardRows", 1)) }
    static var signature: String { "\(Words.lang).\(stamp).\(dark).\(system).\(solid).\(sharp).\(bold).\(tall).\(foot).\(grip).\(Art.turn)" }
    private static var signed = ""
    private static var editions = 0
    static var edition: Int {
        let next = signature
        if next != signed {
            signed = next
            editions += 1
        }
        return editions
    }

    static func resize(_ size: Int) {
        Buttons.keep(size)
        grip = CGFloat(Buttons.chosen) / 100
    }

    static func read(_ next: Record) {
        mark = next.filter { marks.contains($0.key) }
        let rest = next.filter { !marks.contains($0.key) }
        guard line(rest) != line(data) || !ready else { return }
        palettes = dressed(next)
        data = rest
        fonts = [:]
        ready = true
        stamp += 1
    }

    static func face(_ size: CGFloat, bold: Bool = false, mono: Bool = false) -> UIFont {
        let bold = bold || Look.bold
        let key = "\(size).\(bold).\(mono).\(Words.lang)"
        if let kept = fonts[key] { return kept }
        let made = Fonts.chain(data.strings(mono ? "monos" : "fonts"), mono, size, bold)
        fonts[key] = made
        return made
    }
}

enum Fonts {
    static let stock = "LINE Seed JP"
    static let stockMono = "JetBrainsMono Nerd Font Mono"
    private static let bundled = [stock: ("LINESeedJP-Regular", "LINESeedJP-Bold"), stockMono: ("JetBrainsMonoNFM-Regular", "JetBrainsMonoNFM-Regular")]

    static func chain(_ names: [String], _ mono: Bool, _ size: CGFloat, _ bold: Bool) -> UIFont {
        let found = names.compactMap { find($0, size, bold) }
        if found.isEmpty, !mono, let script = Words.script, let own = find(script, size, bold) { return own }
        guard let lead = found.first ?? find(mono ? stockMono : stock, size, bold) else {
            let weight: UIFont.Weight = bold ? .bold : .regular
            return mono ? .monospacedSystemFont(ofSize: size, weight: weight) : .systemFont(ofSize: size, weight: weight)
        }
        let rest = found.dropFirst().map(\.fontDescriptor)
        return rest.isEmpty ? lead : UIFont(descriptor: lead.fontDescriptor.addingAttributes([.cascadeList: rest]), size: size)
    }

    static func find(_ name: String, _ size: CGFloat, _ bold: Bool = false) -> UIFont? {
        if name == "system" { return .systemFont(ofSize: size, weight: bold ? .bold : .regular) }
        if let own = bundled[name] { return UIFont(name: bold ? own.1 : own.0, size: size) }
        guard !name.isEmpty else { return nil }
        let plain: UIFont
        if let exact = UIFont(name: name, size: size) { plain = exact }
        else if let first = UIFont.fontNames(forFamilyName: name).first, let found = UIFont(name: first, size: size) {
            let even = UIFont(descriptor: UIFontDescriptor(fontAttributes: [.family: name]), size: size)
            plain = even.familyName == name ? even : found
        } else { return nil }
        guard bold, let heavy = plain.fontDescriptor.withSymbolicTraits(plain.fontDescriptor.symbolicTraits.union(.traitBold)) else { return plain }
        return UIFont(descriptor: heavy, size: size)
    }

    static func names() -> [String] {
        let own = Set(bundled.values.map(\.0))
        let others = UIFont.familyNames.filter { family in
            let faces = UIFont.fontNames(forFamilyName: family)
            return !faces.isEmpty && own.isDisjoint(with: faces)
        }
        return [stock] + (others + [stockMono]).sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
    }
}

enum Buttons {
    static let key = "buttons"
    static let standard = 120
    static let sizes = [100, 120, 140, 160]
    static var chosen: Int {
        let kept = UserDefaults.standard.integer(forKey: key)
        return sizes.contains(kept) ? kept : standard
    }
    static var choices: [Record] {
        let names = [tr("小", of: "button-size"), tr("標準"), tr("大", of: "button-size"), tr("特大", of: "button-size")]
        return zip(sizes, names).map { ["id": String($0), "name": $1] }
    }

    static func keep(_ size: Int) {
        if size == standard { UserDefaults.standard.removeObject(forKey: key) } else { UserDefaults.standard.set(size, forKey: key) }
    }
}

let TOUCH: CGFloat = 44
func grip(_ value: CGFloat) -> CGFloat { value * Look.grip }
func reach(_ value: CGFloat) -> CGFloat { max(TOUCH, grip(value)) }

var C: Palette { Look.colors }
func rem(_ value: CGFloat) -> CGFloat { value * Look.rem }
func letters(_ size: CGFloat) -> CGFloat { Look.letters(size) }
func s(_ steps: CGFloat) -> CGFloat { rem(steps / 4) }
func u(_ value: CGFloat) -> CGFloat { value * 1.25 }
var EDGE: CGFloat { s(1.5) }

enum Size {
    static let XS: CGFloat = 0.75
    static let SM: CGFloat = 0.875
    static let BASE: CGFloat = 1
    static let LG: CGFloat = 1.125
    static let XL: CGFloat = 1.25
}

enum Round {
    static var md: CGFloat { Look.floating ? 12 : rem(0.375) }
    static var lg: CGFloat { Look.floating ? 14 : rem(0.5) }
    static let pane: CGFloat = 20
    static let menu: CGFloat = 16
    static let sheet: CGFloat = 26
}

private struct InkKey: EnvironmentKey { static let defaultValue: Color? = nil }
private struct LookKey: EnvironmentKey { static let defaultValue = 0 }
private struct MarkKey: EnvironmentKey { static let defaultValue = "" }
private struct SnugKey: EnvironmentKey { static let defaultValue = false }
private struct LeadingKey: EnvironmentKey { static let defaultValue: CGFloat = 1.618 }

struct Halo: Equatable {
    var color: Color
    var width: CGFloat
    var blur: CGFloat
}

private struct HaloKey: EnvironmentKey { static let defaultValue: Halo? = nil }

extension EnvironmentValues {
    var snug: Bool {
        get { self[SnugKey.self] }
        set { self[SnugKey.self] = newValue }
    }
    var leading: CGFloat {
        get { self[LeadingKey.self] }
        set { self[LeadingKey.self] = newValue }
    }
    var ink: Color? {
        get { self[InkKey.self] }
        set { self[InkKey.self] = newValue }
    }
    var look: Int {
        get { self[LookKey.self] }
        set { self[LookKey.self] = newValue }
    }
    var mark: String {
        get { self[MarkKey.self] }
        set { self[MarkKey.self] = newValue }
    }
    var halo: Halo? {
        get { self[HaloKey.self] }
        set { self[HaloKey.self] = newValue }
    }
}

extension View {
    func ink(_ color: Color?) -> some View { environment(\.ink, color) }
    func snug() -> some View { environment(\.snug, true) }
}

struct Drawing {
    struct Outline {
        let path: CGPath
        let fill: Bool
        let stroke: CGFloat
    }

    let box: CGFloat
    let outlines: [Outline]
    let image: UIImage?

    init(_ row: Record) {
        box = CGFloat(row.num("box", 24))
        image = Data(base64Encoded: row.text("image")).flatMap { UIImage(data: $0) }
        outlines = row.rows("outlines").map {
            Outline(path: Drawing.path($0.text("path")), fill: $0.flag("fill"), stroke: CGFloat($0.num("stroke")))
        }
    }

    private static func path(_ text: String) -> CGPath {
        let made = CGMutablePath()
        let parts = text.split(separator: " ")
        var at = 0
        func next() -> CGFloat {
            at += 1
            return at < parts.count ? CGFloat(Double(parts[at]) ?? 0) : 0
        }
        func point() -> CGPoint {
            let x = next()
            let y = next()
            return CGPoint(x: x, y: y)
        }
        while at < parts.count {
            switch parts[at] {
            case "M": made.move(to: point())
            case "L": made.addLine(to: point())
            case "Q":
                let bend = point()
                let end = point()
                made.addQuadCurve(to: end, control: bend)
            case "C":
                let first = point()
                let second = point()
                let end = point()
                made.addCurve(to: end, control1: first, control2: second)
            case "Z": made.closeSubpath()
            default: break
            }
            at += 1
        }
        return made
    }

    func paint(_ context: CGContext, _ size: CGFloat, _ color: CGColor) {
        context.saveGState()
        context.scaleBy(x: size / box, y: size / box)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        for line in outlines {
            if line.fill {
                context.addPath(line.path)
                context.setFillColor(color)
                context.fillPath()
            }
            if line.stroke > 0 {
                context.addPath(line.path)
                context.setStrokeColor(color)
                context.setLineWidth(line.stroke)
                context.strokePath()
            }
        }
        context.restoreGState()
    }
}

enum Art {
    private static let lock = NSLock()
    private static let named: Set<String> = ["icon", "appIcon", "mark", "picture", "shape"]
    private static var drawings: [String: Drawing] = [:]
    private static var stencils: [String: [CGFloat: UIImage]] = [:]
    private static var stale: Set<String> = []
    private static var asked: Set<String> = []
    private static var era = 0
    private static let usual = Task.detached(priority: .userInitiated) { keep((try? Rust.call("", ["icons": "usual"])) ?? [:]) }
    private(set) static var turn = 0
    static var changed: () -> Void = {}

    static func warm() async { await usual.value }

    static func gather(_ path: String, _ said: Record) {
        var names: Set<String> = []
        collect(said, &names)
        sketch(names)
        let own = lacking(names)
        if Mobile.mirrors(URL(fileURLWithPath: path).lastPathComponent) { late(path, own) } else { trace(path, own) }
    }

    @MainActor static func fetch(_ names: [String]) async {
        let path = Look.path
        guard !lacking(names).isEmpty else { return }
        await withCheckedContinuation { (next: CheckedContinuation<Void, Never>) in
            DispatchQueue.global(qos: .userInitiated).async {
                sketch(names)
                trace(path, lacking(names))
                next.resume()
            }
        }
    }

    static func expire() {
        lock.withLock {
            stale.formUnion(drawings.keys.filter { $0.hasPrefix("custom") })
            asked = []
            era += 1
        }
    }

    static func drawing(_ name: String) -> Drawing? {
        guard !name.isEmpty else { return nil }
        if let kept = lock.withLock({ drawings[name] }) { return kept }
        late(Look.path, [name])
        return nil
    }

    static func picture(_ name: String, _ size: CGFloat) -> UIImage? {
        if let made = kept(name, size) { return made }
        _ = drawing(name)
        return nil
    }

    static func kept(_ name: String, _ size: CGFloat) -> UIImage? {
        guard !name.isEmpty, size > 0 else { return nil }
        let (stencil, drawing) = lock.withLock { (stencils[name]?[size], drawings[name]) }
        if let stencil { return stencil }
        guard let drawing else { return nil }
        if let image = drawing.image { return image }
        let made = UIGraphicsImageRenderer(size: CGSize(width: size, height: size)).image {
            drawing.paint($0.cgContext, size, UIColor.black.cgColor)
        }.withRenderingMode(.alwaysTemplate)
        lock.withLock { stencils[name, default: [:]][size] = made }
        return made
    }

    static func symbols() -> [CGImage] {
        lock.withLock { stencils.values.flatMap { $0.values }.compactMap(\.cgImage) }
    }

    static func own(_ name: String) -> Bool { lock.withLock { drawings[name]?.image != nil } }

    private static func collect(_ value: Any, _ names: inout Set<String>) {
        if let row = value as? Record {
            for (key, inner) in row {
                if let text = inner as? String {
                    if named.contains(key), !text.isEmpty, text.utf8.count <= 80 { names.insert(text) }
                } else { collect(inner, &names) }
            }
        } else if let list = value as? [Any] { for inner in list { collect(inner, &names) } }
    }

    private static func lacking<Names: Sequence>(_ names: Names) -> [String] where Names.Element == String {
        lock.withLock { names.filter { !$0.isEmpty && (drawings[$0] == nil || stale.contains($0)) } }
    }

    private static func sketch<Names: Sequence>(_ names: Names) where Names.Element == String {
        let missing = lacking(names)
        if !missing.isEmpty { keep((try? Rust.call("", ["icons": "named", "names": missing])) ?? [:]) }
    }

    private static func trace(_ path: String, _ names: [String]) {
        guard !names.isEmpty else { return }
        let began = lock.withLock { era }
        keep((try? Rust.call(path, screen("draw", ["names": names]))) ?? [:], began)
    }

    private static func late(_ path: String, _ names: [String]) {
        let fresh = lock.withLock { names.filter { asked.insert($0).inserted } }
        guard !fresh.isEmpty else { return }
        DispatchQueue.global(qos: .userInitiated).async {
            sketch(fresh)
            trace(path, lacking(fresh))
            DispatchQueue.main.async {
                turn += 1
                changed()
            }
        }
    }

    static func keep(_ found: Record, _ began: Int? = nil) {
        let made = found.compactMapValues { ($0 as? Record).map(Drawing.init) }
        lock.withLock {
            guard began == nil || began == era else { return }
            for (name, drawing) in made {
                drawings[name] = drawing
                stencils[name] = nil
                stale.remove(name)
            }
        }
    }
}

struct Icon: View {
    let name: String
    let size: CGFloat
    let color: Color?
    let round: Bool
    @Environment(\.ink) private var ink
    @State private var came = ""
    @Environment(\.look) private var look

    init(_ name: String, size: CGFloat = rem(1), tint: Color? = nil, round: Bool = false) {
        self.name = name
        self.size = size
        color = tint
        self.round = round
    }

    var body: some View {
        let _ = look
        ZStack {
            if let picture = Art.kept(name, size) {
                if Art.own(name) { own(picture) } else { Image(uiImage: picture).foregroundColor(color ?? ink ?? C.foreground) }
            } else if !name.isEmpty, came != name {
                Color.clear.task(id: name) {
                    await Art.fetch([name])
                    if !Task.isCancelled { withAnimation(Look.still ? nil : .easeOut(duration: 0.12)) { came = name } }
                }
            }
        }
        .frame(width: size, height: size)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func own(_ picture: UIImage) -> some View {
        Image(uiImage: picture).resizable().interpolation(.high)
            .aspectRatio(contentMode: round ? .fill : .fit)
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: round ? size / 2 : 0, style: .circular))
    }
}

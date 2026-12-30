import SwiftUI
import UIKit

private struct Head {
    let scale: CGFloat
    let leading: CGFloat
    let section: CGFloat

    init(_ scale: CGFloat, _ leading: CGFloat, _ section: CGFloat) {
        self.scale = scale
        self.leading = leading
        self.section = section
    }
}

private let heads: [Head] = [
    Head(1.8, 1.25, 1.1), Head(4 / 3, 1.35, 1.6), Head(17 / 15, 1.35, 1.4), Head(1, 1.35, 1.4), Head(14 / 15, 1.35, 1.4), Head(13 / 15, 1.35, 1.4),
]
private let bullets = ["•", "◦", "▪", "‣", "⁃"]
private let headGap: CGFloat = 0.35
private let paragraph: CGFloat = 0.75
private let MONO: CGFloat = 13 / 17.6
private let codeSide: CGFloat = 4

struct Tapped {
    var tap: (() -> Void)?
    var hold: (() -> Void)?
}

private struct TappedKey: EnvironmentKey { static let defaultValue: Tapped? = nil }
private struct SelectsKey: EnvironmentKey { static let defaultValue = false }
private struct PickedKey: EnvironmentKey { static let defaultValue: Picked? = nil }
private struct CoatedKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var tapped: Tapped? {
        get { self[TappedKey.self] }
        set { self[TappedKey.self] = newValue }
    }
    var selects: Bool {
        get { self[SelectsKey.self] }
        set { self[SelectsKey.self] = newValue }
    }
    var coated: Bool {
        get { self[CoatedKey.self] }
        set { self[CoatedKey.self] = newValue }
    }
    var picked: Picked? {
        get { self[PickedKey.self] }
        set { self[PickedKey.self] = newValue }
    }
}

struct Prose: View {
    private let m: Mobile
    private let blocks: [Record]
    private let size: CGFloat
    private let color: Color?
    private let wide: Bool

    init(_ m: Mobile, _ blocks: [Record], size: CGFloat = Size.SM, color: Color? = nil, wide: Bool = true) {
        self.m = m
        self.blocks = blocks
        self.size = size
        self.color = color
        self.wide = wide
    }

    var body: some View {
        if let color { list.ink(color) } else { list }
    }

    private var list: some View { Blocks(m: m, blocks: blocks, size: size, depth: 0, item: false, wide: wide) }
}

private extension View {
    @ViewBuilder func room(_ whole: Bool) -> some View { if whole { wide() } else { self } }
}

private struct Blocks: View {
    let m: Mobile
    let blocks: [Record]
    let size: CGFloat
    let depth: Int
    let item: Bool
    let wide: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(blocks.indices), id: \.self) { at in
                Block(
                    m: m, block: blocks[at], before: at > 0 ? blocks[at - 1] : nil, size: size, depth: depth,
                    last: at == blocks.count - 1, gap: at == blocks.count - 1 || item ? 0 : rem(paragraph), wide: wide
                )
            }
        }
    }
}

private struct Block: View {
    let m: Mobile
    let block: Record
    let before: Record?
    let size: CGFloat
    let depth: Int
    let last: Bool
    let gap: CGFloat
    let wide: Bool
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink
    @Environment(\.coated) private var coated

    private var quote: some View {
        let text: Color? = coated ? ink : C.mutedText
        let line: Color? = coated ? ink?.opacity(0.6) : nil
        let back: Color = coated ? shade(ink ?? C.foreground) : C.muted
        return Blocks(m: m, blocks: block.rows("blocks"), size: size, depth: depth, item: false, wide: wide).ink(text)
            .room(wide).padding(.leading, rem(size * 0.9)).padding(.trailing, rem(size * 0.6)).padding(.vertical, s(1))
            .leftLine(2, line).background(back)
            .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular)).padding(.bottom, gap)
    }

    var body: some View {
        let _ = look
        switch block.text("k") {
        case "heading": Heading(m: m, block: block, before: before, size: size, depth: depth, last: last)
        case "text": Spans(m, block.rows("spans"), size: size).padding(.bottom, gap)
        case "quote": quote
        case "list": Items(m: m, list: block, size: size, depth: depth, wide: wide).room(wide).padding(.bottom, gap)
        case "code": Code(m, block.text("lang"), block.text("text")).padding(.bottom, gap)
        case "table": Grid(m: m, block: block, size: size).modifier(Solid()).padding(.bottom, gap)
        case "image": Picture(m, block).padding(.bottom, gap)
        case "rule": Rule(color: coated ? ink?.opacity(0.6) : nil).wide().padding(.vertical, rem(size * 1.6))
        default: EmptyView()
        }
    }
}

private func shade(_ ink: Color) -> Color {
    var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0
    UIColor(ink).getRed(&red, green: &green, blue: &blue, alpha: nil)
    return (0.2126 * red + 0.7152 * green + 0.0722 * blue > 0.6 ? Color.black : Color.white).opacity(0.18)
}

private struct Solid: ViewModifier {
    @Environment(\.ink) private var ink
    @Environment(\.coated) private var coated
    @Environment(\.accessibilityReduceTransparency) private var solid

    func body(content: Content) -> some View {
        content.environment(\.coated, false).ink(coated ? C.foreground : ink)
            .background { if coated { RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.background.opacity(solid ? 1 : 0.7)) } }
    }
}

private struct Heading: View {
    let m: Mobile
    let block: Record
    let before: Record?
    let size: CGFloat
    let depth: Int
    let last: Bool
    @Environment(\.look) private var look
    @Environment(\.coated) private var coated

    var body: some View {
        let _ = look
        let level = block.int("level", 1)
        let head = heads[min(max(level - 1, 0), heads.count - 1)]
        let big = size * head.scale
        Spans(m, block.rows("spans"), size: big, bold: true, leading: head.leading, color: level >= 6 && !coated ? C.mutedText : nil)
            .padding(.top, rem(top(big, head.section)))
            .padding(.bottom, last ? 0 : rem(big * headGap))
    }

    private func top(_ big: CGFloat, _ section: CGFloat) -> CGFloat {
        guard let before, depth == 0 else { return 0 }
        switch before.text("k") {
        case "heading": return big * 0.25
        case "rule": return max(0, big * section - size * 1.6)
        default: return max(0, big * section - paragraph)
        }
    }
}

private struct Items: View {
    let m: Mobile
    let list: Record
    let size: CGFloat
    let depth: Int
    let wide: Bool
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink
    @Environment(\.coated) private var coated

    private var faint: Color { coated ? ink ?? C.mutedText : C.mutedText }

    var body: some View {
        let _ = look
        let items = list.rows("items")
        let indent = rem(size * 1.4)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(items.indices), id: \.self) { at in
                HStack(alignment: .top, spacing: 0) {
                    mark(items[at], at, indent)
                    Blocks(m: m, blocks: items[at].rows("blocks"), size: size, depth: depth + 1, item: true, wide: wide)
                        .ink(items[at].flag("checked") && !coated ? C.mutedText : ink).room(wide)
                }
                .padding(.top, at > 0 ? rem(size * 0.25) : 0)
            }
        }
    }

    @ViewBuilder private func mark(_ item: Record, _ at: Int, _ indent: CGFloat) -> some View {
        if item.has("checked") {
            let checked = item.flag("checked")
            ZStack {
                RoundedRectangle(cornerRadius: 4, style: .circular).fill(checked && !coated ? C.link : .clear)
                Frame(color: checked && !coated ? C.link : faint, corner: 4, width: 1.5)
                if checked { Icon("check", size: rem(0.75), tint: coated ? faint : C.background) }
            }
            .frame(width: rem(0.9375), height: rem(0.9375))
            .frame(height: letters(size) * 1.618)
            .padding(.trailing, s(2))
            .allowsHitTesting(false)
        } else {
            Txt(marker(list.isNull("start") ? nil : list.int("start", 1), at, depth), size: size, color: faint, lines: 1)
                .fixedSize()
                .frame(minWidth: indent * 0.7, alignment: .trailing)
                .padding(.trailing, indent * 0.3)
        }
    }
}

private func marker(_ start: Int?, _ at: Int, _ depth: Int) -> String {
    guard let start else { return bullets[min(depth, bullets.count - 1)] }
    var left = start + at
    if depth == 0 || start == 0 { return "\(left)." }
    let first: UInt8 = depth == 1 ? 65 : 97
    var letters: [Character] = []
    while left > 0 {
        left -= 1
        letters.append(Character(UnicodeScalar(first + UInt8(left % 26))))
        left /= 26
    }
    return String(letters.reversed()) + "."
}

struct Code: View {
    private let m: Mobile
    private let lang: String
    private let text: String
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink
    @Environment(\.coated) private var coated
    @Environment(\.accessibilityReduceTransparency) private var solid

    init(_ m: Mobile, _ lang: String, _ text: String) {
        self.m = m
        self.lang = lang
        self.text = text
    }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Txt(lang, size: Size.XS, color: C.mutedText, lines: 1)
                Spacer(minLength: s(2))
                Btn(icon: "copy", fill: .ghost, size: .s, tip: tr("コピー")) { m.copy(text) }
            }
            .padding(.leading, s(4))
            .frame(minHeight: 28)
            .background(C.border)
            Txt(text, size: MONO, mono: true, leading: 1.6)
                .wide()
                .padding(EdgeInsets(top: 8, leading: s(4), bottom: 14, trailing: s(4)))
        }
        .panel(C.muted, C.border, Round.md)
        .background { if coated { RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.background.opacity(solid ? 1 : 0.7)) } }
        .ink(coated ? C.foreground : ink)
    }
}

struct Spans: View {
    private let m: Mobile
    private let spans: [Record]
    private let size: CGFloat
    private let bold: Bool
    private let leading: CGFloat
    private let color: Color?
    private let align: NSTextAlignment
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink
    @Environment(\.tapped) private var tapped
    @Environment(\.selects) private var selects
    @Environment(\.coated) private var coated

    init(
        _ m: Mobile, _ spans: [Record], size: CGFloat = Size.SM, bold: Bool = false, leading: CGFloat = 1.618, color: Color? = nil,
        align: NSTextAlignment = .natural
    ) {
        self.m = m
        self.spans = spans
        self.size = size
        self.bold = bold
        self.leading = leading
        self.color = color
        self.align = align
    }

    var body: some View {
        let script = Script(spans, size: size, bold: bold, leading: leading, color: color ?? ink ?? C.foreground, align: align, key: look, coated: coated)
        if selects { Chosen(script: script, open: open) } else { PlainProse(script: script, tapped: tapped, open: open) }
    }

    private func open(_ at: Int) {
        guard spans.indices.contains(at) else { return }
        let span = spans[at]
        if let chip = span.maybe("chip") { if let next = chip.maybe("go") { m.go(next) } }
        else if !span.text("u").isEmpty { m.browse(span.text("u")) }
    }
}

struct Script {
    let spans: [Record]
    let size: CGFloat
    let bold: Bool
    let leading: CGFloat
    let color: Color
    let align: NSTextAlignment
    let key: Int
    let coated: Bool

    init(_ spans: [Record], size: CGFloat, bold: Bool, leading: CGFloat, color: Color, align: NSTextAlignment, key: Int, coated: Bool = false) {
        self.spans = spans
        self.size = size
        self.bold = bold
        self.leading = leading
        self.color = color
        self.align = align
        self.key = key
        self.coated = coated
    }

    var signature: String { "\(coated).\(key).\(size).\(bold).\(leading).\(UIColor(color)).\(align.rawValue)." + line(spans) }
    var high: CGFloat { letters(size) * leading }
    var font: UIFont { Look.face(letters(size), bold: bold) }

    var plain: String { spans.map { $0.maybe("chip")?.text("text") ?? $0.text("t") }.joined() }

    func text() -> NSAttributedString {
        let made = NSMutableAttributedString()
        let style = NSMutableParagraphStyle()
        style.alignment = align
        let base = font
        let ink = UIColor(color)
        var codes: [NSRange] = []
        for (at, span) in spans.enumerated() {
            if let chip = span.maybe("chip") {
                let picture = Script.chip(chip, base, high, ink)
                let attachment = NSTextAttachment()
                attachment.image = picture
                attachment.bounds = CGRect(
                    x: 0, y: (base.ascender + base.descender) / 2 - picture.size.height / 2, width: picture.size.width, height: picture.size.height
                )
                let piece = NSMutableAttributedString(attachment: attachment)
                var marks: [NSAttributedString.Key: Any] = [.font: base, .paragraphStyle: style]
                if chip.maybe("go") != nil { marks[.span] = at }
                piece.addAttributes(marks, range: NSRange(location: 0, length: piece.length))
                made.append(piece)
                continue
            }
            let heavy = bold || span.flag("b")
            var marks: [NSAttributedString.Key: Any] = [.font: Look.face(letters(size), bold: heavy), .foregroundColor: ink, .paragraphStyle: style]
            if span.flag("c") {
                marks[.font] = Look.face(letters(size) * 0.93, bold: heavy, mono: true)
                marks[.marker] = coated ? ink.withAlphaComponent(0.22) : UIColor(C.accent)
                codes.append(NSRange(location: made.length, length: (span.text("t") as NSString).length))
            }
            if span.flag("i") { marks[.obliqueness] = 0.2 }
            if span.flag("s") { marks[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            if !span.text("u").isEmpty {
                marks[.foregroundColor] = coated ? ink : UIColor(C.link)
                marks[.underlineStyle] = NSUnderlineStyle.single.rawValue
                marks[.span] = at
            }
            made.append(NSAttributedString(string: span.text("t"), attributes: marks))
        }
        for code in codes where code.length > 0 { spread(made, code) }
        return made
    }

    private func spread(_ made: NSMutableAttributedString, _ code: NSRange) {
        let text = made.string as NSString
        widen(made, text.rangeOfComposedCharacterSequence(at: NSMaxRange(code) - 1))
        if code.location > 0 && text.character(at: code.location - 1) != 10 {
            widen(made, text.rangeOfComposedCharacterSequence(at: code.location - 1))
            return
        }
        let style = NSMutableParagraphStyle()
        style.alignment = align
        style.firstLineHeadIndent = codeSide
        made.addAttribute(.paragraphStyle, value: style, range: text.paragraphRange(for: NSRange(location: code.location, length: 0)))
    }

    private func widen(_ made: NSMutableAttributedString, _ range: NSRange) {
        let now = made.attribute(.kern, at: range.location, effectiveRange: nil) as? CGFloat ?? 0
        made.addAttribute(.kern, value: now + codeSide, range: range)
    }

    static func chip(_ chip: Record, _ font: UIFont, _ high: CGFloat, _ ink: UIColor) -> UIImage {
        let name = chip.text("text")
        let face = chip.maybe("face")
        let wide = ceil((name as NSString).size(withAttributes: [.font: font]).width) + 1
        let icon = face == nil ? s(3.5) : high - 4
        let lead = face == nil ? s(1.5) + 1 : 2
        let trail = face == nil ? s(1.5) + 1 : s(1.5) + (face?.flag("main") == true ? s(4) : 0)
        let most = min(320, Look.wide - 96)
        let whole = min(lead + icon + s(1) + wide + trail, most)
        return UIGraphicsImageRenderer(size: CGSize(width: whole + 2, height: high)).image { page in
            let context = page.cgContext
            let box = CGRect(x: 1, y: 0, width: whole, height: high)
            let round = face == nil ? min(Round.md, high / 2) : high / 2
            let usual = [UIColor(C.foreground), UIColor(C.mutedText)].contains(ink)
            (face == nil ? (usual ? UIColor(C.raised) : .clear) : UIColor(C.primary.opacity(0.14))).setFill()
            UIBezierPath(roundedRect: box, cornerRadius: round).fill()
            if face == nil {
                (usual ? UIColor(C.border) : ink.withAlphaComponent(0.35)).setStroke()
                UIBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), cornerRadius: round).stroke()
            }
            let spot = CGRect(x: box.minX + lead, y: (high - icon) / 2, width: icon, height: icon)
            if let face { paint(face, spot, context) } else {
                stamp(chip.text("icon"), spot, UIColor(hue(chip.text("tint"), Color(ink))), context)
            }
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byTruncatingTail
            let left = spot.maxX + s(1)
            (name as NSString).draw(
                in: CGRect(x: left, y: (high - font.lineHeight) / 2, width: max(0, box.maxX - trail - left) + 1, height: font.lineHeight + 1),
                withAttributes: [.font: font, .foregroundColor: ink, .paragraphStyle: style]
            )
            if face?.flag("main") == true { stamp("star-filled", CGRect(x: box.maxX - s(1.5) - s(3), y: (high - s(3)) / 2, width: s(3), height: s(3)), UIColor(Star), context) }
        }
    }

    private static func paint(_ face: Record, _ spot: CGRect, _ context: CGContext) {
        let icon = face.text("icon")
        let shade = face.text("tint")
        if icon.isEmpty {
            UIColor(C.secondary).setFill()
            UIBezierPath(ovalIn: spot).fill()
            let font = Look.face(spot.height * 0.5, bold: true)
            let initial = face.text("initial") as NSString
            let size = initial.size(withAttributes: [.font: font])
            initial.draw(at: CGPoint(x: spot.midX - size.width / 2, y: spot.midY - size.height / 2), withAttributes: [.font: font, .foregroundColor: UIColor(C.foreground)])
            return
        }
        if let image = Art.drawing(icon)?.image {
            context.saveGState()
            UIBezierPath(ovalIn: spot).addClip()
            image.draw(in: spot)
            context.restoreGState()
            return
        }
        UIColor(shade.isEmpty ? C.muted : hex(shade).opacity(0.16)).setFill()
        UIBezierPath(ovalIn: spot).fill()
        stamp(icon, spot.insetBy(dx: spot.width * 0.2, dy: spot.height * 0.2), UIColor(hue(shade, face.has("motion") ? C.foreground : C.mutedText)), context)
    }

    private static func stamp(_ name: String, _ spot: CGRect, _ color: UIColor, _ context: CGContext) {
        guard !name.isEmpty, let drawing = Art.drawing(name) else { return }
        if let image = drawing.image {
            image.draw(in: spot)
            return
        }
        context.saveGState()
        context.translateBy(x: spot.minX, y: spot.minY)
        drawing.paint(context, spot.width, color.cgColor)
        context.restoreGState()
    }
}

private extension NSAttributedString.Key {
    static let span = NSAttributedString.Key("span")
    static let marker = NSAttributedString.Key("marker")
}

private final class Ruler: NSObject, NSLayoutManagerDelegate {
    var high: CGFloat = 20
    var font = UIFont.systemFont(ofSize: 15)

    func layoutManager(
        _ manager: NSLayoutManager, shouldSetLineFragmentRect line: UnsafeMutablePointer<CGRect>, lineFragmentUsedRect used: UnsafeMutablePointer<CGRect>,
        baselineOffset base: UnsafeMutablePointer<CGFloat>, in container: NSTextContainer, forGlyphRange range: NSRange
    ) -> Bool {
        line.pointee.size.height = high
        used.pointee.size.height = high
        base.pointee = high / 2 + (font.ascender + font.descender) / 2
        return true
    }
}

private final class Marker: NSLayoutManager {
    override func drawBackground(forGlyphRange range: NSRange, at origin: CGPoint) {
        super.drawBackground(forGlyphRange: range, at: origin)
        guard let text = textStorage, let container = textContainers.first else { return }
        let side: CGFloat = 3
        let high: CGFloat = 7
        let shown = characterRange(forGlyphRange: range, actualGlyphRange: nil)
        text.enumerateAttribute(.marker, in: shown) { value, part, _ in
            guard let color = value as? UIColor else { return }
            color.setFill()
            let glyphs = glyphRange(forCharacterRange: part, actualCharacterRange: nil)
            enumerateLineFragments(forGlyphRange: glyphs) { line, _, _, row, _ in
                let piece = NSIntersectionRange(glyphs, row)
                guard piece.length > 0 else { return }
                let box = self.boundingRect(forGlyphRange: piece, in: container)
                let base = line.minY + self.location(forGlyphAt: piece.location).y
                let last = self.characterIndexForGlyph(at: NSMaxRange(piece) - 1)
                let tail = text.attribute(.kern, at: last, effectiveRange: nil) as? CGFloat ?? 0
                let mark = CGRect(x: origin.x + box.minX - side, y: origin.y + base - side, width: box.width - tail + 2 * side, height: high)
                UIBezierPath(roundedRect: mark, cornerRadius: high / 2).fill()
            }
        }
    }
}

final class ProseView: TouchView {
    private let storage = NSTextStorage()
    private let manager = Marker()
    private let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
    private let ruler = Ruler()
    private var signature = ""
    private var lit: Int?
    var open: (Int) -> Void = { _ in }

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = .staticText
        container.lineFragmentPadding = 0
        manager.delegate = ruler
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
    }

    required init?(coder: NSCoder) { nil }

    func show(_ script: Script) {
        let next = script.signature
        guard next != signature else { return }
        signature = next
        ruler.high = script.high
        ruler.font = script.font
        storage.setAttributedString(script.text())
        accessibilityLabel = script.plain
        accessibilityCustomActions = script.spans.enumerated().compactMap { at, span in
            let chip = span.maybe("chip")
            guard chip?.maybe("go") != nil || !span.text("u").isEmpty else { return nil }
            return UIAccessibilityCustomAction(name: chip?.text("text") ?? span.text("t")) { [weak self] _ in
                self?.open(at)
                return true
            }
        }
        setNeedsDisplay()
    }

    func size(_ wide: CGFloat) -> CGSize {
        lay(wide)
        let used = manager.usedRect(for: container)
        return CGSize(width: min(wide, ceil(used.maxX) + 1), height: ceil(max(used.maxY, ruler.high)))
    }

    private func lay(_ wide: CGFloat) {
        if container.size.width != wide { container.size = CGSize(width: wide, height: CGFloat.greatestFiniteMagnitude) }
        manager.ensureLayout(for: container)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        lay(bounds.width)
        setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        lay(bounds.width)
        let glyphs = manager.glyphRange(for: container)
        if let lit {
            UIColor(C.primary.opacity(0.18)).setFill()
            manager.enumerateEnclosingRects(forGlyphRange: range(lit), withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: container) { box, _ in
                UIBezierPath(roundedRect: box, cornerRadius: 3).fill()
            }
        }
        manager.drawBackground(forGlyphRange: glyphs, at: .zero)
        manager.drawGlyphs(forGlyphRange: glyphs, at: .zero)
    }

    private func range(_ span: Int) -> NSRange {
        var found = NSRange(location: 0, length: 0)
        storage.enumerateAttribute(.span, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            if value as? Int == span { found = found.length == 0 ? range : NSUnionRange(found, range) }
        }
        return manager.glyphRange(forCharacterRange: found, actualCharacterRange: nil)
    }

    func span(_ point: CGPoint) -> Int? {
        guard storage.length > 0 else { return nil }
        let glyph = manager.glyphIndex(for: point, in: container)
        let box = manager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container)
        guard box.insetBy(dx: -4, dy: -4).contains(point) else { return nil }
        let at = manager.characterIndexForGlyph(at: glyph)
        return at < storage.length ? storage.attribute(.span, at: at, effectiveRange: nil) as? Int : nil
    }

    override func picked(_ point: CGPoint) -> Bool {
        guard let at = span(point) else { return false }
        open(at)
        return true
    }

    override func lighten(_ point: CGPoint?) {
        let next = point.flatMap { span($0) }
        if next != lit {
            lit = next
            setNeedsDisplay()
        }
    }
}

private struct PlainProse: UIViewRepresentable {
    let script: Script
    let tapped: Tapped?
    let open: (Int) -> Void

    func makeUIView(context: Context) -> ProseView { ProseView() }

    func updateUIView(_ view: ProseView, context: Context) {
        view.show(script)
        view.open = open
        view.run = { _ in tapped?.tap?() }
        if let hold = tapped?.hold { view.hold = { _ in hold() } } else { view.hold = nil }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: ProseView, context: Context) -> CGSize? {
        uiView.show(script)
        return uiView.size(proposal.width.map { $0.isFinite ? max(1, $0) : 100_000 } ?? 100_000)
    }
}

@MainActor final class Picked {
    weak var view: UITextView?

    var text: String {
        guard let view, let range = view.selectedTextRange else { return "" }
        return (view.text(in: range) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

private final class ChosenKeeper: NSObject, UITextViewDelegate {
    let ruler = Ruler()
    var signature = ""
    var open: (Int) -> Void = { _ in }
    var picked: Picked?

    func textViewDidChangeSelection(_ view: UITextView) {
        guard let picked else { return }
        if view.selectedRange.length > 0 { picked.view = view } else if picked.view === view { picked.view = nil }
    }

    func textView(_ view: UITextView, shouldInteractWith url: URL, in range: NSRange, interaction: UITextItemInteraction) -> Bool {
        if interaction == .invokeDefaultAction, let at = Int(url.lastPathComponent) { open(at) }
        return false
    }
}

private struct Chosen: UIViewRepresentable {
    let script: Script
    let open: (Int) -> Void

    func makeCoordinator() -> ChosenKeeper { ChosenKeeper() }

    func makeUIView(context: Context) -> UITextView {
        let storage = NSTextStorage()
        let manager = Marker()
        let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        manager.delegate = context.coordinator.ruler
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        let view = UITextView(frame: .zero, textContainer: container)
        view.isEditable = false
        view.isScrollEnabled = false
        view.backgroundColor = .clear
        view.textContainerInset = .zero
        view.linkTextAttributes = [:]
        view.delegate = context.coordinator
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.picked = context.environment.picked
        show(view, context.coordinator)
    }

    private func show(_ view: UITextView, _ keeper: ChosenKeeper) {
        keeper.open = open
        let next = script.signature
        guard keeper.signature != next else { return }
        keeper.signature = next
        keeper.ruler.high = script.high
        keeper.ruler.font = script.font
        let text = NSMutableAttributedString(attributedString: script.text())
        text.enumerateAttribute(.span, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if let at = value as? Int, let url = URL(string: "malakt-span:///\(at)") { text.addAttribute(.link, value: url, range: range) }
        }
        view.attributedText = text
        view.tintColor = UIColor(C.primary)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        show(uiView, context.coordinator)
        let wide = proposal.width.map { $0.isFinite ? max(1, $0) : 100_000 } ?? 100_000
        let size = uiView.sizeThatFits(CGSize(width: wide, height: .greatestFiniteMagnitude))
        return CGSize(width: min(wide, ceil(size.width) + 1), height: ceil(max(size.height, script.high)))
    }
}

func fit(_ natural: [CGFloat], _ room: CGFloat, _ floor: CGFloat) -> [CGFloat] {
    let whole = natural.reduce(0, +)
    guard whole > 0 else { return natural }
    if whole <= room { return natural.map { $0 * room / whole } }
    let least = natural.map { min($0, floor) }
    if least.reduce(0, +) >= room { return least }
    var low = floor
    var high = natural.max() ?? floor
    for _ in 0..<24 {
        let cap = (low + high) / 2
        if natural.reduce(0, { $0 + min($1, cap) }) > room { high = cap } else { low = cap }
    }
    return natural.map { min($0, low) }
}

private struct Grid: View {
    let m: Mobile
    let block: Record
    let size: CGFloat
    @State private var room: CGFloat = 0
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    private var rows: [[[Record]]] {
        (block["rows"] as? [Any] ?? []).map { row in (row as? [Any] ?? []).map { $0 as? [Record] ?? [] } }
    }

    private func natural(_ rows: [[[Record]]], _ small: CGFloat) -> [CGFloat] {
        (0..<(rows.map(\.count).max() ?? 0)).map { column in
            let widths = rows.enumerated().map { at, row -> CGFloat in
                let text = (column < row.count ? row[column] : []).map { span in
                    span.has("chip") ? span.obj("chip").text("text") + "　　" : span.text("t")
                }.joined()
                return measure(text, small, bold: at == 0)
            }
            return (widths.max() ?? 0) + 31
        }
    }

    var body: some View {
        let _ = look
        let rows = rows
        let small = size * 14 / 15
        let widths = fit(natural(rows, small), room - 2, 4 * Look.rem)
        ZStack(alignment: .topLeading) {
            Color.clear.wide().frame(height: 1).room { room = $0 }
            if room > 0 {
                Side {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(rows.indices), id: \.self) { at in
                            line(rows[at], at, widths, small).bottomLine(nil, at < rows.count - 1)
                        }
                    }
                    .panel(usual ? C.raised : .clear, usual ? C.border : ink?.opacity(0.35), Round.md)
                }
            }
        }
    }

    private var usual: Bool { ink == nil || ink == C.foreground }

    private func line(_ row: [[Record]], _ at: Int, _ widths: [CGFloat], _ small: CGFloat) -> some View {
        HStack(alignment: .top, spacing: 0) {
            ForEach(Array(widths.indices), id: \.self) { column in
                Spans(m, column < row.count ? row[column] : [], size: small, bold: at == 0, color: at == 0 ? (usual ? C.mutedText : ink) : nil, align: align(column))
                    .wide(edge(column))
                    .padding(.horizontal, 15).padding(.vertical, 7).padding(.leading, column > 0 ? 1 : 0)
                    .frame(width: widths[column])
                    .frame(maxHeight: .infinity, alignment: .top)
                    .overlay(alignment: .leading) { if column > 0 { Rectangle().fill(C.border).frame(width: 1).allowsHitTesting(false) } }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .background(at == 0 ? C.muted : .clear)
    }

    private func side(_ column: Int) -> String {
        let align = block.strings("align")
        return column < align.count ? align[column] : ""
    }

    private func align(_ column: Int) -> NSTextAlignment { side(column) == "right" ? .right : side(column) == "center" ? .center : .left }
    private func edge(_ column: Int) -> Alignment { side(column) == "right" ? .trailing : side(column) == "center" ? .center : .leading }
}

@MainActor enum Pictures {
    private static var kept: [String: UIImage] = [:]

    static func ready(_ id: String) -> UIImage? { kept[id] }

    static func load(_ m: Mobile, _ id: String, _ ask: Record? = nil) async throws -> UIImage? {
        if let image = kept[id] { return image }
        let image = try await m.copied(ask ?? native("copy_file", ["id": id])) { file, _ in
            await Task.detached { (try? Data(contentsOf: file)).flatMap { Shrink.image($0, 1600) } }.value
        }
        kept[id] = image
        return image
    }

    static func forget() { kept = [:] }
}

struct Picture: View {
    private let m: Mobile
    private let block: Record
    @State private var image: UIImage?
    @Environment(\.look) private var look

    init(_ m: Mobile, _ block: Record) {
        self.m = m
        self.block = block
        _image = State(initialValue: nil)
    }

    var body: some View {
        let _ = look
        let id = block.text("file")
        let alt = block.text("alt")
        if id.isEmpty {
            Btn(alt.isEmpty ? block.text("url") : alt, "image", size: .s) { m.browse(block.text("url")) }
        } else {
            ZStack(alignment: .topLeading) {
                if let image {
                    Image(uiImage: image).resizable().aspectRatio(contentMode: .fit)
                        .frame(maxWidth: image.size.width)
                        .allowsHitTesting(false)
                        .press("picture:\(id)", label: alt, active: C.pressed, corner: Round.md, hold: { m.pictureMenu($0, native("copy_file", ["id": id]), alt) }) { m.openFile(id, alt) }
                } else { Color.clear.frame(width: 1, height: 1) }
            }
            .task(id: id) {
                do { image = try await Pictures.load(m, id) } catch {
                    if !(error is CancellationError) { m.fail(error.localizedDescription) }
                }
            }
        }
    }
}

extension Mobile {
    func openFile(_ id: String, _ name: String) { openFile(native("copy_file", ["id": id]), name) }

    func pictureMenu(_ at: CGRect, _ ask: Record, _ name: String) {
        layers.menu(at, [Choice(tr("ほかのアプリで開く"), "external-link") { [self] in openFile(ask, name, share: true) }], .free)
    }

    func openFile(_ ask: Record, _ name: String, share: Bool = false) {
        run { [self] in
            let folder = try Folder.fresh()
            let file = folder.appendingPathComponent(safeName(name))
            do {
                _ = try await send(ask.with(["path": file.path]))
                if share { Share.open(self, file) { _ in Folder.remove(folder) } } else { Files.open(self, file) { Folder.remove(folder) } }
            } catch {
                Folder.remove(folder)
                throw error
            }
        }
    }
}

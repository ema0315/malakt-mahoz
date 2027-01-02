import SwiftUI
import UIKit

var BAR: CGFloat { max(TOUCH, grip(rem(1.5)) + 10) }
var HEADER: CGFloat { BAR + 6 }

enum Capped {
    static let buttons: CGFloat = 10
    static var cells: CGFloat { (BAR - TOUCH) / 2 }

    static func words(_ height: CGFloat) -> CGFloat { height * 0.41 }
}

struct Cluster<Content: View>: View {
    private let content: Content

    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        HStack(spacing: 0) { content }
            .padding(.horizontal, Capped.cells)
            .frame(height: BAR)
            .pane(BAR / 2, thick: .menu, inset: false)
    }
}

var ROW: CGFloat { u(60) * Look.rows }
let Star: Color = hex("#f5a623")

func quint(_ time: Double) -> Animation? {
    Look.still ? nil : .timingCurve(0.22, 1, 0.36, 1, duration: time)
}

struct Txt: View {
    let text: String
    let size: CGFloat
    let color: Color?
    let bold: Bool
    let mono: Bool
    let strike: Bool
    let lines: Int?
    let align: TextAlignment
    let leading: CGFloat?
    @Environment(\.leading) private var around
    @Environment(\.snug) private var snug
    @Environment(\.ink) private var ink
    @Environment(\.look) private var look
    @Environment(\.halo) private var halo

    init(
        _ text: String, size: CGFloat = Size.SM, color: Color? = nil, bold: Bool = false, mono: Bool = false, strike: Bool = false,
        lines: Int? = nil, align: TextAlignment = .leading, leading: CGFloat? = nil
    ) {
        self.text = text
        self.size = size
        self.color = color
        self.bold = bold
        self.mono = mono
        self.strike = strike
        self.lines = lines
        self.align = align
        self.leading = leading
    }

    var body: some View {
        let _ = look
        let high = snug ? rem(size) : letters(size)
        let most = Look.big && !snug ? nil : lines
        let font = Look.face(high, bold: bold, mono: mono)
        let gap = max(most == 1 ? -font.lineHeight / 2 : 0, high * (leading ?? around) - font.lineHeight)
        Text(verbatim: text)
            .font(Font(font as CTFont))
            .strikethrough(strike)
            .foregroundColor(color ?? ink ?? C.foreground)
            .lineSpacing(max(0, gap))
            .lineLimit(most)
            .truncationMode(.tail)
            .multilineTextAlignment(align)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.vertical, gap / 2)
            .modifier(Haloed(halo: halo))
            .allowsHitTesting(false)
    }
}

struct Haloed: ViewModifier {
    let halo: Halo?
    func body(content: Content) -> some View {
        if let halo {
            content.shadow(color: halo.color, radius: halo.width).shadow(color: halo.color, radius: max(0.5, halo.blur / 2))
        } else {
            content
        }
    }
}

struct Quiet: View {
    let text: String
    let size: CGFloat
    let lines: Int?
    @Environment(\.look) private var look

    init(_ text: String, size: CGFloat = Size.XS, lines: Int? = nil) {
        self.text = text
        self.size = size
        self.lines = lines
    }

    var body: some View {
        let _ = look
        Txt(text, size: size, color: C.mutedText, lines: lines)
    }
}

struct Frame: View {
    let color: Color
    let corner: CGFloat
    var width: CGFloat = 1

    var body: some View {
        RoundedRectangle(cornerRadius: corner, style: .circular).strokeBorder(color, lineWidth: width).allowsHitTesting(false)
    }
}

struct Rule: View {
    var color: Color? = nil
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Rectangle().fill(color ?? C.border).frame(height: 1).allowsHitTesting(false)
    }
}

extension View {
    func bleed(_ side: CGFloat) -> some View { padding(.horizontal, -side) }

    func spill(_ more: CGFloat) -> some View { padding(.trailing, -more) }

    func panel(_ fill: Color, _ line: Color?, _ corner: CGFloat, inset: Bool = true) -> some View {
        padding(inset && line != nil ? 1 : 0)
            .background(fill)
            .clipShape(RoundedRectangle(cornerRadius: corner, style: .circular))
            .overlay(Frame(color: line ?? .clear, corner: corner))
    }

    func bottomLine(_ color: Color? = nil, _ on: Bool = true) -> some View {
        padding(.bottom, on ? 1 : 0).overlay(alignment: .bottom) { if on { Rule(color: color) } }
    }

    func topLine(_ color: Color? = nil) -> some View {
        padding(.top, 1).overlay(alignment: .top) { Rule(color: color) }
    }

    func leftLine(_ width: CGFloat = 1, _ color: Color? = nil) -> some View {
        padding(.leading, width).overlay(alignment: .leading) { Rectangle().fill(color ?? C.border).frame(width: width).allowsHitTesting(false) }
    }

    func dashed(_ color: Color, _ corner: CGFloat, inset: Bool = true) -> some View {
        padding(inset ? 1 : 0).overlay(
            RoundedRectangle(cornerRadius: corner, style: .circular)
                .strokeBorder(color, style: StrokeStyle(lineWidth: 1, dash: [4, 3])).allowsHitTesting(false)
        )
    }

    func wide(_ alignment: Alignment = .leading) -> some View { frame(maxWidth: .infinity, alignment: alignment) }

    func room(_ change: @escaping (CGFloat) -> Void) -> some View {
        background(GeometryReader { room in
            Color.clear.onAppear { change(room.size.width) }.onChange(of: room.size.width) { change($0) }
        })
    }

    func tall(_ change: @escaping (CGFloat) -> Void) -> some View {
        background(GeometryReader { room in
            Color.clear.onAppear { change(room.size.height) }.onChange(of: room.size.height) { change($0) }
        })
    }

    func spoken(
        _ tag: String, _ label: String, enabled: Bool, on: Bool?, state: Told? = nil, more: String = "", hold: (() -> Void)? = nil, run: @escaping () -> Void
    ) -> some View {
        modifier(Spoken(tag: tag, label: label, enabled: enabled, on: on, state: state, more: more, hold: hold, run: run))
    }

    func press(
        _ tag: String = "", label: String = "", enabled: Bool = true, base: Color = .clear, active: Color? = nil, corner: CGFloat = 0, on: Bool? = nil,
        state: Told? = nil, more: String = tr("メニュー"), hold: ((CGRect) -> Void)? = nil, run: @escaping () -> Void
    ) -> some View {
        press(tag, label: label, enabled: enabled, base: base, active: active, corner: corner, on: on, state: state, more: more, hold: hold, at: { _ in run() })
    }

    func press(
        _ tag: String = "", label: String = "", enabled: Bool = true, base: Color = .clear, active: Color? = nil, corner: CGFloat = 0, on: Bool? = nil,
        state: Told? = nil, more: String = tr("メニュー"), hold: ((CGRect) -> Void)? = nil, at: @escaping (CGRect) -> Void
    ) -> some View {
        modifier(Press(
            tag: tag, label: label, enabled: enabled, base: base, active: active ?? C.accent, corner: corner, on: on, state: state, more: more, hold: hold, run: at
        ))
    }

    func key(_ tag: String, label: String, base: Color, active: Color, repeats: Bool, run: @escaping () -> Void) -> some View {
        modifier(Press(
            tag: tag, label: label, enabled: true, base: base, active: active, corner: Round.md, on: nil, state: nil, more: "", hold: nil,
            strike: repeats ? .repeated : .once, run: { _ in run() }
        ))
    }

    func tap(
        _ tag: String = "", label: String = "", enabled: Bool = true, state: Told? = nil, more: String = tr("メニュー"), hold: ((CGRect) -> Void)? = nil,
        run: @escaping () -> Void
    ) -> some View {
        press(tag, label: label, enabled: enabled, active: .clear, state: state, more: more, hold: hold, run: run)
    }

    func tap(
        _ tag: String = "", label: String = "", enabled: Bool = true, state: Told? = nil, more: String = tr("メニュー"), hold: ((CGRect) -> Void)? = nil,
        at: @escaping (CGRect) -> Void
    ) -> some View {
        press(tag, label: label, enabled: enabled, active: .clear, state: state, more: more, hold: hold, at: at)
    }
}

enum Told: Equatable {
    case flips(Bool)
    case folds(Bool)

    var words: String {
        switch self {
        case .flips(let on): return on ? tr("オン") : tr("オフ")
        case .folds(let open): return open ? tr("開いている") : tr("閉じている")
        }
    }

    var flips: Bool { if case .flips = self { return true } else { return false } }
}

struct Spoken: ViewModifier {
    let tag: String
    let label: String
    let enabled: Bool
    let on: Bool?
    let state: Told?
    let more: String
    let hold: (() -> Void)?
    let run: () -> Void

    func body(content: Content) -> some View {
        if label.isEmpty {
            told(content.accessibilityElement(children: .combine))
        } else {
            told(content.accessibilityElement(children: .ignore).accessibilityLabel(Text(verbatim: label)))
        }
    }

    @ViewBuilder private func told<V: View>(_ view: V) -> some View {
        if let state { traits(view.accessibilityValue(Text(verbatim: state.words))) } else { traits(view) }
    }

    private var kinds: AccessibilityTraits {
        if #available(iOS 17.0, *), state?.flips == true { return [.isButton, .isToggle] }
        return on == true ? [.isButton, .isSelected] : .isButton
    }

    private func traits<V: View>(_ view: V) -> some View {
        view.modifier(SpokenArea())
            .accessibilityAddTraits(kinds)
            .accessibilityIdentifier(tag)
            .accessibilityAction {
                guard enabled else { return }
                InputKeeper.settle()
                run()
            }
            .accessibilityActions { if enabled, let hold, !more.isEmpty { Button(more, action: hold) } }
            .disabled(!enabled)
            .background { if !enabled { Touch(enabled: false) { _ in } } }
    }
}

private struct SpokenArea: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 17.0, *) { content.contentShape(.accessibility, Rectangle()) } else { content }
    }
}

struct Pressed: View {
    let down: Bool
    let base: Color
    let active: Color
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            if !down { base } else { lit }
        }
    }

    @ViewBuilder private var lit: some View {
        switch Look.feel {
        case "glass":
            base
            LinearGradient(colors: [C.foreground.opacity(0.06), C.foreground.opacity(0.16)], startPoint: .top, endPoint: .bottom)
        case "crisp":
            base
            C.foreground.opacity(0.16)
        case "tint":
            base
            C.primary.opacity(0.28)
        default:
            active
        }
    }
}

struct Press: ViewModifier {
    let tag: String
    let label: String
    let enabled: Bool
    let base: Color
    let active: Color
    let corner: CGFloat
    let on: Bool?
    let state: Told?
    let more: String
    let hold: ((CGRect) -> Void)?
    var strike = Strike.release
    let run: (CGRect) -> Void
    @State private var down = false
    @State private var anchor = Anchor()

    func body(content: Content) -> some View {
        content
            .background(Touch(tag: tag, label: label, enabled: enabled, on: on == true, strike: strike, anchor: anchor, hold: hold, change: { down = $0 }, run: run).accessibilityHidden(true))
            .background(Pressed(down: down && active != .clear, base: base, active: active))
            .modifier(Rounded(corner: corner))
            .spoken(tag, label, enabled: enabled, on: on, state: state, more: more, hold: hold.map { hold in { hold(anchor.rect) } }) { run(anchor.rect) }
    }
}

private struct Rounded: ViewModifier {
    let corner: CGFloat

    func body(content: Content) -> some View {
        if corner > 0 { content.clipShape(RoundedRectangle(cornerRadius: corner, style: .circular)) } else { content }
    }
}

final class Anchor {
    weak var view: UIView?
    @MainActor var rect: CGRect { view.map { $0.convert($0.bounds, to: nil) } ?? .zero }
}

enum Strike { case release, once, repeated }

struct Touch: UIViewRepresentable {
    var tag = ""
    var label = ""
    var enabled = true
    var on = false
    var spoken = false
    var tapOnly = false
    var strike = Strike.release
    var anchor: Anchor? = nil
    var hold: ((CGRect) -> Void)? = nil
    var change: (Bool) -> Void = { _ in }
    let run: (CGRect) -> Void

    func makeUIView(context: Context) -> TouchView { TouchView() }

    func updateUIView(_ view: TouchView, context: Context) {
        view.accessibilityIdentifier = tag
        view.accessibilityLabel = label
        view.isAccessibilityElement = spoken
        view.accessibilityTraits = on ? .selected : []
        if spoken { view.accessibilityTraits.insert(.button) }
        view.enabled = enabled
        view.tapOnly = tapOnly
        view.strike = strike
        view.hold = hold
        view.change = change
        view.run = run
        anchor?.view = view
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: TouchView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1, height: proposal.height ?? 1)
    }
}

struct Pin: UIViewRepresentable {
    let anchor: Anchor

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: UIView, context: Context) { anchor.view = view }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1, height: proposal.height ?? 1)
    }
}

class TouchView: UIView {
    var enabled = true
    var tapOnly = false
    var strike = Strike.release
    var hold: ((CGRect) -> Void)?
    var change: (Bool) -> Void = { _ in }
    var run: (CGRect) -> Void = { _ in }
    private var down = false
    private var began = Date.distantPast
    private var start = CGPoint.zero
    private var clock: Task<Void, Never>?

    var rect: CGRect { convert(bounds, to: nil) }

    static let fired = Notification.Name("fired")

    func fire() {
        guard enabled else { return }
        InputKeeper.settle()
        NotificationCenter.default.post(name: TouchView.fired, object: nil)
        run(rect)
    }

    override func accessibilityActivate() -> Bool {
        fire()
        return enabled
    }

    func fireHold() { if enabled { hold?(rect) } }

    static func follow(_ touch: UITouch) {
        guard let key = touch.view as? TouchView, key.strike != .release else { return }
        switch touch.phase {
        case .began: key.land(touch.location(in: key))
        case .moved: if key.strayed(touch.location(in: key)) { key.stop() }
        case .ended, .cancelled: key.stop()
        default: break
        }
    }

    private func strayed(_ point: CGPoint) -> Bool { !bounds.insetBy(dx: -24, dy: -24).contains(point) }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        if strike == .release { land(touches.first?.location(in: self)) }
    }

    func land(_ point: CGPoint?) {
        guard enabled else { return }
        clock?.cancel()
        down = true
        began = Date()
        start = point.map { convert($0, to: nil) } ?? .zero
        change(true)
        lighten(point)
        if strike != .release { fire() }
        if strike == .repeated { return again() }
        guard hold != nil else { return }
        clock = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 450_000_000)
            guard let self, !Task.isCancelled, self.down else { return }
            self.stop()
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            self.fireHold()
        }
    }

    static let firstRepeat: UInt64 = 400_000_000
    static let nextRepeat: UInt64 = 50_000_000

    private func again() {
        clock = Task { [weak self] in
            var rest = Self.firstRepeat
            while true {
                try? await Task.sleep(nanoseconds: rest)
                guard let self, !Task.isCancelled, self.down, self.window != nil else { return }
                self.fire()
                rest = Self.nextRepeat
            }
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard strike == .release, down, let touch = touches.first else { return }
        if strayed(touch.location(in: self)) { return stop() }
        let now = touch.location(in: nil)
        if tapOnly, hypot(now.x - start.x, now.y - start.y) > 10 { stop() }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard strike == .release, down else { return }
        stop()
        if let touch = touches.first, picked(touch.location(in: self)) { return }
        fire()
    }

    func picked(_ point: CGPoint) -> Bool { false }

    func lighten(_ point: CGPoint?) {}

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { if strike == .release { stop() } }

    func stop() {
        clock?.cancel()
        clock = nil
        guard down else { return }
        down = false
        let rest = 0.09 - Date().timeIntervalSince(began)
        guard rest > 0 else {
            relax()
            return
        }
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(rest * 1_000_000_000))
            guard let self, !self.down else { return }
            self.relax()
        }
    }

    private func relax() {
        change(false)
        lighten(nil)
    }
}

enum Fill { case ghost, framed, primary, success, danger, dangerFramed }

enum Big {
    case xs, s, m, l

    var height: CGFloat {
        switch self {
        case .xs: return 22 / 17.6
        case .s: return 1.5
        case .m, .l: return 2
        }
    }
    var margin: CGFloat { max(0, (TOUCH - grip(rem(height))) / 2) }
    var side: CGFloat {
        switch self {
        case .xs: return 0.25
        case .s: return 0.5
        case .m: return 0.625
        case .l: return 0.75
        }
    }
    var gap: CGFloat {
        switch self {
        case .xs, .s: return 0.25
        case .m, .l: return 0.5
        }
    }
    var icon: CGFloat {
        switch self {
        case .xs: return 0.75
        case .s: return 0.875
        case .m: return 1
        case .l: return 1.5
        }
    }
    var text: CGFloat {
        switch self {
        case .xs: return Size.XS
        case .s, .m: return Size.SM
        case .l: return Size.BASE
        }
    }
}

struct Coat {
    let fill: Color
    let line: Color?
    let text: Color
    let active: Color
    let activeText: Color

    init(_ kind: Fill) {
        switch kind {
        case .ghost: (fill, line, text, active, activeText) = (.clear, nil, C.secondaryText, C.pressed, C.accentText)
        case .framed: (fill, line, text, active, activeText) = (C.raised, C.border, C.foreground, C.pressed, C.foreground)
        case .primary: (fill, line, text, active, activeText) = (C.primaryFill, C.primary, C.primaryText, C.primaryPressed, C.primaryText)
        case .success: (fill, line, text, active, activeText) = (C.successFill, C.success, C.successText, C.successPressed, C.successText)
        case .danger: (fill, line, text, active, activeText) = (C.dangerFill, C.danger, C.dangerText, C.dangerPressed, C.dangerText)
        case .dangerFramed: (fill, line, text, active, activeText) = (C.raised, C.danger.opacity(0.4), C.danger, C.dangerPressed, C.dangerText)
        }
    }

    init(resting kind: Fill) {
        let usual = Coat(kind)
        let framed = kind == .framed || kind == .dangerFramed
        fill = kind == .ghost ? .clear : usual.fill.opacity(framed ? 0.5 : 0.15)
        line = framed ? usual.line?.opacity(0.5) : nil
        text = C.faint
        active = fill
        activeText = C.faint
    }
}

struct Btn: View {
    private let label: String
    private let icon: String
    private let fill: Fill
    private let size: Big
    private let tip: String
    private let tag: String
    private let enabled: Bool
    private let busy: Bool
    private var heard = false
    private let on: Bool
    private let corner: CGFloat?
    private let bold: Bool
    private let tint: Color?
    private let more: Bool
    private let start: Bool
    private let wide: Bool
    private let whole: Bool
    private let run: (CGRect) -> Void
    private var held: ((CGRect) -> Void)?
    private var ticks = false
    @State private var down = false
    @State private var presses = 0
    @State private var ticked = false
    @State private var anchor = Anchor()
    @Environment(\.layers) private var layers
    @Environment(\.glazed) private var glazed
    @Environment(\.footed) private var footed
    @Environment(\.look) private var look

    init(
        _ label: String = "", _ icon: String = "", fill: Fill = .framed, size: Big = .m, tip: String? = nil, tag: String? = nil,
        enabled: Bool = true, busy: Bool = false, on: Bool = false, corner: CGFloat? = nil, bold: Bool = false, tint: Color? = nil,
        more: Bool = false, start: Bool = false, wide: Bool = false, whole: Bool = false, place: @escaping (CGRect) -> Void
    ) {
        self.label = label
        self.icon = icon
        self.fill = fill
        self.size = size
        self.tip = tip ?? label
        self.tag = tag ?? tip ?? label
        self.enabled = enabled
        self.busy = busy
        self.on = on
        self.corner = corner
        self.bold = bold
        self.tint = tint
        self.more = more
        self.start = start
        self.wide = wide
        self.whole = whole
        run = place
    }

    init(
        _ label: String = "", _ icon: String = "", fill: Fill = .framed, size: Big = .m, tip: String? = nil, tag: String? = nil,
        enabled: Bool = true, busy: Bool = false, on: Bool = false, corner: CGFloat? = nil, bold: Bool = false, tint: Color? = nil,
        more: Bool = false, start: Bool = false, wide: Bool = false, whole: Bool = false, run: @escaping () -> Void
    ) {
        self.init(
            label, icon, fill: fill, size: size, tip: tip, tag: tag, enabled: enabled, busy: busy, on: on, corner: corner, bold: bold, tint: tint,
            more: more, start: start, wide: wide, whole: whole, place: { _ in run() }
        )
    }

    init(
        icon: String, fill: Fill = .framed, size: Big = .m, tip: String = "", tag: String? = nil, enabled: Bool = true, busy: Bool = false,
        on: Bool = false, corner: CGFloat? = nil, tint: Color? = nil, more: Bool = false, place: @escaping (CGRect) -> Void
    ) {
        self.init(
            "", icon, fill: fill, size: size, tip: tip, tag: tag, enabled: enabled, busy: busy, on: on, corner: corner, tint: tint, more: more,
            place: place
        )
    }

    init(
        icon: String, fill: Fill = .framed, size: Big = .m, tip: String = "", tag: String? = nil, enabled: Bool = true, busy: Bool = false,
        on: Bool = false, corner: CGFloat? = nil, tint: Color? = nil, more: Bool = false, run: @escaping () -> Void
    ) {
        self.init(
            "", icon, fill: fill, size: size, tip: tip, tag: tag, enabled: enabled, busy: busy, on: on, corner: corner, tint: tint, more: more,
            place: { _ in run() }
        )
    }

    private var square: Bool { label.isEmpty && !more }

    func holding(_ show: @escaping (CGRect) -> Void) -> Btn {
        var made = self
        made.held = show
        return made
    }

    func ticking() -> Btn {
        var made = self
        made.ticks = true
        return made
    }

    func pressedWhileBusy() -> Btn {
        var next = self
        next.heard = true
        return next
    }

    private func press(_ rect: CGRect) {
        if ticks {
            ticked = true
            presses += 1
        }
        run(rect)
    }

    var body: some View {
        let _ = look
        let off = !enabled && !busy
        let coat = off ? Coat(resting: fill) : Coat(fill)
        let round = corner ?? Round.md
        let high = grip(rem(size.height))
        let framed = fill == .framed || fill == .dangerFramed
        let floats = !glazed && !off && fill != .ghost && !Look.solid
        inside(down ? coat.activeText : off ? coat.text : tint ?? coat.text)
            .padding(.horizontal, square ? 0 : rem(size.side) + (framed ? 1 : 0))
            .padding(.vertical, square ? 0 : whole || footed ? s(1) : (size == .xs ? 1 : 2))
            .frame(minWidth: square ? high : nil, maxWidth: wide ? .infinity : nil, minHeight: high, alignment: start ? .leading : .center)
            .background(Pressed(down: down, base: floats ? .clear : on && fill == .ghost ? C.secondary : coat.fill, active: coat.active))
            .clipShape(RoundedRectangle(cornerRadius: round, style: .circular))
            .modifier(Afloat(on: floats, corner: round, tint: framed ? nil : coat.fill, line: fill == .framed ? nil : coat.line, frame: coat.line))
            .opacity(busy ? 0.8 : 1)
            .allowsHitTesting(false)
            .frame(minWidth: TOUCH, maxWidth: wide ? .infinity : nil, minHeight: TOUCH)
            .background(Touch(tag: tag, enabled: enabled && (!busy || heard), anchor: anchor, hold: hint, change: { down = $0 }, run: press))
            .spoken(
                tag, label.isEmpty ? tip : label, enabled: enabled && (!busy || heard), on: on ? true : nil, more: tr("メニュー"), hold: held.map { held in { held(anchor.rect) } }
            ) { press(anchor.rect) }
            .task(id: presses) {
                guard ticked else { return }
                try? await Task.sleep(nanoseconds: 1_200_000_000)
                if !Task.isCancelled { ticked = false }
            }
    }

    private func inside(_ color: Color) -> some View {
        HStack(spacing: rem(size.gap)) {
            if busy { Spinner(grip(rem(size.icon)), color) } else if !icon.isEmpty { Icon(ticked ? "check" : icon, size: grip(rem(size.icon)), tint: color) }
            if !label.isEmpty { Txt(label, size: size.text, color: color, bold: bold, lines: whole || footed ? nil : 1, leading: 1.25) }
            if start && wide && more { Spacer(minLength: 0) }
            if more { Icon("chevron-down", size: rem(0.75), tint: C.mutedText) }
        }
    }

    private func hint(_ rect: CGRect) {
        if let held { held(rect) } else { layers?.tip(tip, rect) }
    }
}

private struct Afloat: ViewModifier {
    let on: Bool
    let corner: CGFloat
    let tint: Color?
    let line: Color?
    let frame: Color?

    func body(content: Content) -> some View {
        if on { content.pane(corner, tint: tint, line: line, inset: false) } else { content.overlay(Frame(color: frame ?? .clear, corner: corner)) }
    }
}

struct Spinner: View {
    let size: CGFloat
    let color: Color?
    @Environment(\.look) private var look

    init(_ size: CGFloat = rem(1), _ color: Color? = nil) {
        self.size = size
        self.color = color
    }

    var body: some View {
        let _ = look
        TimelineView(.animation(minimumInterval: 1 / 30, paused: false)) { time in
            let part = time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 0.8) / 0.8
            Icon("loader-circle", size: size, tint: color ?? C.mutedText).rotationEffect(.degrees(part * 360))
        }
    }
}

struct Chip: View {
    private let label: String
    private let on: Bool
    private let icon: String
    private let tag: String
    private let tip: String
    private let hint: String
    private let run: () -> Void
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink
    @Environment(\.layers) private var layers

    init(_ label: String, _ on: Bool, icon: String = "", tag: String = "", tip: String = "", hint: String = "", run: @escaping () -> Void) {
        self.label = label
        self.on = on
        self.icon = icon
        self.tag = tag
        self.tip = tip
        self.hint = hint
        self.run = run
    }

    var body: some View {
        let _ = look
        let color = on ? C.primaryText : ink ?? C.foreground
        HStack(spacing: s(1)) {
            if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: color) }
            if !label.isEmpty { Txt(label, color: color, lines: 1) }
        }
        .padding(.horizontal, s(2) + 1).padding(.vertical, s(0.5) + 1)
        .press(
            tag, label: label.isEmpty ? tip : label, base: on ? C.primaryFill : .clear, active: on ? C.primaryPressed : C.pressed, corner: Round.md, on: on,
            hold: hint.isEmpty ? nil : { layers?.tip(hint, $0) }, run: run
        )
        .overlay(Frame(color: on ? C.primary : C.border, corner: Round.md))
    }
}

struct Pill: View {
    private let label: String
    private let on: Bool
    private let tag: String
    private let enabled: Bool
    private let run: () -> Void
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    init(_ label: String, _ on: Bool, tag: String? = nil, enabled: Bool = true, run: @escaping () -> Void) {
        self.label = label
        self.on = on
        self.tag = tag ?? label
        self.enabled = enabled
        self.run = run
    }

    var body: some View {
        let _ = look
        Txt(label, size: Size.XS, color: on ? C.accentText : ink ?? C.foreground, bold: on, lines: 1)
            .padding(.horizontal, s(2) + 1).padding(.vertical, s(1) + 1)
            .frame(minHeight: s(7))
            .press(tag, label: label, enabled: enabled, base: on ? C.accent : C.raised, active: C.pressed, corner: 99, on: on, run: run)
            .overlay(Capsule(style: .circular).strokeBorder(on ? C.primary : C.border, lineWidth: 1).allowsHitTesting(false))
            .opacity(enabled ? 1 : 0.5)
    }
}

struct Avatar: View {
    let face: Record
    let size: CGFloat
    @Environment(\.look) private var look

    init(_ face: Record, _ size: CGFloat = rem(1.5)) {
        self.face = face
        self.size = size
    }

    var body: some View {
        let _ = look
        let icon = face.text("icon")
        ZStack {
            Circle().fill(icon.isEmpty ? C.secondary : C.muted)
            if icon.isEmpty { Txt(face.text("initial"), size: size / Look.rem * 0.5, bold: true, lines: 1, leading: 1.25).snug() }
            else { Icon(icon, size: size * 0.6, tint: C.mutedText) }
        }
        .frame(width: size, height: size)
        .allowsHitTesting(false)
    }
}

struct Face: View {
    let face: Record
    let size: CGFloat
    let busy: Bool
    let round: Bool
    @Environment(\.look) private var look

    init(_ face: Record, _ size: CGFloat, busy: Bool = false, round: Bool = true) {
        self.face = face
        self.size = size
        self.busy = busy
        self.round = round
    }

    var body: some View {
        let _ = look
        ZStack {
            if busy && !Look.still {
                TimelineView(.animation(minimumInterval: 1 / 30, paused: false)) { time in
                    let part = time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.4) / 1.4
                    still.offset(y: size * 0.12 * CGFloat(-cos(part * 2 * Double.pi)))
                }
            } else { still }
        }
        .frame(width: size, height: size)
        .allowsHitTesting(false)
    }

    private var still: some View {
        ZStack {
            picture
            if face.flag("main") { badge }
        }.frame(width: size, height: size)
    }

    @ViewBuilder private var picture: some View {
        let icon = face.text("icon")
        if icon.hasPrefix("custom") { Icon(icon, size: size, round: true) }
        else {
            let color = hue(face.text("tint"), C.foreground)
            if round { Circle().fill(face.text("tint").isEmpty ? C.muted : color.opacity(0.16)) }
            Icon(icon, size: round ? size * 0.6 : size, tint: color)
        }
    }

    private var badge: some View {
        let star = max(size * 0.5, 15)
        return ZStack {
            Icon("star-filled", size: star * 1.05, tint: C.background)
            Icon("star-filled", size: star * 0.72, tint: Star)
        }
        .frame(width: star, height: star)
        .offset(x: size / 2 - star / 2 + star * 0.25, y: size / 2 - star / 2 + star * 0.2)
    }
}

struct MainStar: View {
    var size: CGFloat = s(3)
    var body: some View { Icon("star-filled", size: size, tint: Star) }
}

struct Speaker: View {
    let face: Record
    let size: CGFloat
    let busy: Bool

    init(_ face: Record, _ size: CGFloat, busy: Bool = false) {
        self.face = face
        self.size = size
        self.busy = busy
    }

    var body: some View {
        if face.has("motion") { Face(face, size, busy: busy) } else { Avatar(face, size) }
    }
}

struct StatusBadge: View {
    let status: Record
    let width: CGFloat?
    @Environment(\.look) private var look

    init(_ status: Record, width: CGFloat? = nil) {
        self.status = status
        self.width = width
    }

    var body: some View {
        let _ = look
        let color = C.tone(status.text("tone"))
        HStack(spacing: s(1)) {
            Icon(status.text("icon"), size: rem(0.75), tint: color)
            Txt(status.text("label"), size: Size.XS, bold: true, lines: 1)
        }
        .padding(.horizontal, s(2) + 1).padding(.vertical, s(0.5) + 1)
        .frame(width: width, alignment: .leading)
        .background(Capsule(style: .circular).fill(C.raised))
        .overlay(Capsule(style: .circular).strokeBorder(C.border, lineWidth: 1))
        .fixedSize()
        .allowsHitTesting(false)
    }
}

struct PriorityLabel: View {
    let priority: Record
    @Environment(\.look) private var look
    @Environment(\.ink) private var ink

    init(_ priority: Record) { self.priority = priority }

    var body: some View {
        let _ = look
        let tone = priority.text("tone")
        HStack(spacing: s(1.5)) {
            if !priority.isNull("icon") { Icon(priority.text("icon"), size: rem(0.875), tint: C.tone(tone)) }
            Txt(priority.text("label"), color: tone == "muted" ? C.mutedText : ink ?? C.foreground, lines: 1)
        }
        .fixedSize()
        .allowsHitTesting(false)
    }
}

func badgeHeight(small: Bool, snug: Bool) -> CGFloat {
    let size: CGFloat = small ? 0.6875 : 0.75
    return max(rem(small ? 1.125 : 1.25), (snug ? rem(size) : letters(size)) * 1.25)
}

struct Count: View {
    let value: Int
    let small: Bool
    @Environment(\.look) private var look
    @Environment(\.snug) private var snug

    init(_ value: Int, small: Bool = false) {
        self.value = value
        self.small = small
    }

    var body: some View {
        let _ = look
        if value > 0 {
            let high = badgeHeight(small: small, snug: snug)
            Txt(value > 99 ? "99+" : String(value), size: small ? 0.6875 : 0.75, color: C.dangerText, bold: true, lines: 1, leading: 1.25)
                .padding(.horizontal, rem(small ? 0.25 : 0.375))
                .frame(minWidth: high, minHeight: high, maxHeight: high)
                .background(Capsule(style: .circular).fill(C.danger))
                .fixedSize()
                .allowsHitTesting(false)
        }
    }
}

struct Percent: View {
    let value: Int
    let width: CGFloat
    @Environment(\.look) private var look

    init(_ value: Int, _ width: CGFloat) {
        self.value = value
        self.width = width
    }

    var body: some View {
        let _ = look
        let part = min(1, max(0, CGFloat(value) / 100))
        ZStack(alignment: .leading) {
            Capsule(style: .circular).fill(C.muted)
            Capsule(style: .circular).fill(C.primary).frame(width: width * part)
        }
        .frame(width: width, height: u(6))
        .clipShape(Capsule(style: .circular))
        .animation(quint(0.2), value: value)
        .allowsHitTesting(false)
    }
}

struct Check: View {
    private let on: Bool
    private let tip: String
    private let tag: String
    private let small: Bool
    private let change: () -> Void

    init(_ on: Bool, tip: String = "", tag: String? = nil, small: Bool = false, change: @escaping () -> Void) {
        self.on = on
        self.tip = tip
        self.tag = tag ?? tip
        self.small = small
        self.change = change
    }

    var body: some View {
        let box = rem(small ? 0.875 : 1)
        let area = max(box, 36)
        Tick(on, box).frame(width: area, height: area).press(tag, label: tip, active: .clear, on: on, state: .flips(on), run: change).padding((box - area) / 2)
    }
}

struct Tick: View {
    let on: Bool
    let box: CGFloat
    @Environment(\.look) private var look

    init(_ on: Bool, _ box: CGFloat = rem(1)) {
        self.on = on
        self.box = box
    }

    var body: some View {
        let _ = look
        let corner = min(4, Round.md)
        ZStack {
            RoundedRectangle(cornerRadius: corner, style: .circular).fill(on ? C.primary : C.field)
            Frame(color: on ? C.primary : C.input, corner: corner)
            Icon("check", size: box * 0.75, tint: C.primaryText).opacity(on ? 1 : 0)
        }
        .frame(width: box, height: box)
        .animation(quint(0.12), value: on)
        .allowsHitTesting(false)
    }
}

struct Toggle: View {
    private let on: Bool
    private let enabled: Bool
    private let tip: String
    private let tag: String
    private let change: (Bool) -> Void
    @Environment(\.look) private var look

    init(_ on: Bool, enabled: Bool = true, tip: String = "", tag: String? = nil, change: @escaping (Bool) -> Void) {
        self.on = on
        self.enabled = enabled
        self.tip = tip
        self.tag = tag ?? tip
        self.change = change
    }

    var body: some View {
        let _ = look
        ZStack(alignment: .leading) {
            Capsule(style: .circular).fill(on ? C.primary : C.toggle).frame(width: 36, height: 20)
            Circle().fill(C.background).frame(width: 16, height: 16).offset(x: on ? 18 : 2)
        }
        .frame(width: 36, height: 28)
        .allowsHitTesting(false)
        .animation(quint(0.15), value: on)
        .press(tag, label: tip, enabled: enabled, active: .clear, on: on, state: .flips(on)) { change(!on) }
        .opacity(enabled ? 1 : 0.5)
    }
}

struct OnOff: View {
    private let on: Bool
    private let tip: String
    private let tag: String
    private let enabled: Bool
    private let change: (Bool) -> Void
    @Environment(\.look) private var look

    init(_ on: Bool, tip: String = "", tag: String? = nil, enabled: Bool = true, change: @escaping (Bool) -> Void) {
        self.on = on
        self.tip = tip
        self.tag = tag ?? tip
        self.enabled = enabled
        self.change = change
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(on ? tr("オン") : tr("オフ"), color: on ? nil : C.mutedText, lines: 1).accessibilityHidden(true)
            Toggle(on, enabled: enabled, tip: tip, tag: tag, change: change)
        }
    }
}

struct RemoveX: View {
    private let tip: String
    private let tag: String
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ tip: String, tag: String? = nil, run: @escaping () -> Void) {
        self.tip = tip
        self.tag = tag ?? tip
        self.run = run
    }

    var body: some View {
        let _ = look
        Btn(icon: "x", fill: .ghost, size: .xs, tip: tip, tag: tag, corner: 99, tint: C.mutedText, run: run)
    }
}

struct FieldLabel: View {
    let text: String
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        let _ = look
        Txt(text, size: Size.XS, color: C.mutedText, bold: true).accessibilityAddTraits(.isHeader)
    }
}

struct Card<Content: View>: View {
    private let pad: CGFloat
    private let gap: CGFloat
    private let content: Content

    init(pad: CGFloat = s(4), gap: CGFloat = s(2), @ViewBuilder content: () -> Content) {
        self.pad = pad
        self.gap = gap
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: gap) { content }.wide().padding(pad).pane()
    }
}

struct Push: View {
    var body: some View { Spacer(minLength: 0).layoutValue(key: Pushing.self, value: true) }
}

struct Ends<Lead: View, Tail: View>: View {
    private let spacing: CGFloat
    private let lead: Lead
    private let tail: Tail
    @Environment(\.look) private var look
    @Environment(\.snug) private var snug

    init(spacing: CGFloat = s(2), @ViewBuilder lead: () -> Lead, @ViewBuilder tail: () -> Tail) {
        self.spacing = spacing
        self.lead = lead()
        self.tail = tail()
    }

    var body: some View {
        let _ = look
        if Look.big && !snug { VStack(alignment: .leading, spacing: 0) { lead; tail } } else {
            HStack(spacing: spacing) {
                lead
                tail.layoutPriority(1)
            }
        }
    }
}

struct Pushing: LayoutValueKey { static let defaultValue = false }

struct Wrap: Layout {
    var gap: CGFloat = s(2)
    var gapY: CGFloat? = nil
    var end = false

    private struct Row {
        var items: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func rows(_ limit: CGFloat, _ sizes: [CGSize]) -> [Row] {
        var made: [Row] = []
        var row = Row()
        for (index, size) in sizes.enumerated() {
            let more = size.width + (row.items.isEmpty ? 0 : gap)
            if !row.items.isEmpty && row.width + more > limit + 0.5 {
                made.append(row)
                row = Row()
            }
            row.width += size.width + (row.items.isEmpty ? 0 : gap)
            row.height = max(row.height, size.height)
            row.items.append(index)
        }
        if !row.items.isEmpty { made.append(row) }
        return made
    }

    private func sizes(_ limit: CGFloat, _ subviews: Subviews) -> [CGSize] {
        subviews.map { view in
            if view[Pushing.self] { return .zero }
            let ideal = view.sizeThatFits(.unspecified)
            guard ideal.width > limit else { return ideal }
            let fitted = view.sizeThatFits(ProposedViewSize(width: limit, height: nil))
            return CGSize(width: min(fitted.width, limit), height: fitted.height)
        }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let limit = proposal.width ?? .infinity
        let made = rows(limit, sizes(limit, subviews))
        let pushed = subviews.contains { $0[Pushing.self] }
        let widest = made.map(\.width).max() ?? 0
        let tall = made.map(\.height).reduce(0, +) + (gapY ?? gap) * CGFloat(max(0, made.count - 1))
        return CGSize(width: limit.isFinite && (end || pushed) ? limit : min(widest, limit), height: tall)
    }

    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGFloat? {
        guard guide == .firstTextBaseline else { return nil }
        let all = sizes(bounds.width, subviews)
        guard let row = rows(bounds.width, all).first, let index = row.items.first else { return nil }
        let inside = subviews[index].dimensions(in: ProposedViewSize(all[index]))
        return bounds.minY + (row.height - all[index].height) / 2 + inside[VerticalAlignment.firstTextBaseline]
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let all = sizes(bounds.width, subviews)
        var top = bounds.minY
        for row in rows(bounds.width, all) {
            let spare = max(0, bounds.width - row.width)
            let pushes = row.items.contains { subviews[$0][Pushing.self] }
            var left = bounds.minX + (end && !pushes ? spare : 0)
            for index in row.items {
                let size = all[index]
                subviews[index].place(at: CGPoint(x: left, y: top + (row.height - size.height) / 2), anchor: .topLeading, proposal: ProposedViewSize(size))
                left += size.width + gap + (subviews[index][Pushing.self] ? spare : 0)
            }
            top += row.height + (gapY ?? gap)
        }
    }
}

struct Limit: Layout {
    var min: CGFloat = 0
    var max: CGFloat = .infinity
    var high: CGFloat = .infinity

    private func asked(_ proposal: ProposedViewSize, _ view: LayoutSubview) -> ProposedViewSize {
        let ideal = view.sizeThatFits(.unspecified).width
        let room = Swift.min(proposal.width ?? .infinity, max)
        let wide = Swift.min(Swift.max(ideal, min), room)
        let tall = Swift.min(proposal.height ?? .infinity, high)
        return ProposedViewSize(width: wide, height: tall.isFinite ? tall : nil)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let next = asked(proposal, view)
        let size = view.sizeThatFits(next)
        return CGSize(width: Swift.max(size.width, Swift.min(min, next.width ?? min)), height: size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size))
    }
}

struct Hug: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let whole = view.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        guard let high = proposal.height, high < whole.height else { return whole }
        return CGSize(width: whole.width, height: max(0, high))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size))
    }
}

struct Scroll<Content: View>: View {
    private let fill: Bool
    private let free: Bool
    private let content: Content

    init(fill: Bool = false, free: Bool = false, @ViewBuilder content: () -> Content) {
        self.fill = fill
        self.free = free
        self.content = content()
    }

    var body: some View {
        if fill { list } else { Hug { list } }
    }

    private var list: some View { ScrollView(.vertical) { content.frame(minWidth: 0, maxWidth: .infinity) }.modifier(Resting(free: free)) }
}

struct Resting: ViewModifier {
    var free = false
    @Environment(\.glazed) private var inside

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            quiet(content).scrollDismissesKeyboard(.interactively).scrollEdgeEffectStyle(.soft, for: .all).scrollEdgeEffectHidden(inside, for: .all)
        } else {
            quiet(content).scrollDismissesKeyboard(.immediately)
        }
    }

    @ViewBuilder private func quiet(_ content: Content) -> some View {
        if #available(iOS 16.4, *) { content.scrollBounceBehavior(free ? .always : .basedOnSize) } else { content }
    }
}

struct Side<Content: View>: View {
    private let from: UnitPoint?
    private let content: Content
    init(from: UnitPoint? = nil, @ViewBuilder content: () -> Content) {
        self.from = from
        self.content = content()
    }

    var body: some View {
        HugWide { ScrollView(.horizontal, showsIndicators: false) { content }.modifier(Resting()).modifier(Leaning(from: from)) }
    }
}

private struct Leaning: ViewModifier {
    let from: UnitPoint?

    func body(content: Content) -> some View {
        if #available(iOS 17.0, *) { content.defaultScrollAnchor(from) } else { content }
    }
}

struct HugWide: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let whole = view.sizeThatFits(.unspecified)
        guard let wide = proposal.width, wide < whole.width else { return whole }
        return CGSize(width: max(0, wide), height: whole.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size))
    }
}

struct Spread: Layout {
    let least: CGFloat

    private func wide(_ view: LayoutSubview) -> CGFloat { max(least, view.sizeThatFits(.unspecified).width) }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let view = subviews.first else { return .zero }
        let wide = wide(view)
        return CGSize(width: wide, height: view.sizeThatFits(ProposedViewSize(width: wide, height: nil)).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}

struct Corners: Shape {
    var topLeft: CGFloat = 0
    var topRight: CGFloat = 0
    var bottomRight: CGFloat = 0
    var bottomLeft: CGFloat = 0

    init(_ topLeft: CGFloat, _ topRight: CGFloat, _ bottomRight: CGFloat, _ bottomLeft: CGFloat) {
        self.topLeft = topLeft
        self.topRight = topRight
        self.bottomRight = bottomRight
        self.bottomLeft = bottomLeft
    }

    func path(in rect: CGRect) -> Path {
        let most = min(rect.width, rect.height) / 2
        let a = min(topLeft, most), b = min(topRight, most), c = min(bottomRight, most), d = min(bottomLeft, most)
        var path = Path()
        path.move(to: CGPoint(x: rect.minX + a, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX - b, y: rect.minY))
        path.addArc(center: CGPoint(x: rect.maxX - b, y: rect.minY + b), radius: b, startAngle: .degrees(-90), endAngle: .degrees(0), clockwise: false)
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - c))
        path.addArc(center: CGPoint(x: rect.maxX - c, y: rect.maxY - c), radius: c, startAngle: .degrees(0), endAngle: .degrees(90), clockwise: false)
        path.addLine(to: CGPoint(x: rect.minX + d, y: rect.maxY))
        path.addArc(center: CGPoint(x: rect.minX + d, y: rect.maxY - d), radius: d, startAngle: .degrees(90), endAngle: .degrees(180), clockwise: false)
        path.addLine(to: CGPoint(x: rect.minX, y: rect.minY + a))
        path.addArc(center: CGPoint(x: rect.minX + a, y: rect.minY + a), radius: a, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        path.closeSubpath()
        return path
    }
}

struct NavLink: View {
    private let label: String
    private let icon: String
    private let on: Bool
    private let count: Int
    private let tag: String
    private let hold: ((CGRect) -> Void)?
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ label: String, _ icon: String = "", _ on: Bool = false, count: Int = 0, tag: String? = nil, hold: ((CGRect) -> Void)? = nil, run: @escaping () -> Void) {
        self.label = label
        self.icon = icon
        self.on = on
        self.count = count
        self.tag = tag ?? label
        self.hold = hold
        self.run = run
    }

    var body: some View {
        let _ = look
        let color = on ? C.accentText : C.foreground
        HStack(spacing: s(2)) {
            if !icon.isEmpty { Icon(icon, size: u(14), tint: color) }
            Txt(label, color: color, lines: 1).wide()
            Count(count)
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(2))
        .press(tag, label: count > 0 ? "\(label) \(count)" : label, base: on ? C.accent : .clear, active: C.sidebarAccent, corner: Round.md, on: on, hold: hold, run: run)
    }
}

func measure(_ text: String, _ size: CGFloat, bold: Bool = false, mono: Bool = false) -> CGFloat {
    let font = Look.face(letters(size), bold: bold, mono: mono)
    return ceil((text as NSString).size(withAttributes: [.font: font]).width) + 1
}

@MainActor func dismissKeyboard() {
    Presses.dismissals += 1
    InputKeeper.atOnce = true
    defer { InputKeeper.atOnce = false }
    for scene in UIApplication.shared.connectedScenes {
        guard let scene = scene as? UIWindowScene else { continue }
        for window in scene.windows { window.endEditing(true) }
    }
}

struct Evenly: Layout {
    var gap: CGFloat
    var most = 4

    private func measured(_ width: CGFloat, _ tiles: Subviews) -> (across: Int, cell: CGFloat, heights: [CGFloat]) {
        let widest = tiles.map { $0.sizeThatFits(.unspecified).width }.max() ?? 1
        let across = max(1, min(most, Int(width / max(1, widest))))
        let cell = width / CGFloat(across)
        let heights = stride(from: 0, to: tiles.count, by: across).map { start in
            tiles[start..<min(start + across, tiles.count)].map { $0.sizeThatFits(ProposedViewSize(width: cell, height: nil)).height }.max() ?? 0
        }
        return (across, cell, heights)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 0
        let heights = measured(width, subviews).heights
        return CGSize(width: width, height: heights.reduce(0, +) + gap * CGFloat(max(0, heights.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let (across, cell, heights) = measured(bounds.width, subviews)
        var y = bounds.minY
        for (line, high) in heights.enumerated() {
            for column in 0..<across where line * across + column < subviews.count {
                subviews[line * across + column].place(at: CGPoint(x: bounds.minX + cell * (CGFloat(column) + 0.5), y: y), anchor: .top, proposal: ProposedViewSize(width: cell, height: nil))
            }
            y += high + gap
        }
    }
}

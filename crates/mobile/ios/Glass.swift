import SwiftUI
import UIKit

private struct GlazedKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var glazed: Bool {
        get { self[GlazedKey.self] }
        set { self[GlazedKey.self] = newValue }
    }
}

private struct FloorKey: EnvironmentKey { static let defaultValue: Double = 0 }

extension EnvironmentValues {
    var floor: Double {
        get { self[FloorKey.self] }
        set { self[FloorKey.self] = newValue }
    }
}

private struct AppearedKey: EnvironmentKey { static let defaultValue = true }

extension EnvironmentValues {
    var appeared: Bool {
        get { self[AppearedKey.self] }
        set { self[AppearedKey.self] = newValue }
    }
}

private struct SettledKey: EnvironmentKey { static let defaultValue = true }

extension EnvironmentValues {
    var settled: Bool {
        get { self[SettledKey.self] }
        set { self[SettledKey.self] = newValue }
    }
}

func faded(_ shown: Bool, _ settled: Bool) -> Double { !shown ? 0.02 : settled ? 1 : 0.999 }

struct Overhead: PreferenceKey {
    static let defaultValue: Bool? = nil

    static func reduce(value: inout Bool?, nextValue: () -> Bool?) { value = value ?? nextValue() }
}

struct Ground: PreferenceKey {
    static let busy = 0.62
    static let defaultValue: Double = 0

    static func reduce(value: inout Double, nextValue: () -> Double) { value = max(value, nextValue()) }
}

enum Thick {
    case card, menu, sheet

    var veil: Double {
        if Look.casts && !C.deep { return self == .card ? 0.45 : 0.55 }
        let chosen = Look.scene.isEmpty ? 0.6 : 1 - Look.data.num("clear", 40) / 100
        switch self {
        case .card: return 0.2 * chosen
        case .menu: return 0.36 * chosen
        case .sheet: return 0.42 * chosen
        }
    }
}

func onScreen(_ top: CGFloat, _ height: CGFloat, _ screen: CGFloat, spare: CGFloat = 60, step: CGFloat = 120) -> (top: CGFloat, height: CGFloat) {
    let start = min(height, max(0, ((-top - spare) / step).rounded(.down) * step))
    let end = min(height, max(start, ((screen + spare - top) / step).rounded(.up) * step))
    return (start, end - start)
}

private struct Film: View {
    let corner: CGFloat
    let tint: Color?
    let thick: Thick
    let inside: Bool
    @Environment(\.floor) private var floor
    @Environment(\.appeared) private var appeared
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        let veil = C.veil.opacity(max(thick.veil, floor))
        if Look.solid {
            shape.fill(C.veil).overlay(shape.fill(tint ?? .clear))
        } else if inside {
            shape.fill(tint ?? C.inner)
        } else if #available(iOS 26.0, *) {
            shape.fill(tint == nil ? veil : .clear)
                .opacity(appeared ? 1 : 0)
                .glassEffect(!appeared ? .identity : tint.map { .regular.tint($0) } ?? .regular, in: shape)
        } else {
            shape.fill(tint ?? veil).background(.ultraThinMaterial, in: shape)
        }
    }
}

struct Frost: View {
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shape = RoundedRectangle(cornerRadius: Round.menu, style: .continuous)
        let veil = C.veil.opacity(Ground.busy)
        Group {
            if Look.solid {
                shape.fill(C.veil)
            } else if #available(iOS 26.0, *) {
                shape.fill(veil).glassEffect(.regular, in: shape)
            } else {
                shape.fill(veil).background(.ultraThinMaterial, in: shape)
            }
        }
        .overlay(shape.strokeBorder(C.border, lineWidth: 1))
        .allowsHitTesting(false)
    }
}

private struct Rim: View {
    let corner: CGFloat
    let line: Color?
    let tinted: Bool
    let inside: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        ZStack {
            if let line { shape.strokeBorder(line, lineWidth: 1) }
            else if Look.solid || (inside && !C.deep) || (real && !tinted && Look.scene.isEmpty) { shape.strokeBorder(C.border, lineWidth: 1) }
            else if inside || !real { shape.strokeBorder(LinearGradient(colors: C.rim, startPoint: .topLeading, endPoint: .bottomTrailing), lineWidth: 1) }
        }
        .allowsHitTesting(false)
    }

    private var real: Bool {
        if #available(iOS 26.0, *) { return true }
        return false
    }
}

private struct Trimmed: ViewModifier {
    let corner: CGFloat
    let scrolls: Bool

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        if scrolls { content.mask(shape) } else { content.clipShape(shape) }
    }
}

private struct Cast: View {
    let corner: CGFloat
    @Environment(\.look) private var look

    @Environment(\.displayScale) private var scale

    var body: some View {
        let _ = look
        GeometryReader { room in
            if room.size.width >= 1, room.size.height >= 1 {
                let shade = Shade(room.size, corner, C.deep, scale)
                if let picture = shade.picture.cgImage {
                    Image(decorative: picture, scale: scale).resizable(capInsets: shade.caps)
                        .frame(width: room.size.width + 2 * Shade.reach, height: room.size.height + 2 * Shade.reach)
                        .offset(x: -Shade.reach, y: -Shade.reach)
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

@MainActor struct Shade {
    static let reach: CGFloat = 36
    private static var made: [String: UIImage] = [:]

    let box: CGSize
    let corner: CGFloat
    let deep: Bool
    let scale: CGFloat

    init(_ size: CGSize, _ corner: CGFloat, _ deep: Bool, _ scale: CGFloat) {
        let most = (corner * 3.2).rounded(.up) + 2
        func side(_ length: CGFloat) -> CGFloat { min(most, max(1, (length * 2).rounded() / 2)) }
        box = CGSize(width: side(size.width), height: side(size.height))
        self.corner = corner
        self.deep = deep
        self.scale = scale
    }

    var caps: EdgeInsets {
        let (across, down) = (Shade.reach + (box.width - 1) / 2, Shade.reach + (box.height - 1) / 2)
        return EdgeInsets(top: down, leading: across, bottom: down, trailing: across)
    }

    var picture: UIImage {
        let key = "\(box.width).\(box.height).\(corner).\(deep).\(scale)"
        if let kept = Shade.made[key] { return kept }
        let next = drawn
        Shade.made[key] = next
        return next
    }

    private var drawn: UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = false
        let area = CGRect(x: Shade.reach, y: Shade.reach, width: box.width, height: box.height)
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous).path(in: area).cgPath
        return UIGraphicsImageRenderer(size: CGSize(width: box.width + 2 * Shade.reach, height: box.height + 2 * Shade.reach), format: format).image { page in
            let context = page.cgContext
            context.saveGState()
            context.setShadow(offset: CGSize(width: 0, height: 6), blur: 20, color: UIColor(Look.shade).cgColor)
            context.setFillColor(UIColor.black.cgColor)
            context.addPath(shape)
            context.fillPath()
            context.restoreGState()
            context.setBlendMode(.clear)
            context.addPath(shape)
            context.fillPath()
        }
    }
}

private struct Paned: ViewModifier {
    let corner: CGFloat
    let tint: Color?
    let line: Color?
    let thick: Thick
    let long: Bool
    let scrolls: Bool
    @Environment(\.glazed) private var inside
    @Environment(\.appeared) private var appeared
    @Environment(\.settled) private var settled
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        let _ = look
        content
            .environment(\.glazed, true)
            .environment(\.appeared, true)
            .modifier(Trimmed(corner: corner, scrolls: scrolls))
            .overlay(Rim(corner: corner, line: line, tinted: tint != nil, inside: inside))
            .opacity(faded(appeared, settled))
            .background(under)
    }

    private var under: some View {
        ZStack {
            if long && !inside && !Look.solid {
                GeometryReader { room in
                    if room.size.height > Look.tall { passing(room.size) } else { surface }
                }
            } else { surface }
        }
        .allowsHitTesting(false)
    }

    private func passing(_ size: CGSize) -> some View {
        GeometryReader { room in
            let part = onScreen(room.frame(in: .global).minY, size.height, Look.tall)
            if part.height > 1 { surface.frame(width: size.width, height: part.height).offset(y: part.top) }
        }
    }

    private var surface: some View {
        #if NAVIGATION_TEST
        let _ = Drawn.count("surface")
        let _ = Drawn.count("surface corner \(Int(corner)) \(thick) long \(long)")
        #endif
        return Film(corner: corner, tint: tint, thick: thick, inside: inside)
            .background { if appeared && !inside && Look.casts { Cast(corner: corner) } }
    }
}

extension View {
    func pane(_ corner: CGFloat = Round.pane, tint: Color? = nil, line: Color? = nil, thick: Thick = .card, long: Bool = false, scrolls: Bool = false, inset: Bool = true) -> some View {
        padding(inset ? 1 : 0).modifier(Paned(corner: corner, tint: tint, line: line, thick: thick, long: long, scrolls: scrolls))
    }
}

extension View {
    @ViewBuilder func fades(_ shown: Bool, settled: Bool = true) -> some View {
        if #available(iOS 26.0, *), !Look.solid { environment(\.appeared, shown).environment(\.settled, settled) } else { opacity(faded(shown, settled)) }
    }
}

private struct Emerge: ViewModifier {
    let shown: Bool

    func body(content: Content) -> some View { content.fades(shown) }
}

extension AnyTransition {
    static var emerge: AnyTransition { .modifier(active: Emerge(shown: false), identity: Emerge(shown: true)) }
}

private struct Fade: View {
    let top: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        LinearGradient(
            colors: [C.background.opacity(0.9), C.background.opacity(0.5), C.background.opacity(0)], startPoint: top ? .top : .bottom, endPoint: top ? .bottom : .top
        )
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}

extension View {
    @ViewBuilder func bar<Bar: View>(_ edge: VerticalEdge, @ViewBuilder _ content: () -> Bar) -> some View {
        if #available(iOS 26.0, *) { safeAreaBar(edge: edge, spacing: 0) { content() } } else {
            safeAreaInset(edge: edge, spacing: 0) { content().background(Fade(top: edge == .top)) }
        }
    }

    @ViewBuilder func afloat<Bar: View>(@ViewBuilder _ content: () -> Bar) -> some View {
        if #available(iOS 26.0, *) { bar(.bottom, content) } else { modifier(Overlaid(bar: content())) }
    }
}

private struct Overlaid<Bar: View>: ViewModifier {
    let bar: Bar
    @State private var high: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .bottom, spacing: 0) { Color.clear.frame(height: high).allowsHitTesting(false) }
            .overlay(alignment: .bottom) {
                bar.background(Fade(top: false)).background(GeometryReader { room in
                    Color.clear.onAppear { high = room.size.height }.onChange(of: room.size.height) { high = $0 }
                })
            }
    }
}

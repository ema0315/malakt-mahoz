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

struct Ground: PreferenceKey {
    static let busy = 0.62
    static let defaultValue: Double = 0

    static func reduce(value: inout Double, nextValue: () -> Double) { value = max(value, nextValue()) }
}

enum Thick {
    case card, menu, sheet

    var veil: Double {
        let chosen = Look.scene.isEmpty ? 0.6 : 1 - Look.data.num("clear", 40) / 100
        switch self {
        case .card: return 0.2 * chosen
        case .menu: return 0.36 * chosen
        case .sheet: return 0.42 * chosen
        }
    }
}

func onScreen(_ top: CGFloat, _ height: CGFloat, _ screen: CGFloat, spare: CGFloat = 60) -> (top: CGFloat, height: CGFloat) {
    let start = min(height, max(0, -top - spare))
    let end = min(height, max(start, screen + spare - top))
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

private struct Rim: View {
    let corner: CGFloat
    let line: Color?
    let inside: Bool
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        ZStack {
            if let line { shape.strokeBorder(line, lineWidth: 1) }
            else if Look.solid || (inside && !C.deep) { shape.strokeBorder(C.border, lineWidth: 1) }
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

private struct Paned: ViewModifier {
    let corner: CGFloat
    let tint: Color?
    let line: Color?
    let thick: Thick
    let long: Bool
    let scrolls: Bool
    @Environment(\.glazed) private var inside
    @Environment(\.appeared) private var appeared
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        let _ = look
        content
            .environment(\.glazed, true)
            .environment(\.appeared, true)
            .modifier(Trimmed(corner: corner, scrolls: scrolls))
            .overlay(Rim(corner: corner, line: line, inside: inside))
            .opacity(appeared ? 1 : 0)
            .background(under)
    }

    private var under: some View {
        ZStack {
            if long && !inside && !Look.solid {
                GeometryReader { room in
                    let part = onScreen(room.frame(in: .global).minY, room.size.height, Look.tall)
                    if part.height > 1 { surface.frame(width: room.size.width, height: part.height).offset(y: part.top) }
                }
            } else { surface }
        }
        .allowsHitTesting(false)
    }

    private var surface: some View { Film(corner: corner, tint: tint, thick: thick, inside: inside) }
}

extension View {
    func pane(_ corner: CGFloat = Round.pane, tint: Color? = nil, line: Color? = nil, thick: Thick = .card, long: Bool = false, scrolls: Bool = false, inset: Bool = true) -> some View {
        padding(inset ? 1 : 0).modifier(Paned(corner: corner, tint: tint, line: line, thick: thick, long: long, scrolls: scrolls))
    }
}

extension View {
    @ViewBuilder func fades(_ shown: Bool) -> some View {
        if #available(iOS 26.0, *), !Look.solid { environment(\.appeared, shown) } else { opacity(shown ? 1 : 0) }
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
}

struct Glow: View {
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let spots: [(UnitPoint, CGFloat)] = [
            (UnitPoint(x: 0.1, y: 0.13), 0.78), (UnitPoint(x: 1, y: 0.36), 0.92), (UnitPoint(x: 0.03, y: 0.66), 0.9), (UnitPoint(x: 0.93, y: 0.92), 0.96),
        ]
        GeometryReader { room in
            ZStack {
                ForEach(Array(spots.indices), id: \.self) { at in
                    let color = C.glow[at]
                    RadialGradient(colors: [color, color.opacity(0)], center: spots[at].0, startRadius: 0, endRadius: room.size.width * spots[at].1)
                }
            }
        }
        .allowsHitTesting(false)
    }
}

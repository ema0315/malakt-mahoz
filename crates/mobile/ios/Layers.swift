import SwiftUI
import UIKit

@MainActor class Layer: ObservableObject, Identifiable {
    nonisolated let id = UUID()
    @Published var shown = false
    @Published var leaving = false
    var scrim: Bool { false }
}

final class MenuLayer: Layer {
    let at: CGRect
    let over: Bool
    let content: (MenuLayer) -> AnyView

    init(_ at: CGRect, _ over: Bool, _ content: @escaping (MenuLayer) -> AnyView) {
        self.at = at
        self.over = over
        self.content = content
    }
}

final class DialogLayer: Layer {
    let title: String
    let width: CGFloat
    let tall: Bool
    let bare: Bool
    let leave: () -> Bool
    let content: (DialogLayer) -> AnyView
    override var scrim: Bool { true }

    init(_ title: String, _ width: CGFloat, _ tall: Bool, _ bare: Bool, _ leave: @escaping () -> Bool, _ content: @escaping (DialogLayer) -> AnyView) {
        self.title = title
        self.width = width
        self.tall = tall
        self.bare = bare
        self.leave = leave
        self.content = content
    }
}

final class DrawerLayer: Layer {
    let width: CGFloat
    let content: (DrawerLayer) -> AnyView
    override var scrim: Bool { true }

    init(_ width: CGFloat, _ content: @escaping (DrawerLayer) -> AnyView) {
        self.width = width
        self.content = content
    }
}

struct Notice: Identifiable {
    let id = UUID()
    let text: String
    let danger: Bool
    let undo: (() -> Void)?
}

struct Tip: Identifiable {
    let id = UUID()
    let text: String
    let at: CGRect
}

struct Choice {
    var label = ""
    var icon = ""
    var checked: Bool? = nil
    var kind = ""
    var tint: Color? = nil
    var face: Record? = nil
    var danger = false
    var menu: [Choice]? = nil
    var run: () -> Void = {}

    init(
        _ label: String = "", _ icon: String = "", _ checked: Bool? = nil, kind: String = "", tint: Color? = nil, face: Record? = nil,
        danger: Bool = false, menu: [Choice]? = nil, run: @escaping () -> Void = {}
    ) {
        self.label = label
        self.icon = icon
        self.checked = checked
        self.kind = kind
        self.tint = tint
        self.face = face
        self.danger = danger
        self.menu = menu
        self.run = run
    }

    static var line: Choice { Choice(kind: "line") }
}

@MainActor final class Layers: ObservableObject {
    @Published private(set) var stack: [Layer] = []
    @Published private(set) var notice: Notice?
    @Published private(set) var tip: Tip?
    private var clock: Task<Void, Never>?
    private var hint: Task<Void, Never>?

    var quiet: Bool { stack.allSatisfy(\.leaving) }

    private func open(_ layer: Layer) {
        tip = nil
        if !(layer is MenuLayer) { dismissKeyboard() }
        stack.append(layer)
    }

    @discardableResult
    func popup<V: View>(_ at: CGRect, over: Bool = false, @ViewBuilder content: @escaping (MenuLayer) -> V) -> MenuLayer {
        let layer = MenuLayer(at, over) { AnyView(content($0)) }
        open(layer)
        return layer
    }

    func menu(_ at: CGRect, _ items: [Choice]) {
        if !items.isEmpty { popup(at) { _ in Choices(items: items) } }
    }

    @discardableResult
    func dialog<V: View>(
        _ title: String, width: CGFloat = 460, tall: Bool = false, bare: Bool = false, leave: @escaping () -> Bool = { true },
        @ViewBuilder content: @escaping (DialogLayer) -> V
    ) -> DialogLayer {
        let layer = DialogLayer(title, width, tall, bare, leave) { layer in
            AnyView(VStack(alignment: .leading, spacing: s(3)) { content(layer) })
        }
        open(layer)
        return layer
    }

    @discardableResult
    func drawer<V: View>(_ width: CGFloat, @ViewBuilder content: @escaping (DrawerLayer) -> V) -> DrawerLayer {
        let layer = DrawerLayer(width) { AnyView(content($0)) }
        open(layer)
        return layer
    }

    func close(_ layer: Layer) {
        guard !layer.leaving else { return }
        let time = layer is MenuLayer ? 0.09 : 0.15
        if !(layer is MenuLayer) { dismissKeyboard() }
        layer.leaving = true
        withAnimation(quint(time)) { layer.shown = false }
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64((Look.still ? 0 : time) * 1_000_000_000))
            self?.stack.removeAll { $0 === layer }
        }
    }

    func closeMenus() {
        for layer in stack where layer is MenuLayer { close(layer) }
    }

    func clear() {
        for layer in stack { close(layer) }
    }

    @discardableResult
    func back() -> Bool {
        guard let top = stack.last(where: { !$0.leaving }) else { return false }
        leave(top)
        return true
    }

    func leave(_ layer: Layer) {
        if let dialog = layer as? DialogLayer, !dialog.leave() { return }
        close(layer)
    }

    func say(_ text: String, danger: Bool = false, undo: (() -> Void)? = nil) {
        guard !text.isEmpty else { return }
        clock?.cancel()
        withAnimation(quint(0.16)) { notice = Notice(text: text, danger: danger, undo: undo) }
        UIAccessibility.post(notification: .announcement, argument: text)
        let time: UInt64 = danger || undo != nil ? 6_000 : 2_600
        clock = Task { [weak self] in
            try? await Task.sleep(nanoseconds: time * 1_000_000)
            if !Task.isCancelled { self?.hush() }
        }
    }

    func hush() {
        clock?.cancel()
        withAnimation(quint(0.12)) { notice = nil }
    }

    func tip(_ text: String, _ at: CGRect) {
        guard !text.isEmpty else { return }
        hint?.cancel()
        tip = Tip(text: text, at: at)
        hint = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 1_600_000_000)
            if !Task.isCancelled { self?.tip = nil }
        }
    }

    func confirm(_ title: String, _ body: String, _ action: String, danger: Bool = true, run: @escaping () -> Void) {
        dialog(title) { layer in
            if !body.isEmpty { Quiet(body, size: Size.SM) }
            Foot {
                Btn("キャンセル") { self.close(layer) }
                Btn(action, fill: danger ? .danger : .primary, tag: "confirm") {
                    self.close(layer)
                    run()
                }
            }
        }
    }
}

private struct LayersKey: EnvironmentKey { static let defaultValue: Layers? = nil }

extension EnvironmentValues {
    var layers: Layers? {
        get { self[LayersKey.self] }
        set { self[LayersKey.self] = newValue }
    }
}

struct Foot<Content: View>: View {
    private let content: Content
    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        Wrap(gap: s(2), end: true) { content }.frame(maxWidth: .infinity, alignment: .trailing)
    }
}

struct Host<Content: View>: View {
    @ObservedObject var layers: Layers
    let content: Content

    init(_ layers: Layers, @ViewBuilder content: () -> Content) {
        self.layers = layers
        self.content = content()
    }

    var body: some View {
        ZStack {
            content.accessibilityHidden(!layers.quiet)
            ForEach(layers.stack) { layer in Show(layer: layer, layers: layers) }
            if let tip = layers.tip { TipBubble(tip: tip).id(tip.id) }
            if let notice = layers.notice { Toast(notice: notice, layers: layers).transition(rising) }
        }
        .environment(\.layers, layers)
    }

    private var rising: AnyTransition { Look.still ? .opacity : .opacity.combined(with: .offset(y: 8)) }
}

private struct Show: View {
    @ObservedObject var layer: Layer
    let layers: Layers

    var body: some View {
        ZStack {
            if layer.scrim { C.overlay.opacity(layer.shown ? 1 : 0).ignoresSafeArea() }
            Touch(tag: "scrim") { _ in
                if !(layer is MenuLayer) { dismissKeyboard() }
                layers.leave(layer)
            }
            .ignoresSafeArea()
            .accessibilityHidden(true)
            inside
        }
        .onAppear { withAnimation(quint(layer is MenuLayer ? 0.14 : 0.2)) { layer.shown = true } }
    }

    @ViewBuilder private var inside: some View {
        if let menu = layer as? MenuLayer {
            Hang(at: menu.at, over: menu.over) { menu.content(menu) }
                .opacity(menu.shown ? 1 : 0)
                .offset(y: menu.shown || Look.still ? 0 : -4)
        } else if let dialog = layer as? DialogLayer {
            Sheetlike(layer: dialog, layers: layers)
        } else if let drawer = layer as? DrawerLayer {
            Drawer(layer: drawer)
        }
    }
}

private struct Drawer: View {
    @ObservedObject var layer: DrawerLayer
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: 0) {
            layer.content(layer)
                .frame(width: layer.width)
                .frame(maxHeight: .infinity, alignment: .top)
                .background(Touch { _ in })
                .background(C.background.ignoresSafeArea())
                .accessibilityAddTraits(.isModal)
            Spacer(minLength: 0)
        }
        .offset(x: layer.shown ? 0 : -(layer.width + 60))
    }
}

private struct Sheetlike: View {
    @ObservedObject var layer: DialogLayer
    let layers: Layers
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        GeometryReader { room in
            let most = room.size.height * 0.9
            let wide = min(layer.width, room.size.width * 0.94)
            card(wide, most)
                .frame(width: room.size.width, height: room.size.height)
                .opacity(layer.shown ? 1 : 0)
                .offset(y: layer.shown || Look.still ? 0 : 12)
        }
    }

    private func card(_ wide: CGFloat, _ most: CGFloat) -> some View {
        let corner = Look.floating ? 20 : Round.lg
        return Limit(high: most) {
            VStack(alignment: .leading, spacing: s(3)) {
                head
                if layer.bare { layer.content(layer).frame(maxHeight: layer.tall ? .infinity : nil, alignment: .top) } else {
                    Scroll(fill: layer.tall) { layer.content(layer).wide().padding(.horizontal, s(4)) }
                }
            }
            .padding(.vertical, s(4))
            .frame(width: wide)
            .frame(height: layer.tall ? most : nil, alignment: .top)
            .background(Touch { _ in dismissKeyboard() })
            .panel(C.background, C.border, corner)
            .rise(.high, corner)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
        }
    }

    private var head: some View {
        HStack(spacing: s(2)) {
            Txt(layer.title, size: Size.LG, lines: 1).wide().accessibilityAddTraits(.isHeader).accessibilityIdentifier("dialog-title")
            Btn(icon: "x", fill: .ghost, size: .s, tip: "閉じる", tag: "dialog-close") { layers.leave(layer) }
        }
        .padding(.horizontal, s(4))
    }
}

struct Hang<Content: View>: View {
    let at: CGRect
    private let over: Bool
    private let content: Content

    init(at: CGRect, over: Bool = false, @ViewBuilder content: () -> Content) {
        self.at = at
        self.over = over
        self.content = content()
    }

    var body: some View {
        GeometryReader { room in
            let origin = room.frame(in: .global).origin
            Anchored(at: at.offsetBy(dx: -origin.x, dy: -origin.y), over: over) { content }
                .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
        }
    }
}

struct Anchored: Layout {
    let at: CGRect
    private let edge: CGFloat = 8
    private let gap: CGFloat = 4

    private let over: Bool

    init(at: CGRect, over: Bool = false) {
        self.at = at
        self.over = over
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let wide = bounds.width
        let high = bounds.height
        let below = high - at.maxY - gap - edge
        let above = at.minY - gap - edge
        let most = max(0, over ? high - 2 * edge : min(max(below, above, high / 2), high - 2 * edge))
        for item in subviews {
            let size = item.sizeThatFits(ProposedViewSize(width: max(0, wide - 2 * edge), height: most))
            var left = at.minX + size.width > wide - edge ? at.maxX - size.width : at.minX
            left = min(max(left, edge), max(edge, wide - edge - size.width))
            var top = high - edge - size.height
            if size.height <= below { top = at.maxY + gap } else if size.height <= above { top = at.minY - gap - size.height }
            top = max(top, edge)
            item.place(at: CGPoint(x: bounds.minX + left, y: bounds.minY + top), anchor: .topLeading, proposal: ProposedViewSize(size))
        }
    }
}

struct Popover<Content: View>: View {
    private let width: CGFloat?
    private let most: CGFloat?
    private let pad: CGFloat
    private let corner: CGFloat
    private let content: Content
    @Environment(\.look) private var look

    init(width: CGFloat? = nil, most: CGFloat? = nil, pad: CGFloat = s(1), corner: CGFloat = Round.lg, @ViewBuilder content: () -> Content) {
        self.width = width
        self.most = most
        self.pad = pad
        self.corner = corner
        self.content = content()
    }

    var body: some View {
        let _ = look
        Scroll { VStack(alignment: .leading, spacing: 0) { content }.padding(pad) }
            .frame(width: width)
            .frame(maxWidth: most)
            .background(Touch { _ in })
            .panel(C.popover, C.border, corner)
            .rise(.mid, corner)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
    }
}

struct Choices: View {
    let items: [Choice]
    @Environment(\.layers) private var layers

    private var checks: Bool { items.contains { $0.checked != nil } }
    private var icons: Bool { items.contains { !$0.icon.isEmpty || $0.face != nil } }

    private var width: CGFloat {
        let lead = s(1) * 2 + s(2) * 2 + 2 + (checks ? rem(0.875) + s(2) : 0) + (icons ? rem(1.125) + s(2) : 0)
        let widest = items.map { item -> CGFloat in
            if item.kind == "line" { return 0 }
            if item.kind == "heading" { return measure(item.label, Size.XS) - lead + s(1) * 2 + s(2) * 2 + 2 }
            return measure(item.label, Size.SM) + (item.kind == "main" ? s(3) + s(2) : 0) + (item.menu != nil ? rem(0.75) + s(2) : 0)
        }.max() ?? 0
        return min(max(lead + widest, rem(8)), rem(20))
    }

    var body: some View {
        Popover(width: width, corner: Round.md) {
            ForEach(Array(items.indices), id: \.self) { index in row(items[index]) }
        }
    }

    @ViewBuilder private func row(_ item: Choice) -> some View {
        if item.kind == "line" { Rule().padding(.vertical, 3) }
        else if item.kind == "heading" { Quiet(item.label).padding(.horizontal, s(2)).padding(.vertical, s(1)) }
        else { option(item) }
    }

    private func option(_ item: Choice) -> some View {
        let color = item.danger ? C.danger : C.popoverText
        return HStack(spacing: s(2)) {
            if checks { lead(item, color).frame(width: rem(0.875)) }
            if icons && !led(item) { mark(item, color).frame(width: rem(1.125)) }
            Txt(item.label, color: color, lines: 1).wide()
            if item.kind == "main" { MainStar() }
            if item.menu != nil { Icon("chevron-right", size: rem(0.75), tint: C.mutedText) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: max(rem(1.625), 38))
        .press("menu:\(item.label)", label: item.label, active: C.accent, corner: min(8, Round.md), on: item.checked, at: { rect in
            if let menu = item.menu { layers?.menu(rect, menu) } else {
                layers?.closeMenus()
                item.run()
            }
        })
    }

    private func led(_ item: Choice) -> Bool { checks && item.checked == nil }

    private func lead(_ item: Choice, _ color: Color) -> some View {
        ZStack {
            if item.checked == true { Icon("check", size: rem(0.875), tint: color) }
            else if led(item) && !item.icon.isEmpty { Icon(item.icon, size: rem(0.875), tint: item.tint ?? color) }
        }
    }

    @ViewBuilder private func mark(_ item: Choice, _ color: Color) -> some View {
        if let face = item.face { Speaker(face, rem(1.125)) }
        else if !item.icon.isEmpty { Icon(item.icon, size: rem(1), tint: item.tint ?? color) }
        else { Color.clear.frame(height: 1) }
    }
}

private struct TipBubble: View {
    let tip: Tip
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Hang(at: tip.at) {
            Txt(tip.text, size: Size.XS, color: C.popoverText, lines: 1)
                .padding(.horizontal, s(2)).padding(.vertical, s(1))
                .panel(C.popover, C.border, Round.md)
                .rise(.low, Round.md)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private struct Toast: View {
    let notice: Notice
    let layers: Layers
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let fill = notice.danger ? C.danger : C.primary
        let text = notice.danger ? C.dangerText : C.primaryText
        VStack {
            Spacer(minLength: 0)
            HStack(spacing: s(2)) {
                Txt(notice.text, color: text)
                if let undo = notice.undo {
                    Icon("undo-2", size: rem(1), tint: text).frame(width: s(7), height: s(7))
                        .press("undo", label: "元に戻す", active: text.opacity(0.2), corner: Round.md) {
                            layers.hush()
                            undo()
                        }
                }
            }
            .padding(.horizontal, s(3)).padding(.vertical, s(2))
            .background(Touch(tag: "toast") { _ in layers.hush() })
            .background(fill)
            .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
            .rise(.mid, Round.md)
            .padding(s(4))
        }
        .frame(maxWidth: .infinity)
    }
}

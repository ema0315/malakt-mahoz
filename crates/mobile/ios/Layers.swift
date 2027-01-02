import SwiftUI
import UIKit

@MainActor class Layer: ObservableObject, Identifiable {
    nonisolated let id = UUID()
    @Published var shown = false
    @Published var settled = false
    @Published var leaving = false
    let arrival = Arrival()
    var typed = false
    var from = ""
    @Published var refused = 0
    var scrim: Bool { false }
}

@MainActor final class Arrival {
    private var left = 0
    private var ready: (() -> Void)?

    func begin() { left += 1 }

    func end() {
        left -= 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { self.check() }
    }

    func wait(_ limit: Double, _ run: @escaping () -> Void) {
        ready = run
        check()
        DispatchQueue.main.asyncAfter(deadline: .now() + limit) { self.finish() }
    }

    private func check() { if left == 0 { finish() } }

    private func finish() {
        let run = ready
        ready = nil
        run?()
    }
}

private struct ArrivalKey: EnvironmentKey { static let defaultValue: Arrival? = nil }

extension EnvironmentValues {
    var arrival: Arrival? {
        get { self[ArrivalKey.self] }
        set { self[ArrivalKey.self] = newValue }
    }
}

struct Awaited: ViewModifier {
    let ready: Bool
    @State private var waits = false
    @Environment(\.arrival) private var arrival

    func body(content: Content) -> some View {
        content
            .onAppear {
                guard !waits, !ready, let arrival else { return }
                waits = true
                arrival.begin()
            }
            .onChange(of: ready) { if $0 { arrived() } }
            .onDisappear { arrived() }
    }

    private func arrived() {
        guard waits else { return }
        waits = false
        arrival?.end()
    }
}

enum Corner { case topLeft, topRight, topCenter, bottomLeft, free }

final class MenuLayer: Layer {
    let at: CGRect
    let corner: Corner
    let edge: CGFloat
    let high: CGFloat?
    let content: (MenuLayer) -> AnyView

    init(_ at: CGRect, _ corner: Corner, _ edge: CGFloat, _ high: CGFloat?, _ content: @escaping (MenuLayer) -> AnyView) {
        self.at = at
        self.corner = corner
        self.edge = edge
        self.high = high
        self.content = content
    }
}

final class DialogLayer: Layer {
    @Published var title: String
    let width: CGFloat
    let tall: Bool
    let bare: Bool
    let leave: () -> Bool
    let content: (DialogLayer) -> AnyView
    var sheet = false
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

struct Notice: Identifiable {
    let id = UUID()
    let texts: [String]
    var text: String { texts.last ?? "" }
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
    var off = false
    var whole = false
    var menu: [Choice]? = nil
    var run: () -> Void = {}

    init(
        _ label: String = "", _ icon: String = "", _ checked: Bool? = nil, kind: String = "", tint: Color? = nil, face: Record? = nil,
        danger: Bool = false, off: Bool = false, whole: Bool = false, menu: [Choice]? = nil, run: @escaping () -> Void = {}
    ) {
        self.label = label
        self.icon = icon
        self.checked = checked
        self.kind = kind
        self.tint = tint
        self.face = face
        self.danger = danger
        self.off = off
        self.whole = whole
        self.menu = menu
        self.run = run
    }

    static var line: Choice { Choice(kind: "line") }
}

@MainActor final class Layers: ObservableObject {
    @Published private(set) var stack: [Layer] = []
    @Published private(set) var notice: Notice?
    @Published private(set) var tip: Tip?
    @Published private(set) var keyRows = 0
    private var hint: Task<Void, Never>?
    private var held: [String] = []
    @Published private var kept: Set<ObjectIdentifier> = []

    var quiet: Bool { stack.allSatisfy { $0.leaving || veiled($0) } }

    func top(_ layer: Layer) -> Bool { stack.last { !$0.leaving && !veiled($0) } === layer }

    func veiled(_ layer: Layer) -> Bool { kept.contains(ObjectIdentifier(layer)) }

    func veil() {
        closeMenus()
        held += notice?.texts ?? []
        hush()
        kept = Set(stack.filter { !$0.leaving }.map { ObjectIdentifier($0) })
    }

    func unveil() {
        kept = []
        for text in held { say(text) }
        held = []
    }

    private func open(_ layer: Layer) {
        tip = nil
        if !(layer is MenuLayer) { dismissKeyboard() }
        stack.append(layer)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self, weak layer] in
            guard let layer, !layer.shown, !layer.leaving, self?.stack.contains(where: { $0 === layer }) == true else { return }
            withAnimation(quint(0.2)) { layer.shown = true }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.9) { [weak layer] in layer?.settled = true }
    }

    @discardableResult
    func popup<V: View>(
        _ at: CGRect, _ corner: Corner = .topLeft, edge: CGFloat = 8, high: CGFloat? = .infinity, file: String = #fileID, by: String = #function,
        @ViewBuilder content: @escaping (MenuLayer) -> V
    ) -> MenuLayer {
        let layer = MenuLayer(at, corner, edge, high) { AnyView(content($0)) }
        layer.from = named(file, by)
        open(layer)
        return layer
    }

    func menu(_ at: CGRect, _ items: [Choice], _ corner: Corner = .topLeft, high: CGFloat? = nil, file: String = #fileID, by: String = #function) {
        guard !items.isEmpty else { return }
        popup(at, corner, high: high, file: file, by: by) { _ in Choices(items: items) }
    }

    @discardableResult
    func dialog<V: View>(
        _ title: String, width: CGFloat = 460, tall: Bool = false, bare: Bool = false, leave: @escaping () -> Bool = { true },
        file: String = #fileID, by: String = #function,
        @ViewBuilder content: @escaping (DialogLayer) -> V
    ) -> DialogLayer {
        let layer = DialogLayer(title, width, tall, bare, leave) { layer in
            AnyView(VStack(alignment: .leading, spacing: s(3)) { content(layer) })
        }
        layer.from = named(file, by)
        open(layer)
        return layer
    }

    func sheet<V: View>(fit: Bool = false, file: String = #fileID, by: String = #function, @ViewBuilder content: @escaping (DialogLayer) -> V) {
        let layer = DialogLayer("", .infinity, !fit, true, { true }) { AnyView(content($0)) }
        layer.sheet = true
        layer.from = named(file, by)
        open(layer)
    }

    private func named(_ file: String, _ by: String) -> String {
        let source = (file.split(separator: "/").last ?? "").split(separator: ".").first ?? ""
        return "\(source).\(by.prefix { $0 != "(" })"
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
        held = []
        for layer in stack { close(layer) }
    }

    @discardableResult
    func back() -> Bool {
        guard let top = stack.last(where: { !$0.leaving && !veiled($0) }) else { return false }
        outside(top)
        return true
    }

    func outside(_ layer: Layer) {
        if layer.typed { layer.refused += 1 } else { leave(layer) }
    }

    func leave(_ layer: Layer) {
        if let dialog = layer as? DialogLayer, !dialog.leave() { return }
        close(layer)
    }

    func say(_ text: String) {
        guard !text.isEmpty else { return }
        let texts = (notice?.texts ?? []).filter { $0 != text } + [text]
        withAnimation(quint(0.16)) { notice = Notice(texts: texts) }
        UIAccessibility.post(notification: .announcement, argument: text)
    }

    func unfold() {
        guard let texts = notice?.texts else { return }
        hush()
        dialog(tr("エラー")) { _ in
            ForEach(texts.reversed(), id: \.self) { Txt($0).textSelection(.enabled) }
            Foot { Btn(tr("コピー"), "copy", tag: "fault-copy") { UIPasteboard.general.string = texts.joined(separator: "\n") } }
        }
    }

    func keys(shown: Bool) { keyRows += shown ? 1 : -1 }

    func hush() {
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

    func confirm(
        _ title: String, _ body: String, _ action: String, danger: Bool = true, file: String = #fileID, by: String = #function, run: @escaping () -> Void
    ) {
        dialog(title, file: file, by: by) { layer in
            if !body.isEmpty { Quiet(body, size: Size.SM) }
            Foot {
                Btn(tr("キャンセル")) { self.close(layer) }
                Btn(action, fill: danger ? .danger : .primary, tag: "confirm") {
                    self.close(layer)
                    run()
                }
            }
        }
    }
}

private struct LayersKey: EnvironmentKey { static let defaultValue: Layers? = nil }

private struct LeavingKey: EnvironmentKey { static let defaultValue = false }

private struct FootedKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var leaving: Bool {
        get { self[LeavingKey.self] }
        set { self[LeavingKey.self] = newValue }
    }

    var footed: Bool {
        get { self[FootedKey.self] }
        set { self[FootedKey.self] = newValue }
    }

    var layers: Layers? {
        get { self[LayersKey.self] }
        set { self[LayersKey.self] = newValue }
    }
}

struct Foot<Content: View>: View {
    private let content: Content
    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        Wrap(gap: s(2), end: true) { content }.frame(maxWidth: .infinity, alignment: .trailing).environment(\.footed, true)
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
            ForEach(layers.stack) { layer in
                let veiled = layers.veiled(layer)
                Show(layer: layer, layers: layers).opacity(veiled ? 0 : 1).allowsHitTesting(!veiled).accessibilityHidden(veiled)
            }
            if let tip = layers.tip { TipBubble(tip: tip).id(tip.id) }
            if let notice = layers.notice { Toast(notice: notice, layers: layers).transition(.opacity) }
        }
        .environment(\.layers, layers)
    }

    private var rising: AnyTransition { Look.still ? .opacity : .move(edge: .bottom) }
}

private struct Show: View {
    @ObservedObject var layer: Layer
    let layers: Layers

    var body: some View {
        ZStack {
            if layer.scrim { C.overlay.opacity(layer.shown ? 1 : 0).ignoresSafeArea() }
            Touch(tag: "scrim", enabled: layer.shown, tapOnly: true) { _ in
                if !(layer is MenuLayer) { dismissKeyboard() }
                layers.outside(layer)
            }
            .ignoresSafeArea()
            .accessibilityHidden(true)
            inside.environment(\.arrival, layer.arrival).environment(\.leaving, layer.leaving)
        }
        .allowsHitTesting(!layer.leaving)
        .onAppear {
            DispatchQueue.main.async {
                layer.arrival.wait(0.25) {
                    guard !layer.leaving else { return }
                    withAnimation(quint(layer is MenuLayer ? 0.14 : 0.2)) { layer.shown = true }
                }
            }
        }
    }

    @ViewBuilder private var inside: some View {
        if let menu = layer as? MenuLayer {
            Hang(at: menu.at, corner: menu.corner, edge: menu.edge, high: menu.high) { menu.content(menu) }
                .fades(menu.shown, settled: menu.settled)
                .offset(y: menu.shown || Look.still ? 0 : -4)
        } else if let dialog = layer as? DialogLayer {
            Sheetlike(layer: dialog, layers: layers)
        }
    }
}

private struct Shake: GeometryEffect {
    var times: CGFloat
    var animatableData: CGFloat {
        get { times }
        set { times = newValue }
    }

    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: 10 * sin(times * .pi * 6), y: 0))
    }
}

extension View {
    func holds(_ layer: DialogLayer, _ typed: Bool) -> some View {
        onAppear { layer.typed = typed }.onChange(of: typed) { layer.typed = $0 }
    }
}

private struct Sheetlike: View {
    @ObservedObject var layer: DialogLayer
    let layers: Layers
    @State private var pulled: CGFloat = 0
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if layer.sheet { bottom } else { centred }
    }

    private var bottom: some View {
        GeometryReader { room in
            Limit(high: room.size.height * 0.92) {
                VStack(spacing: s(2)) {
                    Capsule().fill(C.mutedText.opacity(0.5)).frame(width: u(40), height: u(5)).padding(.top, s(2))
                    layer.content(layer).frame(maxHeight: layer.tall ? .infinity : nil, alignment: .top)
                }
                .frame(width: room.size.width - 2)
                .frame(height: layer.tall ? room.size.height * 0.92 - 2 : nil, alignment: .top)
            }
            .background(Touch { _ in dismissKeyboard() })
            .background(Pull(down: true, ready: { _, _ in layers.top(layer) }, start: { _, _ in }, drag: { pulled = max(0, $0) }, release: release))
            .pane(Round.sheet, thick: .sheet)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
            .frame(width: room.size.width, height: room.size.height, alignment: .bottom)
            .fades(layer.shown, settled: layer.settled)
            .offset(y: pulled + (layer.shown || Look.still ? 0 : 48))
        }
    }

    private var centred: some View {
        let _ = look
        return GeometryReader { room in
            let most = room.size.height * 0.9
            let wide = min(layer.width, room.size.width * 0.94)
            card(wide, most)
                .modifier(Shake(times: CGFloat(layer.refused)))
                .animation(Look.still ? nil : .linear(duration: 0.3), value: layer.refused)
                .frame(width: room.size.width, height: room.size.height)
                .fades(layer.shown, settled: layer.settled)
                .offset(y: pulled + (layer.shown || Look.still ? 0 : 12))
        }
    }

    private func release(_ far: CGFloat, _ speed: CGFloat) {
        if Fling.opens(far, speed) { layers.outside(layer) }
        withAnimation(Look.still ? nil : quint(0.2)) { pulled = layer.leaving ? pulled + 160 : 0 }
    }

    private func card(_ wide: CGFloat, _ most: CGFloat) -> some View {
        Limit(high: most) {
            VStack(alignment: .leading, spacing: s(3)) {
                head
                if layer.bare { layer.content(layer).frame(maxHeight: layer.tall ? .infinity : nil, alignment: .top) } else {
                    Scroll(fill: layer.tall) { layer.content(layer).wide().padding(.horizontal, s(4)) }
                }
            }
            .padding(.vertical, s(4))
            .frame(width: wide - 2)
            .frame(height: layer.tall ? most - 2 : nil, alignment: .top)
            .background(Touch { _ in dismissKeyboard() })
            .background(Pull(down: true, ready: { _, _ in layers.top(layer) }, start: { _, _ in }, drag: { pulled = max(0, $0) }, release: release))
            .pane(Round.sheet, thick: .sheet)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
        }
    }

    private var head: some View {
        HStack(spacing: s(2)) {
            Txt(layer.title, size: Size.LG).wide().accessibilityAddTraits(.isHeader).accessibilityIdentifier("dialog-title")
            Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "dialog-close") { layers.leave(layer) }
        }
        .padding(.horizontal, s(4))
    }
}

struct Hang<Content: View>: View {
    let at: CGRect
    private let corner: Corner
    private let edge: CGFloat
    private let high: CGFloat?
    private let content: Content

    init(at: CGRect, corner: Corner = .topLeft, edge: CGFloat = 8, high: CGFloat? = .infinity, @ViewBuilder content: () -> Content) {
        self.at = at
        self.corner = corner
        self.edge = edge
        self.high = high
        self.content = content()
    }

    var body: some View {
        GeometryReader { room in
            let origin = room.frame(in: .global).origin
            let whole = room.size.height + room.safeAreaInsets.top + room.safeAreaInsets.bottom
            Anchored(at: at.offsetBy(dx: -origin.x, dy: -origin.y), corner: corner, edge: edge, most: high ?? min(whole / 2, rem(28.125))) { content }
                .frame(width: room.size.width, height: room.size.height, alignment: .topLeading)
        }
    }
}

struct Anchored: Layout {
    let at: CGRect
    let corner: Corner
    let edge: CGFloat
    let most: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let gap = s(1)
        let wide = bounds.width
        let high = bounds.height
        let room = ProposedViewSize(width: max(0, wide - 2 * edge), height: min(most, max(0, high - 2 * edge)))
        for item in subviews {
            let size = item.sizeThatFits(room)
            let under = at.maxY + gap
            let over = at.minY - gap - size.height
            let above = corner == .bottomLeft || corner == .free && under + size.height > high - edge && over >= edge
            let left = corner == .topRight ? at.maxX - size.width : corner == .topCenter ? at.midX - size.width / 2 : at.minX
            let spot = CGPoint(
                x: min(max(left, edge), max(edge, wide - edge - size.width)),
                y: min(max(above ? over : under, edge), max(edge, high - edge - size.height))
            )
            item.place(at: CGPoint(x: bounds.minX + spot.x, y: bounds.minY + spot.y), anchor: .topLeading, proposal: ProposedViewSize(size))
        }
    }
}

struct Popover<Content: View>: View {
    private let width: CGFloat?
    private let most: CGFloat?
    private let pad: CGFloat
    private let gap: CGFloat
    private let content: Content
    @Environment(\.look) private var look

    init(width: CGFloat? = nil, most: CGFloat? = nil, pad: CGFloat = s(1), gap: CGFloat = 0, @ViewBuilder content: () -> Content) {
        self.width = width
        self.most = most
        self.pad = pad
        self.gap = gap
        self.content = content()
    }

    var body: some View {
        let _ = look
        Scroll { VStack(alignment: .leading, spacing: gap) { content }.padding(pad) }
            .frame(width: width.map { $0 - 2 })
            .frame(maxWidth: most.map { $0 - 2 })
            .background(Touch { _ in })
            .pane(Round.menu, thick: .menu)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
    }
}

struct Choices: View {
    let items: [Choice]
    @Environment(\.layers) private var layers

    private var led: Bool { items.contains { $0.checked == true || !$0.icon.isEmpty } }

    private var width: CGFloat {
        let lead = led ? rem(0.75) + s(1) : 0
        let widest = items.map { item -> CGFloat in
            if item.kind == "line" { return 0 }
            if item.kind == "heading" { return measure(item.label, Size.XS) }
            let inside = (item.whole ? u(248) : measure(item.label, Size.SM)) + (item.face != nil ? u(20) + s(2) : 0) + (item.kind == "main" ? s(3) + s(2) : 0)
            return lead + inside + (item.menu != nil ? rem(0.75) + s(1) : 0)
        }.max() ?? 0
        return min(max(widest + s(1) * 2 + s(2) * 2 + 2, rem(8)), rem(20))
    }

    var body: some View {
        Popover(width: width, gap: s(0.5)) {
            ForEach(Array(items.indices), id: \.self) { index in row(items[index]) }
        }
    }

    @ViewBuilder private func row(_ item: Choice) -> some View {
        if item.kind == "line" { Rectangle().fill(C.border).frame(height: 2).padding(.vertical, s(0.5)).bleed(s(1)).allowsHitTesting(false) }
        else if item.kind == "heading" { Quiet(item.label).padding(.horizontal, s(2)).padding(.vertical, s(1)) }
        else { option(item) }
    }

    private func option(_ item: Choice) -> some View {
        let color = item.off ? C.mutedText : item.danger ? C.danger : C.popoverText
        return HStack(spacing: s(1)) {
            if led { lead(item, color).frame(width: rem(0.75)) }
            HStack(spacing: s(2)) {
                if let face = item.face { Speaker(face, u(20)) }
                Txt(item.label, color: color)
                if item.kind == "main" { MainStar() }
            }
            .wide()
            if item.menu != nil { Icon("chevron-right", size: rem(0.75), tint: C.mutedText) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: rem(1.625))
        .press("menu:\(item.label)", label: item.label, enabled: !item.off, active: C.accent, corner: Round.menu - s(1), on: item.checked, at: { rect in
            if let menu = item.menu { layers?.menu(rect, menu) } else {
                layers?.closeMenus()
                item.run()
            }
        })
    }

    private func lead(_ item: Choice, _ color: Color) -> some View {
        ZStack {
            if !item.icon.isEmpty { Icon(item.icon, size: rem(0.75), tint: item.tint ?? color) }
            else if item.checked == true { Icon("check", size: rem(0.75), tint: color) }
        }
    }
}

private struct TipBubble: View {
    let tip: Tip
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Hang(at: tip.at, corner: .free) {
            Txt(tip.text, size: Size.XS, color: C.popoverText, lines: 1)
                .padding(.horizontal, s(2)).padding(.vertical, s(1))
                .pane(Round.menu, thick: .menu)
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
        VStack {
            HStack(spacing: s(2)) {
                Txt(notice.text, color: C.popoverText, lines: 2)
                if notice.texts.count > 1 { Txt("+\(notice.texts.count - 1)", size: Size.XS, color: C.popoverText) }
                RemoveX(tr("閉じる"), tag: "toast-close") { layers.hush() }
            }
            .padding(.horizontal, s(3)).padding(.vertical, s(2))
            .background(Touch(tag: "toast") { _ in layers.unfold() })
            .pane(Round.menu, thick: .menu)
            .overlay(RoundedRectangle(cornerRadius: Round.menu).stroke(C.danger).allowsHitTesting(false))
            .padding(.horizontal, s(4)).padding(.top, TOUCH + s(4))
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity)
    }
}

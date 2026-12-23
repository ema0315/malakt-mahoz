import SwiftUI
import UIKit

enum Stop: Int, CaseIterable {
    case tasks, bots, sync, more

    var name: String { ["タスク", "bot", "同期", "その他"][rawValue] }
    var icon: String { ["list-todo", "bot", "refresh-cw", "ellipsis"][rawValue] }
    var tag: String { ["dock:tasks", "dock:bots", "dock:sync", "dock:more"][rawValue] }
}

extension Window {
    var stop: Stop {
        if menu { return .more }
        switch place.kind {
        case "home", "list": return .tasks
        case "bot", "chats": return .bots
        default: return task.isEmpty ? .more : .tasks
        }
    }
}

extension Mobile {
    func stop(_ next: Stop, _ window: Window) {
        switch next {
        case .tasks: visit(window, ["home", "list"], Place(), Place("list", "all"))
        case .bots: visit(window, ["bot"], nil, Place("bot", base.text("mainBotId")))
        case .sync: if mirrored { syncSheet(profile) } else { settings("Sync") }
        case .more:
            dismissKeyboard()
            window.menu.toggle()
        }
    }

    private func visit(_ window: Window, _ kinds: [String], _ root: Place?, _ usual: Place) {
        guard kinds.contains(window.place.kind) else { return window.go(window.back.last { kinds.contains($0.kind) } ?? usual) }
        if window.menu || !window.task.isEmpty {
            window.menu = false
            window.task = ""
        } else if let root { window.go(root) }
    }

    func add(_ window: Window) {
        if window.place.kind == "bot" { newBot(window) } else { newTask(window, window.place.kind == "list" ? window.place.id : "all") }
    }
}

struct Dock: View {
    static let height: CGFloat = 62

    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @State private var typing = false
    @Environment(\.look) private var look

    private var shown: Bool { !typing && window.place.kind != "terminal" }
    private var adds: Bool { m.edits && !window.menu && window.task.isEmpty && ["home", "list", "bot"].contains(window.place.kind) }

    var body: some View {
        let _ = look
        HStack(spacing: 10) {
            stops.frame(height: Dock.height)
            if adds {
                let tip = window.place.kind == "bot" ? "bot を追加" : "新しいタスク"
                Icon("plus", size: rem(1.4), tint: C.primaryText).frame(width: Dock.height, height: Dock.height)
                    .press("fab", label: tip, active: C.primaryPressed, corner: Dock.height / 2, hold: { m.layers.tip(tip, $0) }) { m.add(window) }
                    .pane(Dock.height / 2, tint: C.primaryFill, inset: false)
                    .transition(.scale(scale: 0.6).combined(with: .emerge))
            }
        }
        .animation(quint(0.2), value: adds)
        .padding(.horizontal, 21).padding(.top, 8)
        .offset(y: shown ? 0 : 420)
        .frame(height: shown ? Dock.height + 30 - max(10, Look.foot) : 0, alignment: .top)
        .allowsHitTesting(shown)
        .accessibilityHidden(!shown)
        .frame(maxWidth: .infinity)
        .animation(Look.still ? nil : quint(0.2), value: window.place.kind == "terminal")
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { type(true, $0) }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { type(false, $0) }
        .onChange(of: window.place) { _ in settle(0.4) }
        .onChange(of: window.task) { _ in settle(0.4) }
    }

    private func type(_ on: Bool, _ note: Notification) {
        let time = note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        withAnimation(Look.still ? nil : .easeOut(duration: time)) { typing = on }
        if on { settle(time + 0.4) }
    }

    private func settle(_ after: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + after) {
            guard typing, UIResponder.writing == nil else { return }
            withAnimation(Look.still ? nil : .easeOut(duration: 0.25)) { typing = false }
        }
    }

    @ViewBuilder private var stops: some View {
        if #available(iOS 26.0, *) { SystemStops(on: window.stop, tint: C.primary, now: { window.stop }) { m.stop($0, window) } }
        else { DrawnStops(on: window.stop) { m.stop($0, window) }.pane(Dock.height / 2, thick: .menu, inset: false) }
    }
}

private struct DrawnStops: View {
    let on: Stop
    let run: (Stop) -> Void
    @Namespace private var space
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: 0) {
            ForEach(Stop.allCases, id: \.self) { stop in
                let color = stop == on ? C.primary : C.foreground
                VStack(spacing: 2) {
                    Icon(stop.icon, size: 22, tint: color)
                    Txt(stop.name, size: 0.65, color: color, bold: true, lines: 1, leading: 1.1)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .press(stop.tag, label: stop.name, active: .clear, on: stop == on) { run(stop) }
                .background { if stop == on { Capsule().fill(C.accent).matchedGeometryEffect(id: "on", in: space) } }
            }
        }
        .padding(4)
        .animation(Look.still ? nil : .spring(response: 0.35, dampingFraction: 0.75), value: on)
    }
}

@available(iOS 26.0, *)
private final class StopBar: UITabBar {
    override var safeAreaInsets: UIEdgeInsets { .zero }
}

@available(iOS 26.0, *)
final class StopSlot: UIView {
    let bar: UITabBar = StopBar()

    var plate: CGRect {
        let wide = bar.subviews.map(\.frame).filter { $0.width < bar.bounds.width && $0.height > 30 }
        return (wide.max { $0.width < $1.width } ?? bar.bounds).offsetBy(dx: bar.frame.minX, dy: bar.frame.minY)
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(bar)
    }

    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0 else { return }
        bar.frame = bounds
        bar.layoutIfNeeded()
        let inner = plate
        bar.frame = CGRect(x: -inner.minX, y: -inner.minY, width: 2 * bounds.width - inner.width, height: 2 * bounds.height - inner.height)
        bar.layoutIfNeeded()
    }
}

@available(iOS 26.0, *)
private struct SystemStops: UIViewRepresentable {
    let on: Stop
    let tint: Color
    let now: () -> Stop
    let run: (Stop) -> Void

    final class Keeper: NSObject, UITabBarDelegate {
        var on = Stop.tasks
        var run: (Stop) -> Void = { _ in }
        var now: () -> Stop = { .tasks }

        func tabBar(_ bar: UITabBar, didSelect item: UITabBarItem) {
            guard let next = Stop(rawValue: item.tag) else { return }
            run(next)
            on = now()
            if on != next { DispatchQueue.main.async { [weak self] in self?.settle(bar) } }
        }

        func settle(_ bar: UITabBar) {
            let item = bar.items?.first { $0.tag == on.rawValue }
            if bar.selectedItem !== item { bar.selectedItem = item }
        }
    }

    func makeCoordinator() -> Keeper { Keeper() }

    func makeUIView(context: Context) -> StopSlot {
        let slot = StopSlot()
        let bar = slot.bar
        bar.items = Stop.allCases.map { stop in
            let item = UITabBarItem(title: stop.name, image: Art.picture(stop.icon, 24), tag: stop.rawValue)
            item.accessibilityIdentifier = stop.tag
            return item
        }
        bar.delegate = context.coordinator
        bar.accessibilityIdentifier = "dock"
        return slot
    }

    func updateUIView(_ slot: StopSlot, context: Context) {
        let keeper = context.coordinator
        keeper.on = on
        keeper.run = run
        keeper.now = now
        slot.bar.tintColor = UIColor(tint)
        keeper.settle(slot.bar)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: StopSlot, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 280, height: proposal.height ?? Dock.height)
    }
}

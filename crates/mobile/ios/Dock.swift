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
        case .sync: settings("Sync")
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

    private var shown: Bool { !typing && (window.place.kind != "terminal" || window.menu || !window.task.isEmpty) }
    private var adds: Bool { !window.menu && window.task.isEmpty && ["home", "list", "bot"].contains(window.place.kind) }

    var body: some View {
        let _ = look
        ZStack {
            if shown {
                HStack(spacing: 10) {
                    stops.frame(height: Dock.height)
                    if adds {
                        let tip = window.place.kind == "bot" ? "bot を追加" : "新しいタスク"
                        Icon("plus", size: rem(1.4), tint: C.primaryText).frame(width: Dock.height, height: Dock.height)
                            .press("fab", label: tip, active: C.primaryPressed, corner: Dock.height / 2, hold: { m.layers.tip(tip, $0) }) { m.add(window) }
                            .pane(Dock.height / 2, tint: C.primaryFill, inset: false)
                            .transition(.scale(scale: 0.6).combined(with: .opacity))
                    }
                }
                .animation(quint(0.2), value: adds)
                .padding(.horizontal, 21).padding(.top, 8).padding(.bottom, 22 - max(10, Look.foot))
                .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity)
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in typing = true }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in typing = false }
    }

    @ViewBuilder private var stops: some View {
        if #available(iOS 26.0, *) { SystemStops(on: window.stop, tint: C.primary) { m.stop($0, window) } }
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
                .tap(stop.tag, label: stop.name) { run(stop) }
                .background { if stop == on { Capsule().fill(C.accent).matchedGeometryEffect(id: "on", in: space) } }
            }
        }
        .padding(4)
        .animation(Look.still ? nil : .spring(response: 0.35, dampingFraction: 0.75), value: on)
    }
}

@available(iOS 26.0, *)
private struct SystemStops: UIViewRepresentable {
    let on: Stop
    let tint: Color
    let run: (Stop) -> Void

    final class Keeper: NSObject, UITabBarDelegate {
        var on = Stop.tasks
        var run: (Stop) -> Void = { _ in }

        func tabBar(_ bar: UITabBar, didSelect item: UITabBarItem) {
            if let next = Stop(rawValue: item.tag) { run(next) }
            DispatchQueue.main.async { [weak self] in self?.settle(bar) }
        }

        func settle(_ bar: UITabBar) {
            let item = bar.items?.first { $0.tag == on.rawValue }
            if bar.selectedItem !== item { bar.selectedItem = item }
        }
    }

    func makeCoordinator() -> Keeper { Keeper() }

    func makeUIView(context: Context) -> UITabBar {
        let bar = UITabBar()
        bar.items = Stop.allCases.map { stop in
            let item = UITabBarItem(title: stop.name, image: Art.picture(stop.icon, 24), tag: stop.rawValue)
            item.accessibilityIdentifier = stop.tag
            return item
        }
        bar.delegate = context.coordinator
        bar.accessibilityIdentifier = "dock"
        return bar
    }

    func updateUIView(_ bar: UITabBar, context: Context) {
        let keeper = context.coordinator
        keeper.on = on
        keeper.run = run
        bar.tintColor = UIColor(tint)
        keeper.settle(bar)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITabBar, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 280, height: proposal.height ?? Dock.height)
    }
}

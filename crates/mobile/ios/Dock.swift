import SwiftUI
import UIKit

enum Stop: Hashable {
    case tasks, bots, bot(String), more

    var tag: String {
        switch self {
        case .tasks: return "dock:tasks"
        case .bots: return "dock:bots"
        case let .bot(id): return "dock:bot:" + id
        case .more: return "dock:more"
        }
    }

    var icon: String { ["dock:tasks": "list-todo", "dock:bots": "bot"][tag] ?? "ellipsis" }
}

struct StopLook: Equatable {
    let stop: Stop
    let name: String
    var face: Record?
    var ink = C.foreground

    static func == (a: StopLook, b: StopLook) -> Bool {
        a.stop == b.stop && a.name == b.name && a.ink == b.ink && a.face.map { line($0) } == b.face.map { line($0) }
    }

    @available(iOS 26.0, *)
    @MainActor var image: UIImage? {
        guard let face else { return Art.picture(stop.icon, 24) }
        let drawn = ImageRenderer(content: Face(face, 24, round: false))
        drawn.scale = UITraitCollection.current.displayScale
        return drawn.uiImage?.withRenderingMode(.alwaysOriginal)
    }
}

extension Mobile {
    static let plainPins = 2

    func pinsKept() -> [String] { prefs.stringArray(forKey: "pins.\(profile)") ?? [] }

    var pinned: [Record] { pins.compactMap { id in shell.rows("bots").first { $0.selfID == id } } }

    var stops: [StopLook] {
        [StopLook(stop: .tasks, name: "タスク"), StopLook(stop: .bots, name: "bot")]
            + pinned.map { StopLook(stop: .bot($0.selfID), name: $0.text("name"), face: $0) }
            + [StopLook(stop: .more, name: "その他")]
    }

    func pinChoice(_ id: String) -> Choice {
        Choice("下のタブに表示", "", pins.contains(id)) { [self] in
            if pins.contains(id) { pins.removeAll { $0 == id } } else { pins.append(id) }
        }
    }

    private func pin(_ place: Place) -> String? {
        guard place.kind == "bot", let id = bot(place.id)?.selfID, pins.contains(id) else { return nil }
        return id
    }

    func stop(of window: Window) -> Stop {
        if window.menu { return .more }
        switch window.place.kind {
        case "home", "list": return .tasks
        case "bot": return pin(window.place).map { .bot($0) } ?? .bots
        case "chats": return .bots
        default: return window.task.isEmpty ? .more : .tasks
        }
    }

    func stop(_ next: Stop, _ window: Window) {
        let place = window.place
        switch next {
        case .tasks: visit(window, ["home", "list"].contains(place.kind), Place()) { ["home", "list"].contains($0.kind) } _: { Place("list", "all") }
        case .bots: visit(window, place.kind == "bot" && pin(place) == nil, nil) { $0.kind == "bot" && self.pin($0) == nil } _: { self.unpinned }
        case let .bot(id): visit(window, pin(place) == id, nil) { self.pin($0) == id } _: { Place("bot", id) }
        case .more:
            dismissKeyboard()
            window.menu.toggle()
        }
    }

    private var unpinned: Place {
        let main = base.text("mainBotId")
        if !pins.contains(main) { return Place("bot", main) }
        return shell.rows("bots").first { !pins.contains($0.selfID) }.map { Place("bot", $0.selfID) } ?? Place("chats")
    }

    private func visit(_ window: Window, _ here: Bool, _ root: Place?, _ fits: (Place) -> Bool, _ usual: () -> Place) {
        guard here else { return window.go(window.back.last(where: fits) ?? usual()) }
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
        let on = m.stop(of: window)
        let all = m.stops
        let rolls = m.pinned.count > Mobile.plainPins
        if #available(iOS 26.0, *) {
            ZStack {
                SystemStops(stops: rolls ? all.filter { $0.face == nil } : all, on: on, hidden: rolls, tint: C.primary, now: { m.stop(of: window) }) { m.stop($0, window) }
                    .opacity(rolls ? 0 : 1).allowsHitTesting(!rolls)
                if rolls { drawn(all, on, true) }
            }
        } else { drawn(all, on, rolls) }
    }

    private func drawn(_ all: [StopLook], _ on: Stop, _ rolls: Bool) -> some View {
        DrawnStops(stops: all, on: on, rolls: rolls) { m.stop($0, window) }.pane(Dock.height / 2, thick: .menu, inset: false)
    }
}

private struct DrawnStops: View {
    static let cell: CGFloat = 56

    let stops: [StopLook]
    let on: Stop
    let rolls: Bool
    let run: (Stop) -> Void
    @Namespace private var space
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: 0) {
            if rolls {
                stop(stops[0]).frame(width: DrawnStops.cell)
                middle
                stop(stops[stops.count - 1]).frame(width: DrawnStops.cell)
            } else { ForEach(stops, id: \.stop) { stop($0) } }
        }
        .padding(4)
        .animation(Look.still ? nil : .spring(response: 0.35, dampingFraction: 0.75), value: on)
    }

    private var middle: some View {
        ScrollViewReader { reader in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 0) {
                    ForEach(stops.dropFirst().dropLast(), id: \.stop) { look in stop(look).frame(width: DrawnStops.cell).id(look.stop) }
                }
                .padding(.horizontal, 6)
            }
            .modifier(Resting())
            .mask {
                HStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .leading, endPoint: .trailing).frame(width: 8)
                    Color.black
                    LinearGradient(colors: [.black, .clear], startPoint: .leading, endPoint: .trailing).frame(width: 8)
                }
            }
            .onAppear { reader.scrollTo(on, anchor: .center) }
            .background {
                GeometryReader { space in
                    Color.clear.task(id: "\(on.tag) \(space.size.width)") {
                        try? await Task.sleep(nanoseconds: 300_000_000)
                        guard !Task.isCancelled else { return }
                        withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo(on, anchor: .center) }
                    }
                }
            }
            .onChange(of: on) { next in withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo(next, anchor: .center) } }
        }
    }

    private func stop(_ look: StopLook) -> some View {
        let chosen = look.stop == on
        let color = chosen ? C.primary : C.foreground
        return VStack(spacing: 2) {
            if let face = look.face { Face(face, 22, round: false) } else { Icon(look.stop.icon, size: 22, tint: color) }
            Txt(look.name, size: 0.65, color: color, bold: true, lines: 1, leading: 1.1).padding(.horizontal, 3)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .press(look.stop.tag, label: look.name, active: .clear, on: chosen) { run(look.stop) }
        .background {
            if chosen {
                if rolls { Capsule().fill(C.accent) } else { Capsule().fill(C.accent).matchedGeometryEffect(id: "on", in: space) }
            }
        }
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
    let stops: [StopLook]
    let on: Stop
    let hidden: Bool
    let tint: Color
    let now: () -> Stop
    let run: (Stop) -> Void

    final class Keeper: NSObject, UITabBarDelegate {
        var stops: [StopLook] = []
        var on = Stop.tasks
        var run: (Stop) -> Void = { _ in }
        var now: () -> Stop = { .tasks }

        func tabBar(_ bar: UITabBar, didSelect item: UITabBarItem) {
            guard stops.indices.contains(item.tag) else { return }
            let next = stops[item.tag].stop
            run(next)
            on = now()
            if on != next { DispatchQueue.main.async { [weak self] in self?.settle(bar) } }
        }

        func settle(_ bar: UITabBar) {
            let item = bar.items?.first { $0.accessibilityIdentifier == on.tag }
            if bar.selectedItem !== item { bar.selectedItem = item }
        }
    }

    func makeCoordinator() -> Keeper { Keeper() }

    func makeUIView(context: Context) -> StopSlot {
        let slot = StopSlot()
        let bar = slot.bar
        bar.delegate = context.coordinator
        bar.accessibilityIdentifier = "dock"
        return slot
    }

    func updateUIView(_ slot: StopSlot, context: Context) {
        let keeper = context.coordinator
        keeper.on = on
        keeper.run = run
        keeper.now = now
        slot.accessibilityElementsHidden = hidden
        slot.bar.tintColor = UIColor(tint)
        if keeper.stops != stops {
            keeper.stops = stops
            slot.bar.items = stops.enumerated().map { index, look in
                let item = UITabBarItem(title: look.name, image: look.image, tag: index)
                item.accessibilityIdentifier = look.stop.tag
                return item
            }
            slot.setNeedsLayout()
        }
        keeper.settle(slot.bar)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: StopSlot, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 280, height: proposal.height ?? Dock.height)
    }
}

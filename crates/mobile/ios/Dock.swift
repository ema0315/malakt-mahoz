import SwiftUI
import UIKit

enum Stop: Hashable {
    case tasks, bots, bot(String), place(Place), notices, artifacts, drafts, opener, tutorial, more

    var tag: String {
        switch self {
        case .tasks: return "dock:tasks"
        case .bots: return "dock:bots"
        case let .bot(id): return "dock:bot:" + id
        case let .place(place): return "dock:place:\(place.kind):\(place.id)"
        case .notices: return "dock:notices"
        case .artifacts: return "dock:artifacts"
        case .drafts: return "dock:drafts"
        case .opener: return "dock:opener"
        case .tutorial: return "dock:tutorial"
        case .more: return "dock:more"
        }
    }

    init?(tag: String) {
        switch tag {
        case "dock:tasks": self = .tasks
        case "dock:bots": self = .bots
        case "dock:more": self = .more
        case "dock:notices": self = .notices
        case "dock:artifacts": self = .artifacts
        case "dock:drafts": self = .drafts
        case "dock:opener": self = .opener
        case "dock:tutorial": self = .tutorial
        default:
            let parts = tag.split(separator: ":", maxSplits: 3, omittingEmptySubsequences: false).map(String.init)
            if tag.hasPrefix("dock:bot:") { self = .bot(String(tag.dropFirst("dock:bot:".count))) }
            else if parts.count == 4, parts[1] == "place" { self = .place(Place(parts[2], parts[3])) }
            else { return nil }
        }
    }
}

struct StopLook: Equatable {
    let stop: Stop
    let name: String
    var icon = ""
    var tint: Color?
    var face: Record?
    var ink = C.foreground
    var turn = Art.turn
    var grip = Look.dock

    static func == (a: StopLook, b: StopLook) -> Bool {
        a.stop == b.stop && a.name == b.name && a.icon == b.icon && a.tint == b.tint && a.ink == b.ink && a.turn == b.turn && a.grip == b.grip && a.face.map { line($0) } == b.face.map { line($0) }
    }

    @available(iOS 26.0, *)
    @MainActor var image: UIImage? {
        guard let face else {
            let drawn = Art.picture(icon, 24 * grip)
            return tint.map { drawn?.withTintColor(UIColor($0), renderingMode: .alwaysOriginal) } ?? drawn
        }
        let drawn = ImageRenderer(content: Face(face, 24 * grip, round: false))
        drawn.scale = UITraitCollection.current.displayScale
        return drawn.uiImage?.withRenderingMode(.alwaysOriginal)
    }
}

extension Mobile {
    static let mostStops = 5

    static func usual(_ pins: [String]) -> [Stop] { [.tasks, .bots] + pins.map { .bot($0) } + [.more] }

    func dockKept() -> [Stop] {
        guard let tags = prefs.stringArray(forKey: "dock.\(profile)") else { return Mobile.usual(prefs.stringArray(forKey: "pins.\(profile)") ?? []) }
        let kept = tags.compactMap(Stop.init(tag:))
        return kept.contains(.more) ? kept : kept + [.more]
    }

    var pins: [String] {
        dock.compactMap { stop in
            if case let .bot(id) = stop { return id }
            return nil
        }
    }

    var stops: [StopLook] { dock.compactMap(stopLook) }

    var spareStops: [StopLook] {
        var seen = Set(dock)
        let menu: [Stop] = [.tasks, .bots, .notices, .artifacts, .drafts, .opener, .tutorial] + panes().map { stop(at: $0.1) } + windows.map { stop(at: $0.place) }
        return menu.filter { seen.insert($0).inserted }.compactMap(stopLook)
    }

    var rolls: Bool { stops.count > Mobile.mostStops }

    func stop(at place: Place) -> Stop {
        if place.kind == "bot", let id = bot(place.id)?.selfID { return .bot(id) }
        return .place(Place(place.kind, place.id))
    }

    private var stopNames: [String: String] { prefs.dictionary(forKey: "dock.names.\(profile)") as? [String: String] ?? [:] }

    func nameStop(_ place: Place, _ title: String) {
        guard !title.isEmpty, dock.contains(stop(at: place)), stopNames[place.id] != title else { return }
        var names = stopNames
        names[place.id] = title
        prefs.set(names, forKey: "dock.names.\(profile)")
        objectWillChange.send()
    }

    private func stopLook(_ stop: Stop) -> StopLook? {
        switch stop {
        case .tasks: return StopLook(stop: stop, name: tr("タスク", of: "page"), icon: "list-todo")
        case .bots: return StopLook(stop: stop, name: "bot", icon: "bot")
        case .notices: return StopLook(stop: stop, name: tr("通知"), icon: "bell")
        case .artifacts: return StopLook(stop: stop, name: tr("アーティファクト", of: "page"), icon: "panels-top-left")
        case .drafts: return drafts.left.isEmpty ? nil : StopLook(stop: stop, name: tr("書きかけ"), icon: "pen")
        case .opener: return StopLook(stop: stop, name: tr("新しいウィンドウ"), icon: "plus")
        case .tutorial: return StopLook(stop: stop, name: tr("チュートリアル"), icon: "circle-question-mark")
        case .more: return StopLook(stop: stop, name: tr("その他", of: "dock"), icon: "ellipsis")
        case let .place(place):
            if place.kind == "artifact" {
                let title = windows.first { $0.place == place && !$0.title.isEmpty }?.title ?? stopNames[place.id] ?? tr("アーティファクト")
                return StopLook(stop: stop, name: title, icon: "panels-top-left")
            }
            if place.kind == "list", let space = space(place.id) {
                return StopLook(stop: stop, name: space.text("name"), icon: space.text("icon"), tint: space.text("tint").isEmpty ? nil : hue(space.text("tint"), C.foreground))
            }
            return panes().first { $0.1 == place }.map { StopLook(stop: stop, name: $0.0.label, icon: $0.0.icon) }
        case let .bot(id): return shell.rows("bots").first { $0.selfID == id }.map { StopLook(stop: stop, name: $0.text("name"), face: $0) }
        }
    }

    func putStop(_ stop: Stop) {
        guard !dock.contains(stop) else { return }
        dock.insert(stop, at: dock.last == .more ? dock.count - 1 : dock.count)
    }

    func dropStop(_ stop: Stop) { if stop != .more { dock.removeAll { $0 == stop } } }

    func moveStop(_ stop: Stop, to index: Int) {
        var seen = stops.map(\.stop)
        guard let from = seen.firstIndex(of: stop), seen.indices.contains(index), from != index else { return }
        let shown = Set(seen)
        seen.remove(at: from)
        seen.insert(stop, at: index)
        var next = seen.makeIterator()
        dock = dock.map { shown.contains($0) ? next.next() ?? $0 : $0 }
    }

    func askDrop(_ look: StopLook) {
        layers.confirm(tr("削除しますか？"), tr("「{name}」を下のタブから削除します。", ["name": look.name]), tr("削除する")) { [self] in
            withAnimation(quint(0.2)) { dropStop(look.stop) }
        }
    }

    func pinChoice(_ stop: Stop) -> Choice {
        Choice(tr("下のタブに表示"), "", dock.contains(stop)) { [self] in
            if dock.contains(stop) { dropStop(stop) } else { putStop(stop) }
        }
    }

    func pinChoice(_ window: Window) -> Choice {
        let (place, title) = (window.place, window.title)
        var choice = pinChoice(stop(at: place))
        let put = choice.run
        choice.run = { [self] in
            put()
            if place.kind == "artifact" { nameStop(place, title) }
        }
        return choice
    }

    private func pin(_ place: Place) -> Stop? {
        let own = stop(at: place)
        return dock.contains(own) ? own : nil
    }

    private func onTasks(_ place: Place) -> Bool { ["home", "list"].contains(place.kind) && pin(place) == nil }

    private func home(_ place: Place) -> Stop {
        if let own = pin(place) { return own }
        switch place.kind {
        case "home", "list": return .tasks
        case "bot", "chats": return .bots
        default: return .more
        }
    }

    func stop(of window: Window) -> Stop {
        if window.menu { return .more }
        let own = home(window.place)
        return own == .more && !window.task.isEmpty ? .tasks : own
    }

    func pullsBack(_ window: Window) -> Bool {
        guard let last = window.back.last else { return false }
        let first = stops.first?.stop
        return stop(of: window) != first || home(last) == first
    }

    func stop(_ next: Stop, _ window: Window) {
        let place = window.place
        switch next {
        case .tasks: visit(window, onTasks(place), Place(), onTasks) { Place("list", "all") }
        case .bots: visit(window, place.kind == "bot" && pin(place) == nil, nil) { $0.kind == "bot" && self.pin($0) == nil } _: { self.unpinned }
        case let .bot(id): visit(window, pin(place) == next, nil) { self.pin($0) == next } _: { Place("bot", id) }
        case let .place(to): visit(window, place == to, nil) { $0 == to } _: { to }
        case .notices: notices()
        case .artifacts: artifacts()
        case .drafts: unfinished()
        case .opener: pickPane()
        case .tutorial: startTutorial()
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

    func endSorting() { if sorting { withAnimation(quint(0.2)) { sorting = false } } }

    func addsBot(_ window: Window) -> Bool { !window.menu && window.task.isEmpty && ["bot", "chats"].contains(window.place.kind) }

    func add(_ window: Window) {
        if addsBot(window) { return newBot(window) }
        window.menu = false
        newTask(window, window.place.kind == "list" ? window.place.id : "all")
    }
}

@MainActor final class LiftPoint: ObservableObject {
    @Published var at = CGPoint.zero
}

@MainActor final class Lift: ObservableObject {
    static let raise: CGFloat = 64

    @Published var held: StopLook?
    @Published var lifted = false
    @Published var roll: Stop?
    @Published var glide: Stop?
    let finger = LiftPoint()
    var slots: [Int: CGRect] = [:]
    private var grab: CGFloat = 0
    private var clock: Task<Void, Never>?

    func slot(_ m: Mobile, _ x: CGFloat, _ bar: CGRect) -> Int? {
        let count = m.stops.count
        guard count > 0 else { return nil }
        guard let first = slots[0], let last = slots[count - 1] else {
            return min(count - 1, max(0, Int((x - bar.minX - 4) / ((bar.width - 8) / CGFloat(count)))))
        }
        if m.rolls {
            if x <= first.maxX { return 0 }
            if x >= last.minX { return count - 1 }
        }
        let inner = m.rolls ? 1..<(count - 1) : 0..<count
        return inner.min { abs((slots[$0]?.midX ?? .infinity) - x) < abs((slots[$1]?.midX ?? .infinity) - x) }
    }

    func onBadge(_ m: Mobile, _ point: CGPoint, _ bar: CGRect) -> Bool {
        guard m.sorting, let index = slot(m, point.x, bar), let slot = slots[index], m.stops[index].stop != .more else { return false }
        return OffBadge.area(slot).contains(point)
    }

    func lift(_ m: Mobile, _ point: CGPoint, _ bar: CGRect) {
        guard let index = slot(m, point.x, bar) else { return }
        clock?.cancel()
        let wide = (bar.width - 8) / CGFloat(m.stops.count)
        let place = slots[index] ?? CGRect(x: bar.minX + 4 + wide * CGFloat(index), y: bar.minY + 4, width: wide, height: bar.height - 8)
        grab = point.x - place.midX
        finger.at = CGPoint(x: place.midX, y: place.midY)
        held = m.stops[index]
        withAnimation(Look.still ? nil : quint(0.15)) {
            lifted = true
            finger.at = above(point)
        }
        clock = Task { [weak self, weak m] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 300_000_000)
                guard !Task.isCancelled, let self, let m else { return }
                self.reach(m, bar)
            }
        }
    }

    func drag(_ m: Mobile, _ point: CGPoint, _ bar: CGRect) {
        guard held != nil else { return }
        finger.at = above(point)
        settle(m, bar)
    }

    private func above(_ point: CGPoint) -> CGPoint { CGPoint(x: point.x - grab, y: point.y - Lift.raise) }

    private func settle(_ m: Mobile, _ bar: CGRect) {
        guard let held, slots[m.stops.count - 1] != nil, let index = slot(m, finger.at.x, bar), m.stops.firstIndex(where: { $0.stop == held.stop }) != index else { return }
        UISelectionFeedbackGenerator().selectionChanged()
        withAnimation(Look.still ? nil : .spring(response: 0.3, dampingFraction: 0.8)) { m.moveStop(held.stop, to: index) }
    }

    private func reach(_ m: Mobile, _ bar: CGRect) {
        let stops = m.stops
        guard held != nil, m.rolls, let first = slots[0], let last = slots[stops.count - 1] else { return }
        let x = finger.at.x
        guard x > first.maxX, x < last.minX, let index = slot(m, x, bar) else { return }
        let side = DrawnStops.cell / 2
        if x < first.maxX + side, index > 1 { roll = stops[index - 1].stop }
        else if x > last.minX - side, index < stops.count - 2 { roll = stops[index + 1].stop }
        settle(m, bar)
    }

    func drop(_ m: Mobile) {
        clock?.cancel()
        roll = nil
        guard let held else { return }
        let home = m.stops.firstIndex { $0.stop == held.stop }.flatMap { slots[$0] }
        withAnimation(quint(0.2)) {
            lifted = false
            if let home { finger.at = CGPoint(x: home.midX, y: home.midY) }
        }
        clock = Task { [weak self] in
            try? await Task.sleep(nanoseconds: Look.still ? 0 : 200_000_000)
            if !Task.isCancelled { self?.held = nil }
        }
    }
}

private struct DockHold: UIViewRepresentable {
    let m: Mobile
    let lift: Lift
    let shown: Bool

    func makeUIView(context: Context) -> DockHoldView { DockHoldView() }

    func updateUIView(_ view: DockHoldView, context: Context) {
        view.m = m
        view.lift = lift
        view.shown = shown
    }
}

final class DockHoldView: UIView, UIGestureRecognizerDelegate {
    weak var m: Mobile?
    var lift: Lift?
    var shown = true
    private(set) var press: UILongPressGestureRecognizer?
    private(set) var slide: UIPanGestureRecognizer?
    private var waiting: DispatchWorkItem?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
    }

    required init?(coder: NSCoder) { nil }

    private var bar: CGRect { convert(bounds, to: nil) }

    override func willMove(toWindow next: UIWindow?) {
        super.willMove(toWindow: next)
        waiting?.cancel()
        waiting = nil
        if let press { press.view?.removeGestureRecognizer(press) }
        press = nil
        if let slide { slide.view?.removeGestureRecognizer(slide) }
        slide = nil
        if lift?.glide != nil { lift?.glide = nil }
        guard let next else { return }
        let made = UILongPressGestureRecognizer(target: self, action: #selector(moved))
        made.delegate = self
        next.addGestureRecognizer(made)
        press = made
        let pan = UIPanGestureRecognizer(target: self, action: #selector(slid))
        pan.maximumNumberOfTouches = 1
        pan.delegate = self
        next.addGestureRecognizer(pan)
        slide = pan
    }

    @objc private func slid(_ pan: UIPanGestureRecognizer) {
        guard let m, let lift else { return }
        let point = pan.location(in: nil)
        switch pan.state {
        case .began, .changed:
            let under = bar.insetBy(dx: -24, dy: -24).contains(point) ? lift.slot(m, point.x, bar).map { m.stops[$0].stop } : nil
            if under != lift.glide { lift.glide = under }
        case .ended, .cancelled, .failed:
            let next = lift.glide
            lift.glide = nil
            if pan.state == .ended, let next, next != m.stop(of: m.window) { m.stop(next, m.window) }
        default: break
        }
    }

    override func gestureRecognizerShouldBegin(_ first: UIGestureRecognizer) -> Bool {
        guard let slide, first === slide else { return super.gestureRecognizerShouldBegin(first) }
        let speed = slide.velocity(in: nil)
        return abs(speed.x) > abs(speed.y)
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        first === slide && other.delegate is PullView
    }

    @objc private func moved(_ press: UILongPressGestureRecognizer) {
        guard let m, let lift else { return }
        let point = press.location(in: nil)
        switch press.state {
        case .began:
            guard !m.sorting else { return lift.lift(m, point, bar) }
            let held = DispatchWorkItem { [weak self, weak press] in
                guard let self, let press else { return }
                self.hold(press.location(in: nil))
            }
            waiting = held
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1, execute: held)
        case .changed where waiting == nil: lift.drag(m, point, bar)
        case .ended, .cancelled, .failed:
            guard let held = waiting else { return lift.drop(m) }
            held.cancel()
            waiting = nil
            if press.state == .ended, let index = lift.slot(m, point.x, bar) { m.stop(m.stops[index].stop, m.window) }
        default: break
        }
    }

    private func hold(_ point: CGPoint) {
        waiting = nil
        guard let m, let lift else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        lift.lift(m, point, bar)
        withAnimation(quint(0.2)) { m.sorting = true }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard shown, let m, let lift, m.layers.stack.isEmpty else { return false }
        let point = touch.location(in: nil)
        guard bar.contains(point) else { return false }
        if first === slide { return !m.rolls && !m.sorting && lift.held == nil && Dock.cramped(m.stops, bar.width) }
        guard let press, !lift.onBadge(m, point, bar) else { return false }
        let middle = m.rolls && lift.slot(m, point.x, bar).map { $0 > 0 && $0 < m.stops.count - 1 } == true
        press.minimumPressDuration = !m.sorting ? 0.5 : middle ? 0.15 : 0
        return true
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        var view = other.view
        while let current = view {
            if current is UITabBar { return true }
            view = current.superview
        }
        return false
    }
}

private struct OffBadge: View {
    static let size: CGFloat = 18

    static func area(_ slot: CGRect) -> CGRect { CGRect(x: slot.midX - 30, y: slot.minY - 6, width: 30, height: 30) }

    let look: StopLook
    let run: () -> Void
    @Environment(\.look) private var signature

    var body: some View {
        let _ = signature
        Icon("minus", size: 12, tint: C.background)
            .frame(width: OffBadge.size, height: OffBadge.size)
            .background(Circle().fill(C.mutedText))
            .frame(width: 30, height: 30)
            .allowsHitTesting(false)
            .press("dock-off:" + look.stop.tag, label: tr("{name}を外す", ["name": look.name]), active: .clear) { run() }
    }
}

private struct Shaking: ViewModifier {
    let on: Bool
    let turn: Double

    func body(content: Content) -> some View {
        if on && !Look.still {
            TimelineView(.animation) { now in
                content.rotationEffect(.degrees(1.8 * sin(now.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 3600) * 24 + turn)))
            }
        } else { content }
    }
}

struct LiftedStop: View {
    @ObservedObject var lift: Lift
    @ObservedObject var finger: LiftPoint

    init(_ lift: Lift) {
        self.lift = lift
        finger = lift.finger
    }

    var body: some View {
        GeometryReader { room in
            if let look = lift.held {
                let origin = room.frame(in: .global).origin
                StopFace(look: look, color: C.foreground)
                    .frame(width: DrawnStops.cell, height: Dock.height - 8)
                    .pane(DrawnStops.cell / 2, thick: .menu, inset: false)
                    .scaleEffect(lift.lifted ? 1.18 : 1)
                    .shadow(color: .black.opacity(lift.lifted ? 0.3 : 0), radius: 6, y: 4)
                    .position(x: finger.at.x - origin.x, y: finger.at.y - origin.y)
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct StopSorting: View {
    @ObservedObject var m: Mobile
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if m.sorting {
            ZStack(alignment: .bottom) {
                Touch(tag: "dock-rest") { _ in m.endSorting() }.ignoresSafeArea().accessibilityHidden(true)
                HStack {
                    let spare = m.spareStops
                    if !spare.isEmpty {
                        HStack(spacing: s(1.5)) {
                            Icon("plus", size: rem(0.875), tint: C.foreground)
                            Txt(tr("追加"), size: Size.SM, lines: 1)
                        }
                        .modifier(DockPill(tag: "dock-add", label: tr("追加"), tint: nil) { rect in
                            m.layers.menu(rect, spare.map { row in
                                Choice(row.name, row.icon, tint: row.tint, face: row.face) { withAnimation(quint(0.2)) { m.putStop(row.stop) } }
                            }, .bottomLeft)
                        })
                    }
                    Spacer(minLength: 0)
                    if !m.edits {
                        Txt(tr("完了"), size: Size.SM, color: C.primaryText, lines: 1)
                            .modifier(DockPill(tag: "dock-done", label: tr("完了"), tint: C.primaryFill) { _ in m.endSorting() })
                    }
                }
                .padding(.horizontal, 21).padding(.bottom, 8)
            }
            .transition(.emerge)
        }
    }
}

private struct DockPill: ViewModifier {
    static let height = TOUCH
    let tag: String
    let label: String
    let tint: Color?
    let run: (CGRect) -> Void

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, Capped.words(DockPill.height)).frame(height: DockPill.height)
            .snug()
            .press(tag, label: label, active: tint == nil ? C.pressed : C.primaryPressed, corner: DockPill.height / 2, at: run)
            .pane(DockPill.height / 2, tint: tint, thick: .menu, inset: false)
    }
}

struct Dock: View {
    static let height: CGFloat = 62

    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @ObservedObject var lift: Lift
    @State private var typing = false
    @Environment(\.look) private var look

    private var shown: Bool { !typing }

    var body: some View {
        let _ = look
        HStack(spacing: 10) {
            GeometryReader { room in stops(room.size.width) }.frame(height: Dock.height)
                .background(DockHold(m: m, lift: lift, shown: shown))
            if m.edits { side }
        }
        .padding(.horizontal, 21).padding(.top, 8)
        .offset(y: shown ? 0 : 420)
        .frame(height: shown ? Dock.height + 30 - max(10, Look.foot) : 0, alignment: .top)
        .allowsHitTesting(shown)
        .accessibilityHidden(!shown)
        .frame(maxWidth: .infinity)
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { type(true, $0) }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { type(false, $0) }
        .onChange(of: window.place) { _ in settle(0.4) }
        .onChange(of: window.task) { _ in settle(0.4) }
        .onChange(of: "\(window.key) \(window.place) \(window.task) \(window.menu) \(typing)") { _ in m.endSorting() }
        .onDisappear {
            lift.drop(m)
            m.endSorting()
        }
    }

    private var side: some View {
        let tip = m.addsBot(window) ? tr("bot を追加") : tr("新しいタスク")
        return Icon(m.sorting ? "check" : "plus", size: rem(1.4) * Look.dock, tint: C.primaryText).frame(width: Dock.height, height: Dock.height)
            .press(m.sorting ? "dock-done" : "fab", label: m.sorting ? tr("完了") : tip, active: C.primaryPressed, corner: Dock.height / 2, more: "", hold: { if !m.sorting { m.layers.tip(tip, $0) } }) {
                if m.sorting { m.endSorting() } else { m.add(window) }
            }
            .pane(Dock.height / 2, tint: C.primaryFill, inset: false)
    }

    private func type(_ on: Bool, _ note: Notification) {
        guard !Keyboard.warming else { return }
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

    static func cramped(_ all: [StopLook], _ width: CGFloat) -> Bool {
        let room = (width - 8) / CGFloat(max(1, all.count)) - 2
        let font = UIFont.systemFont(ofSize: 10, weight: .medium)
        return all.contains { ($0.name as NSString).size(withAttributes: [.font: font]).width > room }
    }

    @ViewBuilder private func stops(_ width: CGFloat) -> some View {
        let on = m.stop(of: window)
        let all = m.stops
        let rolls = m.rolls
        let drawing = rolls || m.sorting || lift.held != nil || Dock.cramped(all, width)
        if #available(iOS 26.0, *) {
            ZStack {
                SystemStops(stops: rolls ? all.filter { $0.face == nil } : all, on: on, hidden: drawing, tint: C.primary, ink: C.foreground, deep: C.deep, now: { m.stop(of: window) }) { next in
                    if !m.sorting { m.stop(next, window) }
                }
                .opacity(drawing ? 0 : 1).allowsHitTesting(!drawing)
                if drawing { drawn(all, on) }
            }
        } else { drawn(all, on) }
    }

    private func drawn(_ all: [StopLook], _ on: Stop) -> some View {
        DrawnStops(m: m, lift: lift, stops: all, on: on, rolls: m.rolls, sorting: m.sorting) { m.stop($0, window) }
            .pane(Dock.height / 2, thick: .menu, inset: false)
    }
}

private struct StopFace: View {
    let look: StopLook
    let color: Color
    @Environment(\.look) private var signature

    var body: some View {
        let _ = signature
        VStack(spacing: 2) {
            if let face = look.face { Face(face, 22 * Look.dock, round: false) } else { Icon(look.icon, size: 22 * Look.dock, tint: look.tint ?? color) }
            Txt(look.name, size: 0.65, color: color, bold: true, lines: 1, leading: 1.1).snug().padding(.horizontal, 3)
        }
    }
}

private struct Slotted: Equatable {
    let index: Int
    let frame: CGRect
}

private struct Named: Layout {
    static let least: CGFloat = 42

    static func widths(_ wants: [CGFloat], _ room: CGFloat) -> [CGFloat] {
        let asks = wants.map { max($0, least) }
        let fits = asks.reduce(0, +) <= room
        var widths = asks
        var rest = room
        let order = asks.indices.sorted { fits ? asks[$0] > asks[$1] : asks[$0] < asks[$1] }
        for (done, index) in order.enumerated() {
            let even = rest / CGFloat(order.count - done)
            widths[index] = (fits ? asks[index] > even : asks[index] <= even) ? asks[index] : even
            rest -= widths[index]
        }
        return widths
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        for (view, wide) in zip(subviews, Named.widths(subviews.map { $0.sizeThatFits(.unspecified).width }, bounds.width)) {
            view.place(at: CGPoint(x: x, y: bounds.minY), proposal: ProposedViewSize(width: wide, height: bounds.height))
            x += wide
        }
    }
}

private struct DrawnStops: View {
    static let cell: CGFloat = 56

    let m: Mobile
    @ObservedObject var lift: Lift
    let stops: [StopLook]
    let on: Stop
    let rolls: Bool
    let sorting: Bool
    let run: (Stop) -> Void
    @Namespace private var space
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let row = rolls || sorting ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(Named())
        return row {
            if rolls, let first = stops.first, let last = stops.last {
                stop(first).frame(width: DrawnStops.cell).id(first.stop)
                middle
                stop(last).frame(width: DrawnStops.cell).id(last.stop)
            } else { ForEach(stops, id: \.stop) { stop($0) } }
        }
        .padding(4)
        .animation(Look.still ? nil : .spring(response: 0.35, dampingFraction: 0.75), value: lift.glide ?? on)
        .onDisappear { lift.slots = [:] }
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
                        guard !Task.isCancelled, !sorting else { return }
                        withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo(on, anchor: .center) }
                    }
                }
            }
            .onChange(of: lift.roll) { next in if let next { withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo(next) } } }
            .onChange(of: on) { next in withAnimation(Look.still ? nil : quint(0.25)) { reader.scrollTo(next, anchor: .center) } }
        }
    }

    private func stop(_ look: StopLook) -> some View {
        let chosen = look.stop == (lift.glide ?? on) && !sorting
        let index = stops.firstIndex { $0.stop == look.stop } ?? 0
        return StopFace(look: look, color: chosen ? C.primary : C.foreground)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .modifier(Pressing(look: look, on: chosen, sorting: sorting, index: index, count: stops.count, m: m, run: run))
            .overlay(alignment: .top) {
                if sorting && look.stop != .more { OffBadge(look: look) { m.askDrop(look) }.offset(x: -15, y: -6) }
            }
            .modifier(Shaking(on: sorting, turn: Double(index) * 2.1))
            .opacity(lift.held?.stop == look.stop ? 0 : 1)
            .background {
                if chosen {
                    if rolls { Capsule().fill(C.accent) } else { Capsule().fill(C.accent).matchedGeometryEffect(id: "on", in: space) }
                }
            }
            .background {
                GeometryReader { room in
                    let slot = Slotted(index: index, frame: room.frame(in: .global))
                    Color.clear.onAppear { lift.slots[slot.index] = slot.frame }.onChange(of: slot) { lift.slots[$0.index] = $0.frame }
                }
            }
    }
}

private struct Pressing: ViewModifier {
    let look: StopLook
    let on: Bool
    let sorting: Bool
    let index: Int
    let count: Int
    let m: Mobile
    let run: (Stop) -> Void

    func body(content: Content) -> some View {
        if sorting {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: look.name))
                .accessibilityIdentifier(look.stop.tag)
                .accessibilityAction(named: Text(tr("前へ移動"))) { if index > 0 { m.moveStop(look.stop, to: index - 1) } }
                .accessibilityAction(named: Text(tr("後ろへ移動"))) { if index < count - 1 { m.moveStop(look.stop, to: index + 1) } }
        } else {
            content.accessibilityHidden(true).background(Touch(tag: look.stop.tag, label: look.name, on: on, spoken: true) { _ in run(look.stop) })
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
    let ink: Color
    let deep: Bool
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
        slot.bar.overrideUserInterfaceStyle = deep ? .dark : .light
        let inked = UITabBarAppearance()
        inked.stackedLayoutAppearance.normal.iconColor = UIColor(ink)
        inked.stackedLayoutAppearance.normal.titleTextAttributes = [.foregroundColor: UIColor(ink)]
        slot.bar.standardAppearance = inked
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

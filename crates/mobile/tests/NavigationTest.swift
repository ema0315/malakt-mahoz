import ActivityKit
import EventKit
import ImageIO
import QuickLook
import SwiftUI
import UIKit
import Vision
import WebKit

private final class Places: @unchecked Sendable { var all: [CGPoint] = [] }

@MainActor
enum NavigationTest {
    static func run(window: UIWindow, m: Mobile) async {
        m.owner = { _ in false }
        let hand = Hand(window, m)
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_CHAT"] != nil {
            do { try await hand.leaveLongChat() } catch { hand.flaw("long chat for the finger: \(error.localizedDescription)") }
            hand.watchFingers()
            return
        }
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_TERMINAL"] != nil {
            do { try await hand.leaveTerminal() } catch { hand.flaw("terminal for the finger: \(error.localizedDescription)") }
            hand.watchFingers()
            return
        }
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_PICKER"] != nil {
            do { try await hand.leavePicker() } catch { hand.flaw("model list for the finger: \(error.localizedDescription)") }
            hand.watchFingers()
            return
        }
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_NOTICES"] != nil {
            do { try await hand.leaveNotices() } catch { hand.flaw("notices for the finger: \(error.localizedDescription)") }
            hand.watchFingers()
            return
        }
        await hand.opened()
        var tests: [(String, @MainActor () async throws -> Void)] = []
        do { tests = try await hand.tests() } catch { hand.flaw("tests: \(error.localizedDescription)") }
        if let only = ProcessInfo.processInfo.environment["MALAKT_NAVIGATION_ONLY"], !only.isEmpty {
            tests = only.split(separator: ";").map(String.init).compactMap { name in
                let chosen = tests.first { $0.0 == name }
                if chosen == nil { hand.say("No test named \(name)") }
                return chosen
            }
        }
        let part = (ProcessInfo.processInfo.environment["MALAKT_NAVIGATION_PART"] ?? "").split(separator: "/").compactMap { Int($0) }
        if part.count == 2 { tests = dealt(tests.map(\.0), among: part[1])[part[0]].map { tests[$0] } }
        let done = ProcessInfo.processInfo.environment["MALAKT_NAVIGATION_FROM"].flatMap { Int($0) } ?? 0
        for (name, test) in tests.dropFirst(done) {
            hand.say("Test \(name)")
            let began = Date()
            let turn = Turn()
            await hand.limited(name, turn) {
                try await hand.fresh()
                turn.ready = Date()
                hand.meter.begin("start of \(name)")
                try await test()
            }
            hand.meter.finish()
            await hand.rest()
            hand.say(String(format: "New profile %.2f", turn.ready.timeIntervalSince(began)))
            hand.timed(name, Date().timeIntervalSince(began))
        }
        hand.finish()
    }
}

private func dealt(_ names: [String], among parts: Int) -> [[Int]] {
    let together = names.indices.filter { names[$0].hasPrefix("press ") || names[$0] == "pressed settings" }
    var shares = [together] + Array(repeating: [], count: parts - 1)
    var loads = [together.count * 2] + Array(repeating: 0, count: parts - 1)
    for at in names.indices where !together.contains(at) {
        let least = loads.indices.min { loads[$0] < loads[$1] } ?? 0
        shares[least].append(at)
        loads[least] += 1
    }
    return shares.map { $0.sorted() }
}

@MainActor enum Drawn {
    static var counts: [String: Int] = [:]
    static var calls = 0

    static func count(_ name: String) { counts[name, default: 0] += 1 }

    private static var marks: [String: [Character]] = [:]

    static func marked(_ name: String, _ mark: String) {
        let now = Array(mark)
        defer { marks[name] = now }
        guard let was = marks[name], was != now else { return }
        let same = zip(was, now).prefix { $0 == $1 }.count
        let from = max(0, same - 80)
        let cut = { (all: [Character]) in String(all[from..<min(all.count, same + 80)]) }
        print("\(name) changed at \(same): \(cut(was)) -> \(cut(now))")
        fflush(stdout)
    }
}

private let first = "吾輩は猫である。"
private let second = "名前はまだ無い。"
private let third = "とんと見当がつかぬ。"

private extension Terminal {
    @MainActor var console: Console { pane as? Console ?? Console() }
}

private func daysAhead(_ days: Double) -> Date { Date(timeIntervalSinceNow: days * 86_400) }

@MainActor private final class Turn {
    var ready = Date()
    var over = false
}

private let turnLimit = 120

@MainActor private final class Film: NSObject {
    private(set) var frames: [[CGFloat]] = []
    private let look: () -> [CGFloat]
    private var link: CADisplayLink?

    init(_ look: @escaping () -> [CGFloat]) {
        self.look = look
        super.init()
        link = CADisplayLink(target: self, selector: #selector(turn))
        link?.add(to: .main, forMode: .common)
    }

    @objc private func turn() { frames.append(look()) }

    func stop() { link?.invalidate() }
}

@MainActor private final class Hand {
    private let window: UIWindow
    private let m: Mobile
    private var flaws: [String] = []
    private var earlierFlaws = 0
    private var times: [(name: String, seconds: Double)] = []
    private var key = ""
    private var space = ""
    private var bot = ""
    private var task = ""
    private var late = ""
    private var part = ""
    private var pressed: Set<String> = []
    private static var fingers: Stutter?
    private(set) lazy var meter = Stutter(window, place: { [unowned self] in self.standing }, tell: { [unowned self] in self.say($0) })

    private var standing: String { Hand.standing(m) }

    private static func standing(_ m: Mobile) -> String {
        if m.locked { return "lock" }
        let page = m.window.menu ? "menu" : m.window.task.isEmpty ? m.window.place.kind : "task"
        let over = m.layers.stack.last.map { ($0 as? DialogLayer)?.title ?? "popup" }
        return page + (over.map { " > " + $0 } ?? "")
    }

    func watchFingers() {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("fingers.txt")
        FileManager.default.createFile(atPath: file.path, contents: nil)
        let out = try? FileHandle(forWritingTo: file)
        let meter = Stutter(window, place: { [m] in Hand.standing(m) }, tell: { out?.write(Data(($0 + "\n").utf8)) })
        meter.begin("finger", endless: true)
        Hand.fingers = meter
    }

    init(_ window: UIWindow, _ m: Mobile) {
        self.window = window
        self.m = m
    }

    private func hold(_ tag: String) async {
        await openPanes(tag)
        await seek(tag)
        let found = touches(tag).last { $0.hold != nil && reachable($0) } ?? button(tag)
        meter.begin("hold \(sort(tag))")
        found.map { finger($0, tag) }?.fireHold()
        await settle()
    }

    func say(_ text: String) {
        print(text)
        fflush(stdout)
    }

    func limited(_ name: String, _ turn: Turn, _ work: @escaping @MainActor () async throws -> Void) async {
        Task { @MainActor in
            do { try await work() } catch { flaw("\(name): \(error.localizedDescription)") }
            turn.over = true
        }
        let end = Date(timeIntervalSinceNow: Double(turnLimit))
        while !turn.over, Date() < end { await pause(0.016) }
        guard !turn.over else { return }
        flaw("\(name): stopped after \(turnLimit) seconds")
        exit(1)
    }

    func flaw(_ text: String) {
        flaws.append(text)
        say("Navigation test flaw: \(text)" + (UIApplication.shared.applicationState == .active ? "" : ", not in front"))
        for page in views(window).compactMap({ $0 as? UIScrollView }) where page.contentSize.height > page.bounds.height {
            say("  scrolled \(page.accessibilityIdentifier ?? "") to \(page.contentOffset.y) of \(page.contentSize.height), \(page.bounds.height) high")
        }
        for layer in m.layers.stack { say("  \(type(of: layer)) shown \(layer.shown), leaving \(layer.leaving), veiled \(m.layers.veiled(layer))") }
        let lists: [String: Listed] = m.lists
        let loading = lists.filter { $0.value.busy }.keys.compactMap { $0.split(separator: ".").dropFirst().first }
        say("  service \(Seat(m: m).served().id), fit \(m.fitting), loading \(loading), calls \(Drawn.calls)")
        save(shot(), "flaw-\(flaws.count)")
    }

    func timed(_ name: String, _ seconds: Double) {
        earlierFlaws = flaws.count
        times.append((name, seconds))
        say(String(format: "Took %.2f %@", seconds, name))
    }

    func finish() -> Never {
        let long = times.filter { $0.seconds >= 3 }.sorted { $0.seconds > $1.seconds }
        say("Navigation times: \(times.count) tests, \(long.count) of 3 seconds or more")
        for (name, seconds) in long { say(String(format: "  %.2f %@", seconds, name)) }
        guard flaws.isEmpty else {
            say("Navigation test failed: \(flaws.joined(separator: " / "))")
            exit(1)
        }
        let message = "Navigation test passed " + (ProcessInfo.processInfo.environment["MALAKT_NAVIGATION_RUN"] ?? "")
        let result = FileManager.default.temporaryDirectory.appendingPathComponent("navigation-result.txt")
        do { try message.write(to: result, atomically: true, encoding: .utf8) } catch { exit(1) }
        say(message)
        exit(0)
    }

    func rest() async {
        meter.finish()
        dismissKeyboard()
        m.layers.clear()
        await wait("closed layers") { m.layers.stack.isEmpty }
    }

    private func check(_ passed: Bool, _ label: String) { if !passed { flaw(label) } }

    @discardableResult
    private func wait(_ label: String, _ seconds: Int = 10, _ passed: () async -> Bool) async -> Bool {
        let end = Date(timeIntervalSinceNow: Double(flaws.count - earlierFlaws > 8 ? min(seconds, 2) : seconds))
        repeat {
            if await passed() { return true }
            await pause(0.016)
        } while Date() < end
        flaw(label)
        return false
    }

    private func pause(_ seconds: Double) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    private func reply<Value>(or missing: Value, _ ask: (@escaping (Value) -> Void) -> Void) async -> Value {
        await withCheckedContinuation { (next: CheckedContinuation<Value, Never>) in
            var waiting = true
            let finish: (Value) -> Void = { value in
                guard waiting else { return }
                waiting = false
                next.resume(returning: value)
            }
            ask(finish)
            DispatchQueue.main.asyncAfter(deadline: .now() + 5) { finish(missing) }
        }
    }

    private func outline() -> Int { meter.aside { drawn() } }

    private func drawn() -> Int {
        var made = Hasher()
        func add(_ layer: CALayer) {
            made.combine(layer.position.x)
            made.combine(layer.position.y)
            made.combine(layer.bounds.origin.x)
            made.combine(layer.bounds.origin.y)
            made.combine(layer.bounds.width)
            made.combine(layer.bounds.height)
            made.combine(layer.opacity)
            for part in layer.sublayers ?? [] { add(part) }
        }
        add(window.layer.presentation() ?? window.layer)
        return made.finalize()
    }

    private func settle(_ limit: Double = 0.3) async {
        let end = Date(timeIntervalSinceNow: limit)
        var (seen, calm) = (outline(), 0)
        while calm < 4, Date() < end {
            await pause(0.016)
            let now = outline()
            calm = now == seen && Drawn.calls == 0 ? calm + 1 : 0
            seen = now
        }
    }

    private func views(_ view: UIView) -> [UIView] { meter.aside { inside(view) } }

    private func inside(_ view: UIView) -> [UIView] { [view] + view.subviews.flatMap { inside($0) } }

    private func reachable(_ view: UIView) -> Bool { meter.aside { pressable(view) } }

    private func pressable(_ view: UIView) -> Bool {
        let parts: [CGFloat] = [0.5, 0.25, 0.75]
        return parts.contains { part in
            let point = view.convert(CGPoint(x: view.bounds.width * part, y: view.bounds.midY), to: window)
            guard window.bounds.contains(point), let hit = window.hitTest(point, with: nil) else { return false }
            if hit === view || hit.isDescendant(of: view) { return true }
            guard view is TouchView, let words = hit as? ProseView, words.hold != nil else { return false }
            return view.convert(view.bounds, to: window).contains(words.convert(words.bounds, to: window))
        }
    }

    private func finger(_ view: TouchView, _ tag: String) -> TouchView {
        let frame = view.convert(view.bounds, to: window)
        for part in [0.5, 0.25, 0.75] {
            let point = view.convert(CGPoint(x: view.bounds.width * part, y: view.bounds.midY), to: window)
            guard let hit = window.hitTest(point, with: nil) as? TouchView, hit.hold != nil else { continue }
            if hit === view || tagged(hit.accessibilityIdentifier, tag) || hit is ProseView && frame.contains(hit.convert(hit.bounds, to: window)) { return hit }
        }
        return view
    }

    private func reveal(_ view: UIView) {
        meter.moved()
        var parent = view.superview
        while let next = parent {
            if let scroll = next as? UIScrollView {
                let place = view.convert(view.bounds, to: scroll).insetBy(dx: 0, dy: -80)
                if place.minY < scroll.contentOffset.y + scroll.adjustedContentInset.top { climb(scroll, place.minY - scroll.adjustedContentInset.top) }
                scroll.scrollRectToVisible(place, animated: false)
            }
            parent = next.superview
        }
    }

    private func tagged(_ found: String?, _ tag: String) -> Bool {
        if found == tag { return true }
        let parts = tag.split(separator: ":", maxSplits: 1).map(String.init)
        let prefixed = parts.count == 2 && ["menu", "open", "shortcut"].contains(parts[0])
        let start = prefixed ? "\(parts[0]):" : ""
        let words = prefixed ? parts[1] : tag
        return ["", "page", "button"].contains { found == start + Words.told(words, $0) }
    }

    private func touches(_ tag: String) -> [TouchView] {
        views(window).compactMap { $0 as? TouchView }.filter { tagged($0.accessibilityIdentifier, tag) && $0.enabled }
    }

    private func button(_ tag: String) -> TouchView? {
        let found = touches(tag)
        return found.last { reachable($0) } ?? found.last
    }

    private func shows(_ tag: String) -> Bool { button(tag).map { reachable($0) } ?? false }

    private func field(_ tag: String) -> UIView? {
        views(window).last { ($0 is UITextField || $0 is UITextView) && tagged($0.accessibilityIdentifier, tag) }
    }

    private func typed(_ tag: String) -> String? {
        let view = field(tag)
        return (view as? UITextField)?.text ?? (view as? UITextView)?.text
    }

    private var longest: UIScrollView? {
        views(window).compactMap { $0 as? UIScrollView }
            .filter { !($0 is UITextView) && $0.contentSize.height > $0.bounds.inset(by: $0.adjustedContentInset).height + 1 && reachable($0) }
            .max { $0.bounds.width * $0.bounds.height < $1.bounds.width * $1.bounds.height }
    }

    private var chatPage: UIScrollView? {
        let pages = views(window).compactMap { $0 as? UIScrollView }
        if let named = pages.first(where: { $0.accessibilityIdentifier == "history" }) ?? longest { return named }
        return pages.filter { !($0 is UITextView) }.max { $0.bounds.height < $1.bounds.height }
    }

    private func slide(_ page: UIScrollView, _ move: (CGFloat, CGFloat) -> CGFloat) {
        let top = -page.adjustedContentInset.top
        let end = page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height
        meter.moved()
        let goal = max(top, min(end, move(top, end)))
        climb(page, goal)
        page.setContentOffset(CGPoint(x: 0, y: goal), animated: false)
    }

    private func climb(_ page: UIScrollView, _ goal: CGFloat) {
        let step = min(35, (page.contentOffset.y - max(goal, -page.adjustedContentInset.top)) / 6)
        guard step > 10 else { return }
        for _ in 0..<6 { page.setContentOffset(CGPoint(x: page.contentOffset.x, y: page.contentOffset.y - step), animated: false) }
    }

    private func lift(_ page: UIScrollView, _ far: CGFloat) async {
        let from = page.contentOffset.y
        for _ in 0..<20 {
            slide(page) { _, _ in page.contentOffset.y - far / 20 }
            await pause(0.016)
        }
        say("Lifted from \(from) to \(page.contentOffset.y) of \(page.contentSize.height)")
    }

    private func hunt() {
        guard let page = longest else { return }
        slide(page) { top, end in page.contentOffset.y >= end - 1 ? top : page.contentOffset.y + page.bounds.height * 0.6 }
    }

    private func seek(_ tag: String, _ seconds: Int = 10) async {
        var next = Date(timeIntervalSinceNow: 0.4)
        let patience = Date(timeIntervalSinceNow: 3)
        var start = longest?.contentOffset.y
        let found = await wait("touch \(tag)", seconds) {
            guard let view = button(tag) else {
                if Date() >= next {
                    hunt()
                    next = Date(timeIntervalSinceNow: 0.2)
                }
                return false
            }
            if reachable(view) { return true }
            if Date() < patience {
                reveal(view)
            } else if Date() >= next {
                if let top = start, let page = longest { slide(page) { _, _ in top } } else { hunt() }
                start = nil
                next = Date(timeIntervalSinceNow: 0.2)
            }
            return reachable(view)
        }
        if !found, button(tag) == nil {
            let near = views(window).compactMap { ($0 as? TouchView)?.accessibilityIdentifier }.suffix(12)
            say("no \(tag), \(m.layers.stack.count) layers, locked \(m.locked), \(m.layers.notice.map { "\($0)" } ?? "no notice"), \(near)")
        }
        if !found, let view = button(tag) {
            let at = view.convert(view.bounds, to: window)
            var over = window.hitTest(CGPoint(x: at.midX, y: at.midY), with: nil)
            say("\(tag) at \(at)")
            while let next = over {
                say("  under \(type(of: next)) \(next.accessibilityIdentifier ?? "") \(next.convert(next.bounds, to: window))")
                over = next.superview
            }
            for part in stride(from: CGFloat(0.1), through: 0.9, by: 0.1) {
                let hit = window.hitTest(CGPoint(x: window.bounds.midX, y: window.bounds.height * part), with: nil)
                say("  hit at \(part) \(hit.map { "\(type(of: $0)) \($0.accessibilityIdentifier ?? "")" } ?? "nothing")")
            }
        }
    }

    private func arrive(_ tag: String) async {
        let end = Date(timeIntervalSinceNow: 3)
        while m.window.place.tabbed && m.layers.quiet && !shows(tag) && !shows("pane-list") && Date() < end { await pause(0.016) }
    }

    private func openPanes(_ tag: String) async {
        let inside = ["pane:", "pane-", "group:", "tab:", "tab-", "terminal-menu"].contains { tag.hasPrefix($0) }
        if inside { await arrive(tag) }
        if inside && tag != "pane-list" && !shows(tag) && m.layers.quiet && shows("pane-list") { await tap("pane-list") }
    }

    private func tap(_ tag: String, _ seconds: Int = 10) async {
        if ["配色", "タブを追加", "bots", "通知", "プロファイル", "設定", "browser-back", "browser-forward", "browser-external", "downloads", "browser-menu"].contains(tag) {
            await arrive(tag)
            if !shows(tag) && m.layers.quiet { await tap("app-menu") }
        }
        await openPanes(tag)
        await seek(tag, seconds)
        let found = button(tag)
        meter.begin("tap \(sort(tag))")
        found?.fire()
        await settle()
    }

    private func enter(_ tag: String, _ text: String, done: Bool = false) async {
        guard await wait("type into \(tag)", 10, { field(tag) != nil }) else { return }
        if let view = field(tag), !reachable(view) {
            reveal(view)
            await settle()
        }
        let found = field(tag)
        meter.begin("focus \(sort(tag))")
        found?.becomeFirstResponder()
        await settle()
        meter.begin("type into \(sort(tag))")
        if let view = field(tag) as? UITextField {
            view.text = text
            view.sendActions(for: .editingChanged)
            await settle(0.2)
            if done { _ = view.delegate?.textFieldShouldReturn?(view) }
        } else if let view = field(tag) as? UITextView {
            view.text = text
            view.delegate?.textViewDidChange?(view)
        }
        await settle()
    }

    private func compose(_ tag: String, _ text: String) async {
        await enter(tag, "")
        guard let view = field(tag) as? UITextView else { return flaw("type into \(tag)") }
        view.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0))
        view.delegate?.textViewDidChange?(view)
        await settle()
        check(view.markedTextRange != nil && view.text == text, "words being converted in \(tag)")
    }

    private func apart(_ tags: [String]) {
        let places = tags.compactMap { button($0)?.rect }
        check(places.count == tags.count, "buttons \(tags)")
        for (left, right) in zip(places, places.dropFirst()) { check(left.maxX <= right.minX + 0.1, "buttons over each other in \(tags): \(places)") }
    }

    private func holders(_ view: UIView) -> [UIView] { view.superview.map { [$0] + holders($0) } ?? [] }

    private func ends(_ name: String) {
        let floor = window.bounds.maxY - Dock.height - 30
        for page in views(window).compactMap({ $0 as? UIScrollView }) where !(page is UITextView) && page.contentSize.height > page.bounds.height {
            if holders(page).contains(where: { $0 is UIScrollView || $0 is WKWebView }) { continue }
            if page.contentSize.width > page.bounds.width + 0.5 { flaw("\(page.accessibilityIdentifier ?? "") in \(name) moves sideways, \(page.contentSize.width) in \(page.bounds.width)") }
            let inset = page.adjustedContentInset.bottom
            let last = page.convert(page.bounds, to: nil).maxY - inset
            let tag = page.accessibilityIdentifier ?? ""
            if m.layers.stack.isEmpty && !m.locked && m.window.place.kind != "terminal" && last > floor + 1 { flaw("end of \(tag) in \(name) at \(last), not \(floor)") }
            if inset < 1, !page.bottomEdgeEffect.isHidden { flaw("blurred end of \(tag) in \(name)") }
        }
    }

    private func spills(_ mark: String, _ name: String, sideways: [String] = []) {
        guard let inner = button(mark), let page = holders(inner).compactMap({ $0 as? UIScrollView }).last else { return flaw("page of \(mark) in \(name)") }
        let edge = window.bounds
        for view in views(page).compactMap({ $0 as? TouchView }) where view.enabled && !view.bounds.isEmpty {
            let tag = view.accessibilityIdentifier ?? ""
            if sideways.contains(where: { tag.hasPrefix($0) }) { continue }
            let at = view.convert(view.bounds, to: window)
            let sides = holders(view).compactMap { $0 as? UIScrollView }.map { $0.convert($0.bounds, to: window) } + [edge]
            if sides.contains(where: { at.minX < $0.minX - 1 || at.maxX > $0.maxX + 1 }) { flaw("\(tag) spills out of \(name) at \(at)") }
        }
    }

    private func capture(_ name: String) async {
        let wrote = UIResponder.writing != nil
        dismissKeyboard()
        m.layers.hush()
        if wrote { await pause(0.5) }
        await settle(wrote ? 0.4 : 0.9)
        ends(name)
        save(shot(), name)
        say("Captured \(name)")
    }

    private func shot() -> UIImage { meter.aside { photo() } }

    private func photo() -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 2
        return UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
    }

    private func save(_ image: UIImage, _ name: String) {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("screen-\(name).png")
        do { try meter.aside { image.pngData() }?.write(to: file) } catch { say("No picture \(name)") }
    }

    private func scroll(_ part: CGFloat) async {
        guard let page = longest else { return flaw("page to scroll") }
        slide(page) { _, end in end * part }
        await settle(0.4)
    }

    private func back() async {
        m.layers.back()
        await settle(0.4)
    }

    @discardableResult
    private func act(_ name: String, _ entries: [String: Any?] = [:]) async throws -> Record { try await m.send(edit(name, entries)) }

    private func put(_ kind: String, _ id: String, _ key: String, _ value: Any?) async throws {
        try await act("put", ["kind": kind, "id": id, "key": key, "value": value])
    }

    private func sheet(_ id: String) async -> Record { (try? await m.read(screen("task", ["id": id]))) ?? [:] }

    private func clock() async -> Record { (try? await m.send(native("clock"))) ?? [:] }

    private func setting(_ id: String) async throws -> Record {
        let pages = try await m.read(screen("settings", ["q": ""])).rows("pages")
        return pages.flatMap { $0.rows("sections") }.flatMap { $0.rows("rows") }.first { $0.selfID == id } ?? [:]
    }

    private func answering(_ how: String) throws -> Connection {
        let still = Connection("https://r5mt28.example/" + how, "default", provider: "custom")
        try m.stand(still)
        return still
    }

    func opened() async {
        await wait("foreground scene", 30) {
            guard let scene = window.windowScene, let delegate = scene.delegate as? SceneDelegate else { return false }
            return scene.activationState == .foregroundActive && delegate.window === window && window.isKeyWindow
        }
        await wait("dark appearance") { window.traitCollection.userInterfaceStyle == .dark }
        await wait("first page", 30) { shows("app-menu") && !m.shell.rows("bots").isEmpty }
        await wait("keyboard loaded before the first field") { Keyboard.ready }
        check(field("profile-name") == nil && UIResponder.writing == nil, "nothing to write after the keyboard was loaded")
    }

    private func profileAdded() async throws {
        let left = key
        await tap("プロファイル")
        await tap("profile-add")
        await enter("profile-name", "w4pz7h", done: true)
        guard await wait("new profile", 10, { m.profile != left && m.profiles[m.profile] == "w4pz7h" && !m.shell.rows("bots").isEmpty }) else { return }
        key = m.profile
        m.forgetProfile(left)
        await wait("dark appearance of a new profile") { window.traitCollection.userInterfaceStyle == .dark }
    }

    private func profileOnce() async throws {
        let before = Set(m.profiles.keys)
        m.addProfile("c7wq2n")
        m.addProfile("c7wq2n")
        await wait("profile added once") { m.profiles[m.profile] == "c7wq2n" && !m.shell.rows("bots").isEmpty }
        await settle()
        let made = Set(m.profiles.keys).subtracting(before)
        check(made == [m.profile], "profiles added by two presses, \(made.count)")
        for old in before.intersection([key]) { m.forgetProfile(old) }
        key = m.profile
    }

    private func keyOnce() async throws {
        m.settings("AccessKeys")
        await seek("key-add")
        let add = button("key-add")
        add?.fire()
        add?.fire()
        await wait("name of the key issued once") { field("key-name-input")?.isFirstResponder == true }
        check(await access("keys").count == 1, "keys issued by two presses")
    }

    private func lightTheme() async throws {
        try await act("theme", ["value": "system"])
        try await m.load()
        await wait("appearance of the device") { window.traitCollection.userInterfaceStyle == .dark }
        await tap("配色")
        await tap("menu:ライト")
        await wait("light appearance") { window.traitCollection.userInterfaceStyle == .light }
    }

    private func spaceAdded() async throws {
        await tap("メニュー")
        await tap("ワークスペースを追加")
        await enter("name", "j8r2vt", done: true)
        func made() -> Record? { m.shell.rows("workspaces").first { $0.text("name") == "j8r2vt" } }
        await wait("workspace") { made() != nil }
        guard let id = made()?.selfID else { throw Failure("workspace") }
        try await act("workspace_icon", ["id": id, "icon": "folder", "color": "blue"])
        try await m.load()
        await wait("icon of the workspace") { made()?.text("icon") == "folder" }
    }

    private func botAdded() async throws {
        await tap("メニュー")
        await tap("bot を追加")
        await enter("name", "x6dn3q", done: true)
        await wait("bot") { m.shell.rows("bots").contains { $0.text("name") == "x6dn3q" } }
    }

    private func taskAdded() async throws {
        m.window.go(Place())
        await tap("メニュー")
        await tap("space:" + space)
        await wait("workspace page") { m.window.place == Place("list", space) && !m.window.menu }
        await tap("fab")
        await enter("title-input", first)
        dismissKeyboard()
        await wait("task title") { await sheet(m.window.task).text("title") == first }
        check(m.window.task != task, "new task")
    }

    private func commentAdded() async throws {
        await openTask(task)
        await enter("composer", "何でも薄暗い")
        await tap("comment-send")
        await wait("comment") { line(await sheet(task).rows("timeline")).contains("何でも薄暗い") }
        let shown = await sheet(task)
        check(shown.text("title") == first && shown.obj("status").selfID == "in_process", "edited task")
    }

    private func furnish() async throws {
        try await act("description", ["id": task, "text": "## \(second)\n\n- \(first)\n- \(third)\n\n`r7a5s4`"])
        try await act("status", ["id": task, "status": "in_process"])
        try await act("priority", ["id": task, "value": 1])
        try await act("percent", ["id": task, "value": 40])
        try await act("estimate", ["id": task, "text": "90m"])
        try await act("add_label", ["id": task, "text": "k92cvb"])
        try await act("add_url", ["id": task, "text": "https://q7xk2mvp.example/p4yn8c"])
        try await act("date", ["id": task, "field": "start", "value": today()])
        try await act("date", ["id": task, "field": "due", "value": today(daysAhead(1)) + " 18:30"])
        part = try await act("subtask", ["id": task, "text": "どこで生れたか"]).selfID
        let person = try await act("make", ["kind": "person", "workspace": nil]).selfID
        try await put("person", person, "name", "w8dk3r")
        try await act("person", ["id": task, "person": person])
        late = try await act("add_task", ["scope": space, "title": second]).selfID
        let ahead = try await act("add_task", ["scope": space, "title": third]).selfID
        try await act("date", ["id": ahead, "field": "due", "value": today(daysAhead(6))])
        let closed = try await act("add_task", ["scope": space, "title": "何でも薄暗い"]).selfID
        try await act("status", ["id": closed, "status": "completed"])
        let review = try await act("comment", ["id": task, "body": third, "review": true]).selfID
        try await act("comment", ["id": task, "body": second, "reply": review])
        try await m.load()
    }

    func fresh() async throws {
        let left = key
        m.layers.hush()
        m.sorting = false
        if !Words.chosen.isEmpty { Words.choose("") }
        if Buttons.chosen != Buttons.standard { m.resize(Buttons.standard) }
        key = UUID().uuidString
        try await m.change(key, "k6cs3n")
        m.forgetProfile(left)
        try await forgetMirrors()
        try await act("theme", ["value": "light"])
        space = try await act("new_workspace").selfID
        try await act("rename_workspace", ["id": space, "text": "m5zx82"])
        bot = try await act("new_bot").selfID
        try await act("rename_bot", ["id": bot, "text": "5bep7f"])
        task = try await act("add_task", ["scope": space, "title": first]).selfID
        try await furnish()
        m.window.go(Place("list", space))
        await wait("list of the new profile") { m.profile == key && window.traitCollection.userInterfaceStyle == .light && button("task:" + task) != nil }
    }

    func tests() async throws -> [(String, @MainActor () async throws -> Void)] {
        var made: [(String, @MainActor () async throws -> Void)] = [
            ("new profile", profileAdded), ("profile added once", profileOnce), ("light theme", lightTheme), ("new workspace", spaceAdded), ("new bot", botAdded), ("new task", taskAdded), ("new comment", commentAdded),
            ("title kept by the close", titleKept), ("comment kept by the close", commentKept), ("long task", longTask), ("sought comment", soughtComment), ("bot by romaji", botByRomaji),
            ("unfinished text dropped", leftDropped), ("unfinished task", leftTask), ("unfinished workspace", leftSpace), ("unfinished links", leftLinks), ("open workspace deleted", openSpaceDeleted),
            ("new artifact", artifactAdded), ("written artifact", artifactWritten), ("artifact page", artifactShown), ("tone of an artifact", artifactTone), ("answer to an artifact", artifactAnswer), ("page of an artifact saved", artifactSnapshot),
            ("draft on an artifact", artifactDraft), ("text written on an artifact", artifactSaved), ("request of an artifact", artifactAsks), ("certificate of an artifact", artifactCert),
            ("failed check", checkFailed), ("list of runs", runsListed),
            ("failure notice", noticeFailed),
            ("lock before a PC", pcLock), ("letters of a code", pcLetters), ("joining stopped", pcStopped), ("PC refused", pcRefused), ("PC accepted", pcAccepted),
            ("profile of a PC", mirrorShown), ("sync with a PC", mirrorSynced), ("PC that only shows", mirrorView), ("usage on a PC", mirrorUsage), ("model on a PC", mirrorModel),
            ("effort on a PC", mirrorEffort), ("service on a PC", mirrorService), ("server on a PC", mirrorServer), ("first service on a PC", mirrorFirstService),
            ("unsaved key for a PC", mirrorKeyKept), ("key on a PC", mirrorKey), ("custom service on a PC", mirrorCustom), ("GitHub on a PC", mirrorGithub),
            ("switch of a PC", mirrorSwitch), ("plugin on a PC", mirrorPlugin), ("plugin from a URL", mirrorPluginFetched), ("updated plugin", mirrorPluginUpdated), ("messages of a PC", turnsShown), ("picture of a PC", turnsPicture), ("deleted task of a PC", turnsDeleted),
            ("agent of a PC in a chat", turnsAgent), ("sign-in on a PC", signInOnPc), ("away from a PC", mirrorAway), ("PC opened again after a rest", mirrorRested), ("PC without a lock", mirrorBare), ("PC without a lock left", mirrorBareLeft),
            ("own name of a PC", mirrorName), ("name of a PC again", mirrorNameBack), ("locked PC", mirrorLocked), ("PC without the lock of the phone", mirrorUnguarded),
            ("dropped PC", mirrorDropped), ("profile taken from a PC", takeDone), ("profile left on a PC", takeRefused), ("stopped take", takeStopped), ("take after a lost connection", takeAgain), ("drafts beside a PC", mirrorDrafts),
            ("renamed PC", pcName), ("removed PC", pcRemoved), ("places of a PC", pcPlaces), ("row of the PC", pcRow), ("page in an empty row of a PC", pcFirstPage), ("typing on a PC", pcTyped), ("typing over the keyboard", pcAboveKeyboard), ("pasting on a PC", pcPasteOffered), ("clicking on a PC", pcClicked), ("scrolled PC", pcScrolled), ("zoomed PC", pcZoomed), ("PC that returns", pcCut),
            ("Ctrl on a PC", pcCtrl), ("held keys on a PC", pcHeldKeys), ("restarted PC terminal", pcRestarted), ("PC terminal in two tabs", pcTwin), ("ended PC terminal", pcEnded), ("PC terminal in the background", pcBackground),
            ("command on a PC", pcAllowed), ("question in a closed tab", pcAskedInClosedTab), ("question of a shortcut", pcAskedByShortcut), ("routine on a PC", pcRoutine),
            ("question in a left profile", pcAskedInLeftProfile), ("shell of a PC", pcShell), ("GitHub account of a PC", pcGithub), ("page left while it opens", pageLeft), ("message over the lock", keptOverLock),
            ("chosen agent", agentChosen), ("answer of an agent", agentAnswer), ("stopped agent", agentStopped), ("refused agent", agentRefused),
            ("chosen calendar", calendarChosen), ("event of a calendar", calendarEvent), ("round of a calendar", calendarRound), ("calendar let go", calendarLeft), ("calendar picked again", calendarPickedAgain),
            ("task from start to end", taskFromStartToEnd), ("parts of a task", partsOfATask), ("calendar that follows", calendarFollows), ("reminders that follow", remindersFollow), ("events of new tasks", eventsOfNewTasks), ("renamed reminders", remindersRenamed), ("reminders on return", remindersOnReturn), ("chats deleted", chatsDeleted), ("tasks changed together", tasksChangedTogether), ("pin and review", pinAndReview), ("tasks exported and imported", tasksExportedAndImported),
            ("rows of the links", linkRows),
            ("menu page", menuPage), ("last row of the menu", menuEnd), ("home page", homePage), ("list page", listPage), ("newest comment", newestComment),
            ("hidden column", hiddenColumn), ("resolved review", resolvedReview), ("list search", listSearch), ("stats", statsPage),
            ("pane in this window", paneHere), ("pane of the chats", paneChats), ("picture of a shake", shaken),
            ("dock without typing", dockUntyped), ("dock stops", dockStops), ("dock menu", dockMenu), ("dock sync", dockSync), ("dock task", dockTask), ("dock keyboard", dockKeyboard),
            ("dock terminal", dockTerminal), ("sort stops", sortStops), ("sort new bot", sortBot), ("sort names", sortNames), ("sort by moving", sortMoves), ("sort beside", sortBeside),
            ("sort page", sortPage), ("earlier pins", earlierPins), ("every stop", everyStop), ("dock window", dockWindow), ("dock choices", dockChoices), ("dock home off", dockHomeOff),
            ("pinned rows", pinnedRows), ("pin taken off", pinOff), ("bots all pinned", pinnedAll),
            ("detail top", detailTop), ("detail middle", detailMiddle), ("detail end", detailEnd), ("detail status", detailStatus), ("detail places", detailPlaces), ("detail places large", detailPlacesLarge), ("detail due", detailDue), ("detail history", detailHistory),
            ("undo bot", undoBot), ("undo file", undoFile), ("open picture", openPicture), ("open file by its link", openLinkedFile), ("undo by the menu", { [self] in try await undoStatus { m.headerMenu(.zero) } }),
            ("undo by the key", { [self] in try await undoStatus { m.shortcut("元に戻す") } }), ("rows upside down", rowsTurned), ("pick every row", pickAll), ("redo", redo),
            ("notice page", noticePage), ("notice row", noticeRow), ("badge of the header", headerBadge), ("pressed notification", noticePressed), ("notification behind the lock", noticeLocked),
            ("timer", { [self] in try await clockPage("timer", "running") }), ("pomodoro", { [self] in try await clockPage("pomodoro", "active") }), ("worked time", clockTip), ("clock sounds", clockSounds), ("music that is not there", musicAbsent), ("live activity", liveActivity),
            ("settings pages", settingsPages), ("settings scroll", settingsScroll), ("settings jumps stay level", settingsJumps), ("settings under the finger", settingsUnderFinger), ("settings search", settingsSearch),
            ("saved theme", themeSaved), ("scene", scenePage), ("text zoom", textZoom),
            ("smaller text", { [self] in try await zoomStep("縮小", "110") }), ("fonts", fonts), ("larger text", { [self] in try await zoomStep("拡大", "125") }),
            ("key name", keyName), ("key issued once", keyOnce), ("key name put back", keyNamePutBack), ("key name brought back", keyNameBroughtBack), ("key hours", keyHours), ("key expiry", keyExpiry), ("key days", keyDays), ("key revoked", keyRevoked), ("keyless rule", keylessRule),
            ("changed key", keyChanged), ("keys to go", keyGoes),
            ("tab choices", tabChoices), ("new tab", tabNew), ("menu pull", tabPulls), ("tab name", tabNames), ("restored tabs", tabsRestored),
            ("short pull of a picked list", pullPicked), ("short pull", pullShort), ("pull back", pullBack), ("flick forward", pullFlick), ("flick cancels", pullCancelled),
            ("short pull of a dialog", dialogShort), ("dialog pull", dialogPull), ("dialog pull with words", dialogKept), ("called skill", calledSkill), ("imported skill", importedSkill),
            ("window in the menu", menuWindow), ("window chosen", menuWindowChosen), ("window closed", menuWindowClosed), ("window from the menu", menuWindowNew),
            ("star", starred), ("light glass", lightGlass), ("dark theme", darkTheme), ("dark home", darkHome), ("dark detail", darkDetail), ("dark chat", darkChat), ("dark settings", darkSettings),
            ("form behind the lock", form), ("short leave", leaveShort), ("long leave", leaveLong), ("lock by hand", leaveByHand), ("lock of another profile", leaveProfile),
            ("key of a service", bare), ("automatic update", autoUpdate), ("version on its button", versionButton), ("work in the app", pulseOnce),
            ("conditions", conditions), ("forward", forward), ("columns", columns), ("glass", glass), ("quote", quote), ("tracked", tracked), ("history", history),
            ("sync", sync), ("calendars", calendars), ("faults", faults),
            ("model of a bot", chatModel), ("answer", chatAnswer), ("next message", nextMessage), ("chats", chatList), ("chats folded", chatsFolded), ("steady chat", chatSteady), ("converted words", chatConverted), ("glass while typing", typedGlass),
            ("mark of running alone", chatAuto), ("settings of a bot", chatSettings), ("routine", chatRoutine), ("buttons while thinking", heldButtons), ("message taken back", heldTakenBack),
            ("message sent now", heldNow), ("new chat while thinking", heldBehind), ("message in its own thread", heldApart), ("menu to attach", attachMenu), ("attached files", attachedFiles), ("chosen chat after a restart", chatRestored),
            ("allowed change", allowed), ("refused change", refused), ("offer", offer), ("chosen offer", offerChosen), ("narrowed list", arranged),
            ("chat of a deleted bot", deletedBot), ("reaction", reaction), ("chosen reaction", reactionChosen), ("answer under a reaction", answerUnderReaction), ("heard reaction", reactionHeard), ("rewritten message", rewritten),
            ("end of a long chat", longChat), ("chat glides to the end", glides), ("thread", threaded), ("thread draft kept by position", threadDraft), ("first message", firstMessage), ("first message with a file", firstMessageWithFile), ("answer being written", writing), ("models of chats", modelsOfChats),
            ("words to select", selectWords), ("group of services", serviceGroup), ("every service", everyService), ("language kept", languageKept), ("size of the buttons", buttonSizes), ("icons before their screen", iconsReady), ("leaps", leaps), ("late contents", lateContents), ("record unfolded", recordUnfolded), ("bot opened", botOpened), ("service without a key", serviceUnset), ("key kept without models", keyWithoutModels), ("terminal of a task", terminalOfTask), ("gh in the terminal", terminalGh), ("terminal panes", terminalPanes), ("page beside a terminal", pageBesideTerminal),
            ("group of terminals", groupFilled), ("folded group", groupFolded), ("closed group", groupClosed), ("ended terminal", terminalEnded), ("browser page", browserPage), ("clock over a page", browserClock),
            ("held links", browserLinks), ("words in a page", browserFind), ("translated page", browserTranslation), ("downloads", downloads), ("cleared downloads", downloadsCleared),
            ("shortcut", shortcutAnswer), ("long shortcut", shortcutLong), ("shortcut behind other apps", shortcutBehind), ("change by a shortcut", shortcutProposal), ("shortcut behind the lock", shortcutLocked),
            ("lock", lock), ("profiles", profiles),
            ("saved connection", connectionSaved), ("plan of an account", accountPlan), ("account of a job", accountJob), ("job without the plan", jobWithoutPlan), ("model search", modelSearch), ("sheet of models", modelSheet), ("chosen server", serverChosen), ("promo of the AI", promo), ("promo with the agents of the PC", promoAgents),
            ("first look", firstLook), ("first look after the promo", firstLookAfterPromo), ("tutorial", tutorial),
        ]
        for place in [Place("bot", bot), Place("chats"), Place("timer"), Place()] {
            made.append(("still dock on \(place.kind)", { [self] in try await dockStill(place.kind == "bot" ? Place("bot", bot) : place) }))
        }
        for row in dockRows().map(\.0) { made.append(("dock row \(row)", { [self] in try await dockRow(row) })) }
        for count in 1...3 { made.append(("pinned bot \(count)", { [self] in try await pinnedBot(count) })) }
        for name in pageNames { made.append(("settings \(name)", { [self] in try await settingsPage(name) })) }
        for (section, control) in [("AiBots", "bot-add"), ("People", "person-add"), ("Sync", "peer-scope"), ("Lock", "lock:on"), ("Plugins", "plugins-reload")] {
            made.append(("settings at \(section)", { [self] in
                m.settings(section)
                await seek(control)
            }))
        }
        for name in ["home", "list", "task", "bot", "menu", "timer", "pomodoro", "settings", "stats", "notices", "history", "icons"] { made.append(("scroll of \(name)", { [self] in try await rolled(name) })) }
        for (x, y) in [(CGFloat(21), CGFloat(0)), (0, 18), (0, -18)] { made.append(("bin pressed at \(x), \(y)", { [self] in try await binPressed(x, y) })) }
        for section in try await m.read(screen("settings", ["q": ""])).rows("pages").flatMap({ $0.rows("sections") }).map(\.selfID) {
            made.append(("press \(section)", { [self] in try await press(section) }))
        }
        return made + [("pressed settings", pressedEnough), ("basis of the stats", statsBasis), ("crowded list", crowdedList)]
    }

    private func menuPage() async throws {
        await tap("メニュー")
        await wait("menu") { m.window.menu }
        await capture("menu")
    }

    private func menuEnd() async throws {
        await tap("メニュー")
        await wait("menu") { m.window.menu }
        let root = window.rootViewController
        root?.additionalSafeAreaInsets.top = 420
        await settle(0.7)
        await tap("bot:" + bot)
        await wait("last row of the menu") { m.window.place.kind == "bot" }
        root?.additionalSafeAreaInsets.top = 0
    }

    private func homePage() async throws {
        await tap("メニュー")
        await tap("ホーム")
        await wait("home") { m.window.place == Place() }
        await seek("card:" + space)
        let card = button("card:" + space).map { $0.convert($0.bounds, to: window) } ?? .zero
        check(card.width > 0 && abs(card.minX - (window.bounds.width - card.maxX)) < 1.5, "room beside the card \(card)")
        await capture("home")
        let cards = views(window).compactMap { $0 as? TouchView }.filter { $0.accessibilityIdentifier?.hasPrefix("card:") == true }.map { $0.convert($0.bounds, to: window).maxY }
        plain("one colour behind the home page", under: cards.max() ?? card.maxY)
        shaded(card, "shadow under the card")
        await seek("due:" + task)
    }

    private func listPage() async throws {
        m.window.go(Place())
        await tap("card:" + space)
        await wait("list") { m.window.place == Place("list", space) }
        await capture("list")
        await seek("task:" + task)
    }

    private func newestComment() async throws {
        await tap("comments:" + task)
        await wait("newest comment from the list") { m.window.task == task && !m.window.comment.isEmpty }
        await tap("detail-close")
        await wait("closed task") { m.window.task.isEmpty }
    }

    private func hiddenColumn() async throws {
        await hold("due:" + task)
        await tap("menu:この列を隠す")
        await wait("hidden column") { button("due:" + task) == nil }
        await seek("status:" + task)
        try await act("column", ["id": "due", "hidden": false])
        try await m.load()
        await seek("due:" + task)
    }

    private func resolvedReview() async throws {
        m.window.go(Place())
        await wait("page before the list") { button("comments:" + task) == nil && button("card:" + space) != nil }
        let review = try await act("comment", ["id": task, "body": "q7xk2m", "review": true]).selfID
        try await act("resolve_comment", ["id": review, "on": true])
        try await m.load()
        await tap("card:" + space)
        await tap("comments:" + task)
        await wait("newest comment in a resolved review") { m.window.comment == review && button("reply:" + review) != nil }
    }

    private func listSearch() async throws {
        await enter("list-search", "生れた")
        await wait("typed search") { m.window.query(space).text("q") == "生れた" && typed("list-search") == "生れた" }
        await seek("task:" + part)
        await wait("search") { !shows("task:" + task) }
        await enter("list-search", "")
        await seek("task:" + task)
    }

    private func statsPage() async throws {
        await tap("統計")
        await capture("stats")
    }

    private func paneHere() async throws {
        m.pickPane()
        await enter("pane-search", "タイマー")
        await hold("menu:タイマー")
        await tap("menu:今のウィンドウで開く")
        await wait("pane in this window") { m.windows.count == 1 && m.window.place == Place("timer") }
    }

    private func paneChats() async throws {
        m.pickPane()
        await enter("pane-search", "会話の一覧")
        await capture("pane-chats")
        await hold("menu:会話の一覧")
        await tap("menu:今のウィンドウで開く")
        await wait("pane of the chats") { m.window.place == Place("chats") }
        await capture("chats-pane")
    }

    private func dockUntyped() async throws {
        if await !wait("stop of the list", 10, { docked == .tasks }) { say("Dock \(views(window).filter { $0.accessibilityIdentifier == "dock" }.map { $0.convert($0.bounds, to: window) }), writing \(String(describing: UIResponder.writing))") }
        let gone = CGRect(x: 0, y: window.bounds.maxY, width: window.bounds.width, height: 0)
        NotificationCenter.default.post(name: UIResponder.keyboardWillShowNotification, object: nil, userInfo: [
            UIResponder.keyboardAnimationDurationUserInfoKey: 0.1, UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: gone),
        ])
        await pause(1.5)
        await wait("dock back when nothing is being typed") { docked == .tasks }
        check(stops?.items?.map(\.title) == ["タスク", "bot", "その他"], "names of the stops")
    }

    private func spots() async -> [CGRect] {
        await wait("stop of the list") { docked == .tasks }
        await settle(0.4)
        return places
    }

    private func dockStill(_ place: Place) async throws {
        let seen = await spots()
        m.window.go(place)
        await still(place.kind, seen)
    }

    private func dockStops() async throws {
        await choose(.bots)
        await wait("bot from the dock") { m.window.place.kind == "bot" && docked == .bots }
        await choose(.tasks)
        await wait("back to the same list") { m.window.place == Place("list", space) }
    }

    private func dockMenu() async throws {
        let seen = await spots()
        await choose(.more)
        await wait("menu from the dock") { m.window.menu && docked == .more }
        await still("menu", seen)
        await choose(.more)
        await wait("closed menu") { !m.window.menu && docked == .tasks }
    }

    private func dockSync() async throws {
        await tap("プロファイル")
        await tap("profile-sync")
        await wait("sync from the profiles") { !m.layers.stack.isEmpty && !shows("profile-sync") }
        await rest()
        await wait("stop after the settings") { docked == .tasks }
    }

    private func dockTask() async throws {
        let seen = await spots()
        await tap("task:" + task)
        await still("task", seen)
        await choose(.tasks)
        await wait("task closed from the dock") { m.window.task.isEmpty && m.window.place == Place("list", space) }
        await pause(0.4)
        settled("glass of the dock")
        if let page = longest {
            check(page.adjustedContentInset.bottom >= Dock.height && page.convert(page.bounds, to: window).maxY == window.bounds.maxY, "list under the dock")
        }
    }

    private func dockKeyboard() async throws {
        await wait("search of the list") { field("list-search") != nil }
        field("list-search")?.becomeFirstResponder()
        await wait("dock hidden by the keyboard") { docked == nil }
        dismissKeyboard()
        await wait("dock after the keyboard") { docked != nil }
        await pause(0.4)
        settled("dock back in place after the keyboard")
    }

    private func dockTerminal() async throws {
        m.window.go(Place("terminal"))
        await wait("dock on the terminal") { docked != nil && field("terminal-input") != nil }
        await pause(0.4)
        settled("dock in place on the terminal")
        let input = field("terminal-input").map { $0.convert($0.bounds, to: window) } ?? .zero
        check(input.height > 0 && input.maxY <= window.bounds.maxY - Dock.height, "terminal input above the dock: \(input)")
        m.window.go(Place())
        await wait("home after the terminal") { docked != nil && m.window.place == Place() }
        await choose(.tasks)
        check(m.window.place == Place(), "home from the dock")
        m.window.go(Place("list", space))
        await wait("list after the dock") { m.window.place == Place("list", space) }
    }

    private func sortStops() async throws {
        let place = m.window.place
        m.sorting = true
        await wait("stops to sort") { shows("dock-off:dock:tasks") && shows("dock-off:dock:bots") && shows("dock-done") }
        check(button("dock-off:dock:more") == nil && button("fab") == nil, "the menu stays on the dock")
        await capture("dock-sorting")
        if let slot = m.lift.slots[0] {
            let bar = slot.insetBy(dx: -4, dy: -4)
            m.lift.lift(m, CGPoint(x: slot.midX, y: slot.midY), bar)
            m.lift.drag(m, CGPoint(x: slot.midX, y: 200), bar)
            check(m.lift.finger.at.y == 200 - Lift.raise, "held stop follows the finger above the dock")
            m.lift.drop(m)
        } else { check(false, "slot of the first stop") }
        await tap("dock-off:dock:tasks")
        await wait("asked before removing") { shows("confirm") }
        check(m.dock == [.tasks, .bots, .more], "still on the dock while asked")
        await tap("dialog-close")
        await wait("kept on the dock") { !shows("confirm") && m.dock == [.tasks, .bots, .more] }
        await tap("dock-off:dock:tasks")
        await tap("confirm")
        await wait("tasks off the dock") { m.dock == [.bots, .more] && m.dockKept() == m.dock }
        await tap("dock-done")
        await wait("sorted") { !m.sorting && button("dock-add") == nil && m.window.place == place }
    }

    private func sortBot() async throws {
        m.dock = [.bots, .more]
        m.sorting = true
        await tap("dock-add")
        await capture("dock-add")
        await tap("menu:タスク")
        await wait("tasks after the others") { m.dock == [.bots, .tasks, .more] }
        await tap("dock-add")
        await tap("menu:5bep7f")
        await wait("new bot on the dock") { m.dock == [.bots, .tasks, .bot(bot), .more] }
        m.sorting = false
    }

    private func sortNames() async throws {
        m.dock = [.bots, .tasks, .more]
        await wait("names in the new order") { stops?.items?.map(\.title) == ["bot", "タスク", "その他"] }
    }

    private func sortMoves() async throws {
        m.dock = [.bots, .tasks, .bot(bot), .more]
        m.moveStop(.more, to: 0)
        check(m.dock == [.more, .bots, .tasks, .bot(bot)] && m.dockKept() == m.dock, "moved stop")
        m.dock = [.bot("q7xk2m"), .tasks, .bots, .more]
        m.moveStop(.tasks, to: 1)
        check(m.dock == [.bot("q7xk2m"), .bots, .tasks, .more], "a bot out of sight keeps its place")
    }

    private func sortBeside() async throws {
        let place = m.window.place
        m.sorting = true
        await tap("dock-rest")
        await wait("sorted by a press beside the dock") { !m.sorting && m.window.place == place }
    }

    private func sortPage() async throws {
        m.sorting = true
        await settle()
        m.window.go(Place())
        await wait("sorted when the page changes") { !m.sorting }
        await wait("home after the sorting") { docked == .tasks }
    }

    private func earlierPins() async throws {
        UserDefaults.standard.set(["q7xk2m"], forKey: "pins." + key)
        UserDefaults.standard.removeObject(forKey: "dock." + key)
        check(m.dockKept() == [.tasks, .bots, .bot("q7xk2m"), .more], "stops from the earlier version")
        UserDefaults.standard.removeObject(forKey: "pins." + key)
    }

    private func dockRows() -> [(String, Stop)] {
        [
            ("window-new", .opener), ("ホーム", .place(Place())), ("通知", .notices), ("アーティファクト", .artifacts),
            ("すべてのタスク", .place(Place("list", "all"))), ("未所属", .place(Place("list", "unfiled"))), ("space:", .place(Place("list", space))),
        ]
    }

    private func dockRow(_ name: String) async throws {
        guard let stop = dockRows().first(where: { $0.0 == name })?.1 else { throw Failure(name) }
        let tag = name == "space:" ? name + space : name
        m.window.go(Place("timer"))
        await choose(.more)
        func row() -> TouchView? { touches(tag).last { $0.hold != nil && $0.bounds.width > 100 } }
        await wait("row of \(tag) in the menu") {
            guard let row = row() else { return false }
            if !reachable(row) { reveal(row) }
            return reachable(row)
        }
        row()?.fireHold()
        await settle()
        await tap("menu:下のタブに表示")
        await wait("\(tag) on the dock") { m.dock == [.tasks, .bots, stop, .more] && m.dockKept() == m.dock }
        await choose(stop)
        if case let .place(place) = stop {
            await wait("page of \(tag)") { m.window.place == place && docked == stop && !m.window.menu }
        } else {
            await wait("\(tag) from the dock") { !m.layers.stack.isEmpty }
        }
    }

    private func everyStop() async throws {
        m.window.menu = true
        let all: [Stop] = [.tasks, .bots] + dockRows().map(\.1) + [.more]
        m.dock = all
        check(m.dockKept() == all && m.stops.count == all.count && m.rolls, "every stop drawn")
        await capture("dock-menu-rows")
    }

    private func dockHomeOff() async throws {
        m.dock = [.tasks, .bots, .place(Place()), .more]
        await choose(.more)
        await hold("ホーム")
        await tap("menu:下のタブに表示")
        await wait("home off the dock") { !m.dock.contains(.place(Place())) }
    }

    private func dockWindow() async throws {
        m.window.go(Place("timer"))
        m.window.menu = true
        await hold("window:\(m.active)")
        await tap("menu:下のタブに表示")
        await wait("window on the dock") { m.dock.contains(.place(Place("timer"))) }
        m.dock = [.place(Place("timer")), .tasks, .more]
        m.window.go(Place("list", space))
        await choose(.place(Place("timer")))
        await wait("timer from the dock") { m.window.place == Place("timer") && docked == .place(Place("timer")) }
    }

    private func dockChoices() async throws {
        m.dock = [.more]
        m.sorting = true
        await tap("dock-add")
        for name in ["bot", "通知", "アーティファクト", "ホーム", "すべてのタスク", "未所属", "m5zx82", "5bep7f"] { await seek("menu:" + name) }
        await tap("menu:ホーム")
        await wait("home from the menu to add") { m.dock.contains(.place(Place())) }
        m.sorting = false
    }

    private func bots(_ count: Int) async throws -> [String] {
        var made: [String] = []
        for name in ["q7xk2m", "w8dk3r", "n4vz7p"].prefix(count) {
            let id = try await act("new_bot").selfID
            try await act("rename_bot", ["id": id, "text": name])
            made.append(id)
        }
        try await m.load()
        await wait("bots to pin") { made.allSatisfy { id in m.shell.rows("bots").contains { $0.selfID == id } } }
        return made
    }

    private func pinnedBot(_ count: Int) async throws {
        let main = m.base.text("mainBotId")
        let made = try await bots(count)
        let id = made[count - 1]
        m.dock = Mobile.usual(Array(made.dropLast()))
        await choose(.more)
        await tap("bot-menu:" + id)
        await tap("menu:下のタブに表示")
        await wait("pinned bot \(count)") { m.pins == made && m.dockKept() == m.dock }
        await choose(.bot(id))
        await wait("chat of the pinned bot \(count)") { m.window.place == Place("bot", id) && docked == .bot(id) }
        if count == 2 {
            check(stops?.items?.map(\.title) == ["タスク", "bot", "q7xk2m", "w8dk3r", "その他"], "names of the pinned bots")
            settled("glass of the dock with two bots")
        }
        await capture("dock-bots-\(count)")
        if m.rolls { check(inRow(.bot(id)), "selected bot in sight") }
        check(m.base.text("mainBotId") == main, "same main bot")
    }

    private func pinnedRows() async throws {
        let made = try await bots(3)
        m.dock = Mobile.usual(made)
        check(m.rolls, "row of the bots that rolls")
        await choose(.bot(made[0]))
        await wait("first pinned bot") { m.window.place == Place("bot", made[0]) && docked == .bot(made[0]) }
        await choose(.bots)
        await wait("bot without a stop") { m.window.place.kind == "bot" && docked == .bots && !made.contains(m.window.place.id) }
    }

    private func pinOff() async throws {
        let made = try await bots(3)
        m.dock = Mobile.usual(made)
        await choose(.bot(made[2]))
        await tap("bot-pill")
        await tap("menu:下のタブに表示")
        await wait("bot taken off the dock") { m.pins == Array(made.prefix(2)) && docked == .bots }
        await pause(0.4)
        settled("glass of the dock after the row")
    }

    private func pinnedAll() async throws {
        m.dock = Mobile.usual(m.shell.rows("bots").map(\.selfID))
        await choose(.bots)
        await wait("chats when every bot has a stop") { m.window.place.kind == "chats" && docked == .bots }
    }

    private func crowdedList() async throws {
        let room = try await act("new_workspace").selfID
        let long = try await act("add_task", ["scope": room, "title": "吾輩は猫である。名前はまだ無い。どこで生れたか頓と見当がつかぬ。"]).selfID
        for name in ["q7xk2mvp9d4trwz8", "b3nf6yhc1s5gjl0a", "u8e2kq4wm7xz9pvd"] {
            let person = try await act("make", ["kind": "person", "workspace": nil]).selfID
            try await put("person", person, "name", name)
            try await act("person", ["id": long, "person": person])
        }
        try await act("add_label", ["id": long, "text": "r4tq8zk2mw6vj1xn"])
        try await act("percent", ["id": long, "value": 40])
        try await act("date", ["id": long, "field": "due", "value": today(daysAhead(400))])
        for _ in 0..<20 { try await act("add_task", ["scope": room, "title": "名前はまだ無い。"]) }
        let zoom = try await setting("TextZoom").text("value")
        let cards = try await setting("Cards").text("value")
        let pair = try await act("add_task", ["scope": room, "title": "名前はまだ無い。"]).selfID
        for (on, size) in [("false", "100"), ("false", "150"), ("true", "100"), ("true", "150")] {
            try await put("settings", "", "Cards", on)
            try await put("settings", "", "TextZoom", size)
            try await m.load()
            m.window.go(Place("list", room))
            await seek("due:" + long)
            await settle(0.5)
            for _ in 0..<2 {
                if let page = longest { await lift(page, -page.contentSize.height) }
                await settle(0.5)
            }
            await seek("pick:" + pair)
            await settle(0.5)
            if let row = touches("task:" + pair).first, let page = holders(row).compactMap({ $0 as? UIScrollView }).first {
                await lift(page, window.bounds.midY - row.convert(row.bounds, to: window).midY)
                await settle(0.5)
            }
            let framed = touches("task:" + pair).first.map { $0.convert($0.bounds, to: window) } ?? .zero
            let rows: [TouchView] = views(window).compactMap { $0 as? TouchView }
                .filter { ($0.accessibilityIdentifier ?? "").hasPrefix("task:") && !$0.bounds.isEmpty }
            let frames: [CGRect] = rows.map { $0.convert($0.bounds, to: window) }.filter { window.bounds.intersects($0) }
            let near: CGFloat = frames
                .filter { $0.maxY <= framed.minY + 0.5 || $0.minY >= framed.maxY - 0.5 }
                .map { max(framed.minY - $0.maxY, $0.minY - framed.maxY) }.min() ?? -1
            if !(on == "true" ? near > 2 : near >= -0.5 && near < 2) || touches("task:" + pair).count != 1 {
                let copies: [CGRect] = touches("task:" + pair).map { $0.convert($0.bounds, to: window) }
                say("copies of the row at \(size) with cards \(on): \(copies)")
                for row in rows { say("  row \(row.accessibilityIdentifier ?? "") at \(row.convert(row.bounds, to: window)), shown \(reachable(row))") }
            }
            check(on == "true" ? near > 2 : near >= -0.5 && near < 2, "room between rows with cards \(on): \(near)")
            await seek("due:" + long)
            await settle(0.5)
            spills("due:" + long, "crowded list at \(size)", sideways: ["filter:", "clear:"])
            ends("crowded list at \(size)")
            await seek("quick-status")
            for _ in 0..<3 {
                if let page = longest { slide(page) { _, end in end } }
                await settle(0.5)
            }
            let row = field("quick-add").map { $0.convert($0.bounds, to: window) } ?? .zero
            let controls = button("filter:status").map { $0.convert($0.bounds, to: window) } ?? .zero
            check(row.height > 0 && row.maxY <= controls.minY, "last row above the controls at \(size): \(row) \(controls)")
            field("list-search")?.becomeFirstResponder()
            await wait("dock hidden by the keyboard of the list") { docked == nil }
            await pause(0.4)
            let search = field("list-search").map { $0.convert($0.bounds, to: window) } ?? .zero
            check(search.height > 0 && search.maxY <= (Footing.shared.top ?? window.bounds.maxY), "search above the keyboard at \(size): \(search)")
            dismissKeyboard()
            await wait("dock after the keyboard of the list") { docked != nil }
        }
        try await put("settings", "", "TextZoom", "125")
        try await m.load()
        await seek("list-tab:open")
        await settle(0.5)
        let tabs: [TouchView] = views(window).compactMap { $0 as? TouchView }.filter { ($0.accessibilityIdentifier ?? "").hasPrefix("list-tab:") && !$0.bounds.isEmpty }
        let tops: Set<CGFloat> = Set(tabs.map { $0.rect.minY.rounded() })
        check(tabs.count > 1 && tops.count == 1, "tabs of the list in one row with larger text: \(tops)")
        try await put("settings", "", "TextZoom", zoom)
        try await put("settings", "", "Cards", cards)
        try await m.load()
    }

    private func tapTitle(_ id: String) async {
        await seek("pick:" + id)
        guard let box = button("pick:" + id) else { return }
        let at = box.convert(box.bounds, to: window)
        let row = window.hitTest(CGPoint(x: at.maxX + 24, y: at.midY), with: nil) as? TouchView
        check(tagged(row?.accessibilityIdentifier, "task:" + id), "title of task:\(id)")
        meter.begin("tap task:#")
        row?.fire()
        await settle()
    }

    private func openTask(_ id: String) async {
        m.window.task = id
        await wait("task page") { shows("detail-close") }
        await settle()
    }

    private func detailTop() async throws {
        await tap("task:" + task)
        await wait("task page") { shows("detail-close") }
        await capture("detail")
        await feels("sheet closes", most: 48) { await tap("detail-close") }
        await wait("closed task") { m.window.task.isEmpty }
    }

    private func detailMiddle() async throws {
        await openTask(task)
        await scroll(0.5)
        await capture("detail-2")
    }

    private func detailEnd() async throws {
        await openTask(task)
        guard await wait("comment box", 10, { field("composer") != nil }), let box = field("composer") else { return }
        reveal(box)
        await settle()
        await capture("comments")
    }

    private func detailPlaces() async throws {
        await openTask(task)
        guard await wait("place of the task", 3, { button("move") != nil && button("p-status") != nil }), let move = button("move"), let cell = button("p-status") else { return }
        reveal(move)
        await settle()
        if let page = holders(move).compactMap({ $0 as? UIScrollView }).first {
            await lift(page, window.bounds.midY - move.convert(move.bounds, to: window).midY)
            await settle()
        }
        let at = move.convert(move.bounds, to: window)
        let left = cell.convert(cell.bounds, to: window).minX - s(2) - u(96)
        let name = inkMiddle(CGRect(x: left, y: at.midY - u(16), width: u(96), height: u(32)))
        check(name.map { abs($0 - at.midY) <= 2 } == true, "name of a property beside its value \(name ?? -1) \(at.midY)")
    }

    private func detailPlacesLarge() async throws {
        guard #available(iOS 17, *), let stage = m.stage else { return }
        stage.traitOverrides.preferredContentSizeCategory = .accessibilityMedium
        defer { stage.traitOverrides.remove(UITraitPreferredContentSizeCategory.self) }
        guard await wait("large letters", 3, { Look.big }) else { return }
        try await detailPlaces()
    }

    private func inkMiddle(_ area: CGRect) -> CGFloat? {
        let image = shot()
        let whole = CGRect(x: area.minX * image.scale, y: area.minY * image.scale, width: area.width * image.scale, height: area.height * image.scale)
        guard let part = image.cgImage?.cropping(to: whole) else { return nil }
        let (wide, tall) = (part.width, part.height)
        var bytes = [UInt8](repeating: 0, count: wide * tall * 4)
        bytes.withUnsafeMutableBytes { raw in
            let paper = CGContext(data: raw.baseAddress, width: wide, height: tall, bitsPerComponent: 8, bytesPerRow: wide * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            paper?.draw(part, in: CGRect(x: 0, y: 0, width: wide, height: tall))
        }
        let inked = (0..<tall).filter { row in
            let edge = row * wide * 4
            return (1..<wide).contains { column in (0..<3).contains { abs(Int(bytes[edge + column * 4 + $0]) - Int(bytes[edge + $0])) > 60 } }
        }
        guard let top = inked.first, let bottom = inked.last else { return nil }
        return area.minY + CGFloat(top + bottom + 1) / 2 / image.scale
    }

    private func detailStatus() async throws {
        await openTask(task)
        await tap("p-status")
        await tap("menu:コメントを付けて変更…")
        await capture("status")
    }

    private func detailDue() async throws {
        await openTask(task)
        await tap("p-due")
        await capture("date")
        let day = today(daysAhead(2))
        await tap("day:" + day)
        await wait("picked day") { await sheet(task).rows("props").first { $0.selfID == "due" }?.text("value").hasPrefix(day) == true }
    }

    private func detailHistory() async throws {
        await openTask(task)
        m.history(task)
        await capture("history")
    }

    private func undoBot() async throws {
        func kept() -> Bool { m.shell.rows("bots").contains { $0.selfID == bot } }
        m.act("delete_bot", ["id": bot])
        await wait("deleted bot") { !kept() }
        m.undo()
        await wait("bot that came back") { kept() }
    }

    private func attach(_ data: Data, _ name: String) async throws -> String {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(name)
        try data.write(to: file)
        let made = try await m.send(native("attach", ["id": late, "path": file.path, "schedule": false])).selfID
        try await m.load()
        return made
    }

    private func undoFile() async throws {
        let file = try await attach(Data(second.utf8), "g3k4v.txt")
        await openTask(late)
        await tap("file-delete:g3k4v.txt")
        await wait("deleted file") { await sheet(late).rows("files").isEmpty }
        m.undo()
        await wait("file that came back") { await sheet(late).rows("files").map(\.selfID) == [file] }
    }

    private func openPicture() async throws {
        let file = try await attach(Data(second.utf8), "g3k4v.txt")
        let drawn = UIGraphicsImageRenderer(size: CGSize(width: 320, height: 200)).pngData { UIColor.systemTeal.setFill(); $0.fill(CGRect(x: 0, y: 0, width: 320, height: 200)) }
        let picture = try await attach(drawn, "m5r8xc.png")
        await openTask(late)
        await hold("picture:\(picture)")
        await tap("menu:ほかのアプリで開く")
        await wait("sheet that opens a picture of a task in another app") { window.rootViewController?.presentedViewController is UIActivityViewController }
        window.rootViewController?.dismiss(animated: false)
        await wait("sheet of the picture closed") { window.rootViewController?.presentedViewController == nil }
        await tap("file-delete:m5r8xc.png")
        await wait("deleted picture") { await sheet(late).rows("files").map(\.selfID) == [file] }
    }

    private func openLinkedFile() async throws {
        let file = try await attach(Data(second.utf8), "g3k4v.txt")
        try await act("comment", ["id": late, "body": "[g3k4v.txt](malakt-mahoz://attachment/\(file))", "review": false])
        try await m.load()
        await openTask(late)
        func link() -> ProseView? { views(window).compactMap { $0 as? ProseView }.last { $0.accessibilityLabel == "g3k4v.txt" } }
        await wait("link to a file") { link() != nil }
        guard let link = link() else { return }
        if !reachable(link) { reveal(link) }
        await settle()
        check(reachable(link), "link to a file in sight")
        check(link.picked(CGPoint(x: min(link.bounds.midX, 20), y: link.bounds.midY)), "press on the link to a file")
        await wait("file opened by its link") { window.rootViewController?.presentedViewController is QLPreviewController }
        let page = window.rootViewController?.presentedViewController as? QLPreviewController
        let shown = page.flatMap { $0.dataSource?.previewController($0, previewItemAt: 0) as? URL }
        check(shown?.lastPathComponent == "g3k4v.txt", "name of the opened file")
        check(shown.flatMap { try? Data(contentsOf: $0) } == Data(second.utf8), "text of the opened file")
        window.rootViewController?.dismiss(animated: false)
        await wait("opened file closed") { window.rootViewController?.presentedViewController == nil }
    }

    private func undoStatus(_ again: () -> Void) async throws {
        let before = await sheet(late).obj("status").selfID
        m.act("status", ["id": late, "status": "in_process"])
        await wait("changed status") { await sheet(late).obj("status").selfID == "in_process" }
        again()
        if !m.layers.stack.isEmpty {
            await tap("menu:元に戻す")
            await tap("confirm")
        }
        await wait("status that came back") { await sheet(late).obj("status").selfID == before }
    }

    private func visible() async -> [String] {
        let shown = try? await m.read(screen("list", ["scope": space]).merged(m.window.query(space)))
        return shown?.strings("visible") ?? []
    }

    private func rowsTurned() async throws {
        m.window.ask(space, ["sort": 4])
        await wait("rows by title") { await visible().count > 1 }
        let up = await visible()
        await tap("filter:sort")
        await tap("menu:降順")
        await wait("rows upside down") { await visible() != up }
        await tap("filter:priority")
        await tap("menu:高")
        await wait("priority chosen") { button("clear:優先度") != nil }
        await tap("clear:優先度")
        await wait("priority cleared") { button("clear:優先度") == nil }
    }

    private func pickAll() async throws {
        let all = await visible()
        m.window.picked = [all.first ?? ""]
        await tap("pick-all")
        await wait("every row picked") { all.count > 1 && Set(m.window.picked) == Set(all) }
    }

    private func redo() async throws {
        let title = await sheet(late).text("title")
        try await act("title", ["id": late, "text": "h6zm9r"])
        m.act("undo")
        await wait("title before") { await sheet(late).text("title") == title }
        m.headerMenu(.zero)
        await tap("menu:やり直す")
        await tap("confirm")
        await wait("title again") { await sheet(late).text("title") == "h6zm9r" }
    }

    private func noticed() async throws -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd HH:mm"
        try await act("date", ["id": late, "field": "due", "value": format.string(from: Date())])
        m.refresh()
        await wait("due notice") { m.shell.int("unread") > 0 }
        guard let notice = try await m.read(screen("notices")).rows("rows").first?.selfID else { throw Failure("notice") }
        return notice
    }

    private func noticePage() async throws {
        let notice = try await noticed()
        await tap("通知")
        await seek("notice:" + notice)
        await capture("notices")
    }

    private func headerBadge() async throws {
        _ = try await noticed()
        let chosen = Buttons.chosen
        defer { m.resize(chosen) }
        m.resize(Buttons.sizes.last ?? chosen)
        m.window.go(Place("list", space))
        await settle(0.5)
        await wait("whole badge of the header") { badged("app-menu") }
    }

    private func badged(_ tag: String) -> Bool {
        guard let view = button(tag) else { return false }
        let at = view.convert(view.bounds, to: window).insetBy(dx: -8, dy: -8)
        let image = shot()
        let area = CGRect(x: at.minX * image.scale, y: at.minY * image.scale, width: at.width * image.scale, height: at.height * image.scale).integral
        guard let part = image.cgImage?.cropping(to: area) else { return false }
        let (wide, high) = (part.width, part.height)
        var bytes = [UInt8](repeating: 0, count: 4 * wide * high)
        bytes.withUnsafeMutableBytes { raw in
            let paper = CGContext(data: raw.baseAddress, width: wide, height: high, bitsPerComponent: 8, bytesPerRow: 4 * wide, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            paper?.draw(part, in: CGRect(x: 0, y: 0, width: wide, height: high))
        }
        func red(_ x: Int, _ y: Int) -> Bool {
            guard x >= 0, x < wide, y >= 0, y < high else { return false }
            let start = 4 * (y * wide + x)
            return Int(bytes[start]) - Int(bytes[start + 1]) > 60 && Int(bytes[start]) - Int(bytes[start + 2]) > 40
        }
        let marks: [(x: Int, y: Int)] = (0..<high).flatMap { y in (0..<wide).filter { red($0, y) }.map { (x: $0, y: y) } }
        guard let left = marks.map({ $0.x }).min(), let low = marks.map({ $0.y }).max() else { return false }
        let radius = badgeHeight(small: true, snug: true) * image.scale / 2
        let middle = (x: CGFloat(left) + radius, y: CGFloat(low + 1) - radius)
        let rim = (radius - 2) * 0.707
        let corners: [(CGFloat, CGFloat)] = [(-1, -1), (1, -1), (1, 1)]
        return corners.allSatisfy { across, down in red(Int(middle.x + across * rim), Int(middle.y + down * rim)) }
    }

    private func noticeRow() async throws {
        let notice = try await noticed()
        await tap("通知")
        await tap("notice:" + notice)
        await wait("task of the notice") { m.window.task == late && m.shell.int("unread") == 0 }
        check(Alerts.presents("news.\(key).\(notice)").contains(.banner) && Alerts.presents("alert.\(key).clock-1").isEmpty, "banners in front")
    }

    private func noticeFailed() async throws {
        let failure: Record = ["what": "q7xk2mvp", "target": "m2vx8rjd", "reason": "w9tz4bnc", "count": 3, "detail": "h5pk7qse", "place": "Sync"]
        _ = try await m.send(native("fault", ["text": "q7xk2mvp", "failure": failure]))
        m.refresh()
        await wait("failure notice") { m.shell.int("unread") > 0 }
        guard let row = try await m.read(screen("notices")).rows("rows").first else { throw Failure("notice") }
        check(row.int("many") == 3, "count of the failure")
        let notice = row.selfID
        await tap("通知")
        await tap("notice:" + notice)
        await tap("連携と同期")
        await wait("settings of the failure") { button("peer-scope") != nil }
    }

    private func told() async throws -> (profile: String, id: String) {
        let notice = try await noticed()
        guard let told = Alerts.told("news.\(key).\(notice)") else { throw Failure("told notice") }
        return (told.profile, told.id)
    }

    private func noticePressed() async throws {
        let sent = try await told()
        m.opens(sent.profile, sent.id)
        await wait("task of the pressed notification") { m.window.task == late }
    }

    private func noticeLocked() async throws {
        let sent = try await told()
        m.verified(true)
        m.lock()
        m.opens(sent.profile, sent.id)
        await pause(0.5)
        check(m.locked && m.window.task.isEmpty, "pressed notification behind the lock")
        m.verified()
        await wait("task of the notification after the lock") { !m.locked && m.window.task == late }
        m.verified(false)
    }

    private func clockPage(_ name: String, _ flag: String) async throws {
        m.window.go(Place(name))
        await seek("clock-toggle")
        await capture(name)
        await tap("clock-toggle")
        await wait("running \(name)") { await clock().flag(flag) }
        await tap("clock-toggle")
        await wait("paused \(name)") { await !clock().flag(flag) }
    }

    private func clockTip() async throws {
        m.window.go(Place("pomodoro"))
        let worked = await clock().text("worked")
        await tap("rounds")
        check(m.layers.tip?.text == worked, "work of today after a tap")
        await wait("closed tip") { m.layers.tip == nil }
        await hold("rounds")
        check(m.layers.tip?.text == worked, "work of today after a long press")
    }

    private func musicAbsent() async throws {
        let patience = Music.patience
        Music.patience = 0.2
        defer { Music.patience = patience }
        m.window.go(Place("pomodoro"))
        for tag in ["music-previous", "music-toggle", "music-next"] {
            m.layers.hush()
            await tap(tag)
            await wait("no music after \(tag)") { m.layers.notice?.text == "再生中の音楽がありません" }
        }
    }

    private func clockSounds() async throws {
        let owners = ["timer", "pomodoro"]
        for owner in owners { try await act("clock_style", ["owner": owner, "set": ["sound": "plugin:studio/bell"]]) }
        for owner in owners { Chime.ring(m, ["owner": owner, "field": "sound"]) }
        await wait("sounds of both clocks at once") { owners.allSatisfy { Chime.players[$0]?.isPlaying == true } }
    }

    private let pageNames = ["language", "appearance", "general", "tasks", "workspaces", "ai", "notices", "people", "sync", "security", "keys", "plugins"]

    private func pageIDs() async throws -> [String] { try await m.read(screen("settings", ["q": ""])).rows("pages").map(\.selfID) }

    private func settingsPages() async throws { check(try await pageIDs().map { $0.lowercased() } == pageNames, "pages of the settings") }

    private func settingsPage(_ name: String) async throws {
        guard let page = try await pageIDs().first(where: { $0.lowercased() == name }) else { throw Failure(name) }
        await tap("設定")
        await tap("page-nav:" + page)
        await capture("settings-" + name)
    }

    private var settingsBody: UIScrollView? {
        views(window).compactMap({ $0 as? UIScrollView }).first(where: { $0.accessibilityIdentifier == "settings" }) ?? longest
    }

    private func settingsScroll() async throws {
        let top = "page-nav:" + (try await pageIDs().first ?? "")
        await tap("設定")
        await wait("first page of the settings") { button(top)?.accessibilityTraits == .selected }
        guard let page = settingsBody else { return flaw("page of the settings") }
        await settle(1)
        Drawn.counts = [:]
        print("settings are counted from here")
        page.contentOffset.y += 30
        try await m.load()
        await settle(1)
        for _ in 0..<400 where button("page-nav:General")?.accessibilityTraits != .selected {
            page.contentOffset.y += 30
            await pause(0.016)
        }
        check(button("page-nav:General")?.accessibilityTraits == .selected, "next page of the settings while scrolling")
        check(Drawn.counts["settings"] == nil, "all settings drawn again while scrolling: \(Drawn.counts)")
    }

    private func settingsJumps() async throws {
        let ids = try await pageIDs()
        await tap("設定")
        await wait("first page of the settings") { button("page-nav:" + (ids.first ?? ""))?.accessibilityTraits == .selected }
        guard let page = settingsBody else { return flaw("page of the settings") }
        await settle()
        let left = page.contentOffset.x
        Drawn.counts["settings unread"] = nil
        for name in ["ai", "people", "sync"] {
            let places = Places()
            let watched = page.observe(\.contentOffset, options: [.new]) { _, change in if let at = change.newValue { places.all.append(at) } }
            await tap("page-nav:" + (ids.first { $0.lowercased() == name } ?? name))
            await pause(0.3)
            watched.invalidate()
            check(!places.all.isEmpty, "jump to \(name) in the settings")
            check(places.all.allSatisfy { abs($0.x - left) < 0.1 }, "settings moved sideways on the way to \(name): \(places.all.map(\.x))")
        }
        check(Drawn.counts["settings unread"] == nil, "lists of the settings shown before they are read: \(Drawn.counts)")
    }

    private func settingsUnderFinger() async throws {
        for section in ["", "Appearance"] {
            if section.isEmpty { await tap("設定") } else { m.settings(section) }
            await wait("settings shown") { m.layers.stack.last?.shown == true && m.layers.stack.last?.settled == true && button("dialog-close") != nil }
            await settle(1)
            for place in [CGPoint(x: 0.5, y: 0.7), CGPoint(x: 0.6, y: 0.45)] {
                var over = window.hitTest(CGPoint(x: window.bounds.width * place.x, y: window.bounds.height * place.y), with: nil)
                var chain: [String] = []
                var scrolls = false
                var depth: Float = 1
                while let next = over {
                    depth *= next.layer.opacity
                    chain.append("\(type(of: next)) \(next.accessibilityIdentifier ?? "")")
                    if let page = next as? UIScrollView, page.panGestureRecognizer.isEnabled, page.isScrollEnabled { scrolls = true }
                    over = next.superview
                }
                check(scrolls, "settings reached by the finger at \(place): \(chain.prefix(8))")
                check(depth > 0.99, "settings under the finger in sight at \(place): \(depth)")
            }
            m.layers.back()
            await wait("settings closed") { m.layers.stack.isEmpty }
        }
    }

    private func settingsSearch() async throws {
        await tap("設定")
        await enter("設定を検索", "ロック")
        await wait("settings search") { button("page-nav:Security") != nil && button("page-nav:Appearance") == nil }
    }

    private func botOpened() async throws {
        m.settings("AiBots")
        await seek("bot-row:" + bot)
        await settle(1)
        Drawn.counts = [:]
        await tap("bot-row:" + bot)
        await wait("body of the bot") { field("bot-instructions") != nil }
        check(Drawn.counts["bot waiting"] == nil && Drawn.counts["bot ready"] != nil, "a bot opens with its body: \(Drawn.counts)")
        await tap("bot-row:" + bot)
        await wait("closed bot") { field("bot-instructions") == nil }
    }

    private func leaps() async throws {
        check(Leap.far([0, 0, 8, 8]) == 0, "small move")
        check(Leap.far([0, 0, 9, 9]) == 9, "move in one frame")
        check(Leap.far([0, 40, 65, 80, 90, 96, 99, 100]) == 0, "move over frames")
        check(Leap.far([0, 80, 100]) == 80, "most of a move in one frame")
        check(Leap.far([0, 79, 100]) == 0, "less of a move in one frame")
    }

    private func lateContents() async throws {
        var shown = 0
        let arrival = Arrival()
        arrival.begin()
        arrival.wait(5) { shown += 1 }
        await pause(0.1)
        check(shown == 0, "layer before its contents")
        arrival.end()
        await wait("layer with its contents") { shown == 1 }
        Arrival().wait(5) { shown += 1 }
        check(shown == 2, "layer without contents to read")
        m.history(task)
        await wait("history drawn with its contents") { m.layers.stack.last?.shown == true }
    }

    private func recordUnfolded() async throws {
        await openTask(task)
        await tap("p-people")
        await wait("people to choose") { button("p-as:w8dk3r") != nil }
        await tap("p-people")
        await wait("people put away") { button("p-as:w8dk3r") == nil }
    }

    private func rolled(_ name: String) async throws {
        if name == "list" { for _ in 0..<40 { _ = try await act("add_task", ["scope": space, "title": second]) } }
        if name == "bot" { await lengthen(try await talking("cat")) }
        if name == "notices" { _ = try await noticed() }
        try await m.load()
        await settle(1)
        meter.begin("open \(name)")
        switch name {
        case "home", "timer", "pomodoro": m.window.go(Place(name))
        case "list": m.window.go(Place("list", space))
        case "task": m.window.task = task
        case "menu": m.window.menu = true
        case "settings": m.settings("Appearance")
        case "stats": m.stats("all")
        case "notices": m.notices()
        case "history": m.history(task)
        case "icons": m.iconDialog("k6cs3n", "", "") { _, _ in }
        default: break
        }
        await settle(1)
        meter.begin("scroll \(name)")
        guard let page = name == "bot" ? chatPage : longest else { return }
        slide(page) { top, _ in top }
        await settle(0.5)
        for _ in 0..<60 {
            slide(page) { _, _ in page.contentOffset.y + 60 }
            await pause(0.016)
        }
    }

    private func shaken() async throws {
        let made = try await act("new_workspace").selfID
        _ = try await act("add_task", ["scope": made, "title": "WKT7RAH4"])
        try await m.load()
        m.window.go(Place("list", made))
        await settle(1)
        let shown = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: false) }
        check(try read(shown.cgImage).contains("T7RAH"), "the title of a task can be read on the screen")
        let title = try place("T7RAH", shown.cgImage)
        let drawn = Report.drawn(window.layer, window.layer).map { $0.insetBy(dx: -2, dy: -2) }
        let across = stride(from: title.minX + 4, to: title.maxX - 4, by: 4).map { CGPoint(x: $0, y: title.midY) }
        if !across.allSatisfy({ point in drawn.contains { $0.contains(point) } }) {
            say("title at \(title)")
            drawnLayers(window.layer) { $0.intersects(title) }
        }
        check(across.allSatisfy { point in drawn.contains { $0.contains(point) } }, "the title of a task is hidden from where it is drawn, even when no text is detected")
        check(covered() < 0.5, "only words and pictures of a list are hidden")
        if let add = button("dock-add") {
            let middle = add.convert(CGPoint(x: add.bounds.midX, y: add.bounds.midY), to: window)
            check(!Report.hidden(shown, window).contains { $0.contains(middle) }, "a button and its symbol stay as they are")
        }
        UIPasteboard.general.items = []
        window.motionEnded(.motionShake, with: nil)
        await tap("report-copy")
        await wait("picture of a shake copied") { UIPasteboard.general.hasImages }
        let data = UIPasteboard.general.data(forPasteboardType: "public.png") ?? Data()
        let source = CGImageSourceCreateWithData(data as CFData, nil)
        let told = source.flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) as? [CFString: Any] }
        let words = (told?[kCGImagePropertyPNGDictionary] as? [CFString: Any])?[kCGImagePropertyPNGDescription] as? String ?? ""
        check(words.hasPrefix("list.workspace.open · "), "the picture of a shake names its screen, not what is on it: \(words)")
        check(words.contains("v\(Mobile.version) · ") && !words.contains(made), "the picture of a shake tells the version and carries no name or id: \(words)")
        guard let image = source.flatMap({ CGImageSourceCreateImageAtIndex($0, 0, nil) }), let pixels = image.dataProvider?.data as Data? else {
            throw Failure("picture of a shake")
        }
        let left = try read(image)
        check(!left.contains("T7RAH"), "the title of a task cannot be read in the picture of a shake")
        let tile = Int(Report.tile * window.screen.scale)
        let size = image.bitsPerPixel / 8
        func pixel(_ x: Int, _ y: Int) -> Data { pixels.subdata(in: y * image.bytesPerRow + x * size..<y * image.bytesPerRow + (x + 1) * size) }
        var sharp = 0
        for y in stride(from: 0, to: Int(window.bounds.height * window.screen.scale) - tile, by: tile) {
            for x in stride(from: 0, to: image.width - tile, by: tile) where pixel(x + 1, y + 1) != pixel(x + tile - 2, y + tile - 2) { sharp += 1 }
        }
        check(sharp > 0, "the frames and buttons stay as they are in the picture of a shake")
        await tap("report-hide")
        UIPasteboard.general.items = []
        await tap("report-copy")
        await wait("plain picture copied") { UIPasteboard.general.hasImages }
        let plain = UIPasteboard.general.data(forPasteboardType: "public.png") ?? Data()
        let unmasked = CGImageSourceCreateWithData(plain as CFData, nil)
        let seen = try read(unmasked.flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
        check(seen.contains("T7RAH"), "the picture with the words shown is the screen as it is")
        let named = unmasked.flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) as? [CFString: Any] }
        check(!"\(named ?? [:])".contains("T7RAH"), "the words in the file never carry what is on the screen")
        await tap("report-close")
        await wait("report put away") { m.layers.stack.isEmpty }
        window.motionEnded(.motionShake, with: nil)
        UIPasteboard.general.items = []
        await tap("report-copy")
        await wait("picture copied again") { UIPasteboard.general.hasImages }
        let again = CGImageSourceCreateWithData((UIPasteboard.general.data(forPasteboardType: "public.png") ?? Data()) as CFData, nil)
        let reopened = try read(again.flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
        check(!reopened.contains("T7RAH"), "the sheet opens with the words hidden every time")
        await tap("report-shake")
        await tap("report-close")
        await wait("report put away after the switch") { m.layers.stack.isEmpty }
        window.motionEnded(.motionShake, with: nil)
        check(m.layers.stack.isEmpty, "a shake that is turned off opens nothing")
        m.window.menu = true
        await tap("report-open")
        await wait("report from the menu") { button("report-copy") != nil }
        await tap("report-shake")
        check(Report.shakes, "reports by shaking can be turned on again from the menu")
        await tap("report-close")
        await wait("report put away again") { m.layers.stack.isEmpty }
        await tap("設定")
        await wait("settings shown under the shake") { m.layers.stack.last?.shown == true && m.layers.stack.last?.settled == true && button("dialog-close") != nil }
        await settle(1)
        check(covered() < 0.5, "only words and pictures of the settings are hidden")
        UIPasteboard.general.items = []
        window.motionEnded(.motionShake, with: nil)
        await tap("report-copy")
        await wait("picture of the settings copied") { UIPasteboard.general.hasImages }
        let paged = CGImageSourceCreateWithData((UIPasteboard.general.data(forPasteboardType: "public.png") ?? Data()) as CFData, nil)
        let kept = paged.flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) as? [CFString: Any] }
        check("\(kept ?? [:])".contains("dialog:Settings.settings."), "the picture of a shake names the page of the settings")
        await tap("report-close")
        await wait("report put away over the settings") { m.layers.stack.count == 1 }
        m.layers.clear()
        await wait("settings put away") { m.layers.stack.isEmpty }
        m.window.go(Place("list", made))
        await rest()
        try await act("delete_workspace", ["id": made])
        try await m.load()
    }

    private func drawnLayers(_ layer: CALayer, _ chosen: (CGRect) -> Bool) {
        let place: CGRect = layer.convert(layer.bounds, to: window.layer)
        if chosen(place) {
            let kind: String = String(describing: type(of: layer))
            let owner: String = layer.delegate.map { String(describing: type(of: $0)) } ?? "nothing"
            let holds: Bool = layer.contents != nil
            say("  layer \(kind) of \(owner) at \(place)")
            say("    contents \(holds), hidden \(layer.isHidden), opacity \(layer.opacity)")
        }
        for below in layer.sublayers ?? [] { drawnLayers(below, chosen) }
    }

    private func covered() -> Double {
        let shot = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: false) }
        let areas = Report.hidden(shot, window)
        let across = stride(from: 2, to: window.bounds.width, by: 4).map { $0 }
        let down = stride(from: 2, to: window.bounds.height, by: 4).map { $0 }
        let points = across.flatMap { x in down.map { CGPoint(x: x, y: $0) } }
        return Double(points.filter { point in areas.contains { $0.contains(point) } }.count) / Double(points.count)
    }

    private func place(_ word: String, _ image: CGImage?) throws -> CGRect {
        guard let image else { throw Failure("picture to read") }
        let request = VNRecognizeTextRequest()
        request.usesLanguageCorrection = false
        try VNImageRequestHandler(cgImage: image).perform([request])
        let found = (request.results ?? []).first { $0.topCandidates(1).first?.string.uppercased().replacingOccurrences(of: " ", with: "").contains(word) == true }
        guard let box = found?.boundingBox else { throw Failure("place of \(word)") }
        let size = window.bounds.size
        return CGRect(x: box.minX * size.width, y: (1 - box.maxY) * size.height, width: box.width * size.width, height: box.height * size.height)
    }

    private func read(_ image: CGImage?) throws -> String {
        guard let image else { throw Failure("picture to read") }
        let request = VNRecognizeTextRequest()
        request.usesLanguageCorrection = false
        try VNImageRequestHandler(cgImage: image).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined().uppercased().replacingOccurrences(of: " ", with: "")
    }

    private func iconsReady() async throws {
        check(Art.kept("search", 24) != nil && Art.kept("star-filled", 24) != nil, "icons of the app are drawn at launch")
        let made = try await act("new_workspace").selfID
        try await act("workspace_icon", ["id": made, "icon": "squirrel", "color": nil])
        try await m.load()
        check(m.shell.rows("workspaces").contains { $0.text("icon") == "squirrel" } && Art.kept("squirrel", 24) != nil, "icon drawn together with its workspace")
        try await act("delete_workspace", ["id": made])
        try await m.load()
        let drawn = Look.stamp
        try await act("app_icon", ["icon": "star", "color": "teal"])
        try await m.load()
        check(Look.mark.text("appIcon") == "star" && Look.mark.text("homeIcon") == "home_star_teal", "icon of the app is read")
        check(Look.stamp == drawn, "page is not drawn again for the icon of the app")
        try await act("app_icon", ["icon": nil, "color": nil])
        try await m.load()
    }

    private func openServices() async {
        await tap("model")
        await tap("sheet-service")
    }

    private func everyService() async throws {
        _ = try await talking("cat")
        await openServices()
        let families = m.shelved(m.services())
        let ids = families.flatMap(\.rows).map(\.selfID)
        check(Family.front(families, 16).flatMap(\.rows).map(\.selfID) == Array(ids.prefix(16)), "first services")
        await wait("every service without a search") { ids.allSatisfy { button("service:" + $0) != nil } }
    }

    private func binPressed(_ x: CGFloat, _ y: CGFloat) async throws {
        m.settings("AiBots")
        await tap("bot-row:" + bot)
        await seek("bot-delete:" + bot)
        guard let bin = button("bot-delete:" + bot) else { return }
        let at = bin.convert(bin.bounds, to: window)
        (window.hitTest(CGPoint(x: at.midX + x, y: at.midY + y), with: nil) as? TouchView)?.fire()
        await wait("bot removed by a press at \(x), \(y) from its bin") { !m.shell.rows("bots").contains { $0.selfID == bot } }
    }

    private func themeSaved() async throws {
        m.settings("Theme")
        await tap("theme-save")
        await enter("name", "q8g4vh", done: true)
        await wait("saved theme") { (try? await setting("Themes").rows("choices").last { $0.flag("own") }?.text("name")) == "q8g4vh" }
        guard let own = try await setting("Themes").rows("choices").last(where: { $0.flag("own") })?.selfID else { throw Failure("theme") }
        await settle(1)
        await tap("theme-remove:" + own)
        await tap("confirm")
        await wait("removed theme") { (try? await setting("Themes").rows("choices").contains { $0.flag("own") }) == false }
    }

    private func scenePage() async throws {
        m.settings("Theme")
        await tap("theme:sky")
        await wait("scene") { Look.scene == "sky" && UIImage(named: "sky-light.jpg") != nil }
        await rest()
        m.window.go(Place())
        await capture("scene")
        if covered() >= 0.5 {
            let wide = window.bounds.width * window.bounds.height / 4
            let large = Report.drawn(window.layer, window.layer).filter { $0.width * $0.height > wide }
            say("large drawn areas \(large)")
            drawnLayers(window.layer) { large.contains($0) }
        }
        check(covered() < 0.5, "a wallpaper stays in the picture of a shake")
    }

    private func textZoom() async throws {
        check(UIFont(name: "LINESeedJP-Regular", size: 12) != nil && UIFont(name: "JetBrainsMonoNFM-Regular", size: 12) != nil, "bundled fonts")
        let size = Look.rem
        try await put("settings", "", "TextZoom", "120")
        try await m.load()
        check(abs(Look.rem / size - 1.2) < 0.01, "text zoom")
        phoneLetters()
        check([Told.flips(true), .flips(false), .folds(true), .folds(false)].map(\.words) == [tr("オン"), tr("オフ"), tr("開いている"), tr("閉じている")], "states read aloud")
        check(Told.flips(false).flips && !Told.folds(true).flips, "only switches are read as switches")
    }

    private func phoneLetters() {
        let before = Look.system
        defer { Look.system = before }
        Look.system = 1
        let rem = Look.rem
        for (system, big) in [(1.3, false), (1.4, true), (2, true), (3.1, true)] as [(CGFloat, Bool)] {
            Look.system = system
            check(Look.big == big, "room for letters at \(system)")
            check(abs(Look.rem / rem - 1.3) < 0.001, "gaps at \(system)")
            check(abs(Look.letters(Size.SM) / (Size.SM * rem) - system) < 0.001, "letters at \(system)")
            check(badgeHeight(small: false, snug: false) >= Look.letters(0.75) * 1.25, "count inside its badge at \(system)")
            check(badgeHeight(small: true, snug: true) == Look.rem * 1.125, "badge in the header at \(system)")
        }
        check(Look.letters(Size.XL) / Look.letters(Size.SM) < Size.XL / Size.SM, "headings grow less")
    }

    private func zoomStep(_ button: String, _ size: String) async throws {
        try await put("settings", "", "TextZoom", "115")
        try await m.load()
        m.settings("Display")
        await tap(button)
        await wait("text zoom from between the steps") { (try? await setting("TextZoom").text("value")) == size }
    }

    private func access(_ kind: String) async -> [Record] { ((try? await m.send(native("access", ["command": "list"]))) ?? [:]).rows(kind) }

    private func openKey() async throws {
        let made = try await m.send(native("access", ["command": "issue"])).text("made")
        m.settings("AccessKeys")
        await tap("key:" + made)
    }

    private func keyName() async throws {
        m.settings("AccessKeys")
        FocusTrail.lines = []
        await tap("key-add")
        await wait("name to write") { field("key-name-input")?.isFirstResponder == true }
        guard let page = longest else { return flaw("page of the key") }
        let left = page.contentOffset.y
        for _ in 0..<5 where field("key-name-input") != nil { await scroll(0) }
        slide(page) { _, _ in left - page.bounds.height * 2 }
        focusTrail("scrolled back toward the key")
        await seek("key-back", 30)
        let writing = await wait("name still to write") { field("key-name-input")?.isFirstResponder == true }
        if !writing {
            say("  field in window \(field("key-name-input")?.window != nil), writing in \((UIResponder.writing as? UIView)?.accessibilityIdentifier ?? "nothing")")
            for line in FocusTrail.lines { say("  \(line)") }
        }
        await enter("key-name-input", "x4jm8w", done: true)
        await wait("name of the key") { await access("keys").first?.text("name") == "x4jm8w" }
    }

    private func keyNamePutBack() async throws {
        m.settings("AccessKeys")
        await tap("key-add")
        await wait("name to write") { field("key-name-input")?.isFirstResponder == true }
        guard let view = field("key-name-input"), let parent = view.superview else { return flaw("name to put back") }
        view.removeFromSuperview()
        parent.addSubview(view)
        await pause(0.2)
        await wait("name still to write after it was put back") { field("key-name-input")?.isFirstResponder == true }
        view.removeFromSuperview()
        parent.addSubview(view)
        view.becomeFirstResponder()
        await pause(0.2)
        check(field("key-name-input") != nil, "name still to write after it was put back and focused at once")
        await enter("key-name-input", "x4jm8w", done: true)
        await wait("name of the key put back") { await access("keys").first?.text("name") == "x4jm8w" }
    }

    private func nameFieldRefused() async {
        dismissKeyboard()
        let focus = Focus(), refusal = Refusal(), view = FocusField(frame: CGRect(x: 0, y: 0, width: 100, height: 32))
        view.delegate = refusal
        view.focus = focus
        focus.view = view
        window.addSubview(view)
        window.layoutIfNeeded()
        focus.request()
        refusal.open = true
        await wait("field taking focus after a refused request") { view.isFirstResponder }
        view.resignFirstResponder()
        view.removeFromSuperview()
    }

    private func keyNameBroughtBack() async throws {
        await nameFieldRefused()
        m.settings("AccessKeys")
        await tap("key-add")
        await wait("name to write") { field("key-name-input")?.isFirstResponder == true }
        guard let view = field("key-name-input"), let parent = view.superview else { return flaw("name to bring back") }
        view.removeFromSuperview()
        await pause(0.2)
        parent.addSubview(view)
        await wait("name still to write after it was brought back") { field("key-name-input")?.isFirstResponder == true }
    }

    private func keyHours() async throws {
        try await openKey()
        await tap("key-hours:weekdays")
        await wait("hours of the key") { await access("keys").first?.text("hours") == "weekdays" }
        await tap("key-from:all", 40)
        await tap("menu:10:00")
        await wait("start of the hours") { await access("keys").first?.grid("days").filter { $0.first?.int("from") == 600 }.count == 5 }
    }

    private func keyExpiry() async throws {
        try await openKey()
        await tap("key-presets", 40)
        await tap("menu:7 日")
        let week = today(daysAhead(7))
        await wait("expiry of the key") { await access("keys").first?.text("expires").hasPrefix(week) == true }
        await capture("key")
    }

    private func keyDays() async throws {
        try await openKey()
        await tap("key-hours:weekdays")
        await wait("hours of the key") { await access("keys").first?.text("hours") == "weekdays" }
        await tap("key-hours:per_day")
        await tap("key-day:6")
        await wait("hours of each day") { await access("keys").first?.grid("days").filter { !$0.isEmpty }.count == 6 }
        await capture("key-days")
    }

    private func keyRevoked() async throws {
        try await openKey()
        await tap("key-back")
        guard let key = await access("keys").first?.selfID else { throw Failure("key") }
        await tap("key:" + key)
        await tap("key-revoke")
        await tap("menu:このキーを失効させる（元に戻せません）")
        await wait("revoked key") { await access("keys").isEmpty && !shows("key:" + key) }
        await rest()
        m.settings("AccessKeys")
        await seek("key-add")
    }

    private func keylessRule() async throws {
        let rules = await access("rules").map(\.selfID)
        m.settings("McpConnection")
        await tap("keyless-add")
        await tap("key-read:true")
        await wait("new rule") { await access("rules").contains { !rules.contains($0.selfID) && $0.flag("read_only") } }
        await tap("keyless-remove")
        await wait("removed rule") { await access("rules").map(\.selfID) == rules }
    }

    private func keyChanged() async throws {
        m.keys()
        await tap("shortcut:ホーム")
        await tap("menu:⌘ 9")
        check(m.keyText("ホーム") == "9", "changed key")
        await tap("shortcut-reset")
        check(m.keyText("ホーム") == "0", "standard key")
    }

    private func keyGoes() async throws {
        m.window.go(Place())
        m.shortcut("すべてのタスク")
        check(m.window.place == Place("list", "all"), "key of the list")
        m.shortcut("戻る")
        check(m.window.place == Place(), "key to go back")
        m.shortcut("進む")
        check(m.window.place == Place("list", "all"), "key to go forward")
    }

    private func tabChoices() async throws {
        m.window.terminal.console.input = "tasks"
        m.shortcut("新しいタブ")
        await enter("pane-search", "タイマー")
        await wait("only the timer") { shows("menu:タイマー") && !shows("menu:ホーム") }
        await tap("dialog-close")
        await rest()
        check(m.windows.count == 1 && m.window.terminal.console.input == "tasks", "closed the choices without changing the tab")
    }

    private func tabNew() async throws {
        m.window.terminal.console.input = "tasks"
        await tap("タブを追加")
        await enter("pane-search", "すべてのタスク")
        await capture("pane-picker")
        await tap("menu:すべてのタスク")
        await wait("new tab") { m.windows.count == 2 && m.active == 1 && m.window.place == Place("list", "all") }
        check(m.window.terminal.console.input.isEmpty, "terminal of the new tab")
    }

    private func tabPulls() async throws {
        m.addWindow(Place("list", "all"))
        try await pull(.right, 24)
        check(!m.window.menu, "cancelled the gesture")
        try await pull(.right, 95)
        await wait("open the menu at the start of history") { m.window.menu }
        try await pull(.left, -95)
        await wait("close the menu by pulling it back") { !m.window.menu }
        m.window.go(Place("timer"))
        try await pull(.right, 30, speed: 600)
        await wait("return to the previous page before opening the menu") { !m.window.menu && m.window.place == Place("list", "all") }
        m.window.go(Place("timer"))
        m.window.go(Place())
        try await pull(.right, 95)
        await wait("open the menu on the leftmost tab instead of another tab") { m.window.menu && m.window.place == Place() }
    }

    private func tabNames() async throws {
        m.addWindow(Place("list", "all"))
        for name in ["k92cvb", "", "m5zx82"] {
            m.naming = m.window.key
            await enter("name", name, done: true)
            await wait("name of the tab") { m.naming.isEmpty && m.window.name == name }
        }
    }

    private func tabsRestored() async throws {
        m.window.terminal.console.input = "tasks"
        m.addWindow(Place("list", "all"))
        m.window.name = "m5zx82"
        m.window.ask("all", ["q": "名前"])
        m.copyWindow(1)
        m.window.ask("all", ["q": "吾輩"])
        m.moveWindow(2, 0)
        await capture("tabs")
        let again = Mobile()
        check(again.windows.count == 3 && again.active == 0 && again.window.query("all").text("q") == "吾輩", "restored tabs")
        check(again.windows.last?.name == "m5zx82" && again.windows.last?.query("all").text("q") == "名前", "restored search")
        await tap("tab:1")
        check(m.active == 1 && m.window.terminal.console.input == "tasks", "first tab")
        while m.windows.count > 1 { m.closeWindow(m.active == 0 ? 1 : 0) }
        check(Mobile().windows.count == 1, "closed tabs")
    }

    private func pullPicked() async throws {
        m.window.go(Place("list", "all"))
        await wait("task to pick") { button("task:" + task) != nil }
        m.window.picked = [task]
        try await pull(.right, 40)
        check(m.window.picked == [task], "picked task after a short pull")
        m.window.picked = []
    }

    private func beforeTimer() {
        m.window.go(Place("list", "all"))
        m.window.go(Place("timer"))
    }

    private func pullShort() async throws {
        beforeTimer()
        try await pull(.right, 40)
        check(m.window.place == Place("timer"), "page comes back after a short pull")
    }

    private func pullBack() async throws {
        beforeTimer()
        try await pull(.right, 200) { [self] in
            check(m.window.place == Place("timer"), "page stays until the finger leaves")
            await wait("previous page beside the finger") { field("list-search") != nil }
            await capture("pull-back")
        }
        await wait("previous page after the pull") { m.window.place == Place("list", "all") }
    }

    private func pullFlick() async throws {
        beforeTimer()
        m.back()
        await wait("page before") { m.window.place == Place("list", "all") }
        try await pull(.left, -30, speed: -900)
        await wait("next page after a flick") { m.window.place == Place("timer") }
    }

    private func pullCancelled() async throws {
        beforeTimer()
        try await pull(.right, 200, speed: -900)
        check(m.window.place == Place("timer"), "flick back cancels the pull")
    }

    private func dialogShort() async throws {
        m.settings()
        await wait("settings") { shows("dialog-close") }
        try await pull(.down, 40)
        check(!m.layers.quiet, "dialog comes back after a short pull")
    }

    private func dialogPull() async throws {
        m.settings()
        await wait("settings") { shows("dialog-close") }
        try await pull(.down, 200) { [self] in await capture("pull-down") }
        await wait("dialog closed by the pull") { m.layers.quiet && m.layers.stack.isEmpty }
    }

    private func dialogKept() async throws {
        m.settings("Plugins")
        await tap("plugin-add")
        await tap("menu:URL")
        await enter("plugin-url", "q7xk2mvp")
        let depth = m.layers.stack.count
        try await pull(.down, 200)
        check(m.layers.stack.count == depth && field("plugin-url") != nil, "dialog with words stays after a pull")
        await tap("plugin-url-cancel")
        await wait("dialog closed by the button") { field("plugin-url") == nil }
        m.layers.back()
        await wait("settings closed") { m.layers.stack.isEmpty }
    }

    private func importedSkill() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("r7kq2mvxq4tz8kw2nd6hs9pb3fj5lc1vm0yx7ga")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appendingPathComponent("SKILL.md")
        try Data("吾輩は猫である。".utf8).write(to: file)
        m.automation("rule", space)
        await seek("rule-import")
        m.importRules([file], space)
        await wait("imported skill") {
            let shown = try? await m.send(screen("auto", ["kind": "rule", "workspace": space]))
            return shown?.rows("rows").contains { $0.text("name") == "r7kq2mvxq4tz8kw2nd6hs9pb3fj5lc1vm0yx7ga" } == true
        }
        let zoom = try await setting("TextZoom").text("value")
        try await put("settings", "", "TextZoom", "150")
        try await m.load()
        await seek("rule-import")
        await settle(0.5)
        for tag in ["rule-import", "rule-add"] {
            let at = button(tag).map { $0.convert($0.bounds, to: window) } ?? .zero
            check(at.width > 0 && at.minX >= -0.5 && at.maxX <= window.bounds.maxX + 0.5, "\(tag) within the window with a long skill name: \(at)")
        }
        try await put("settings", "", "TextZoom", zoom)
        try await m.load()
    }

    private func calledSkill() async throws {
        let talk = try await talking("cat")
        await enter("message", "/")
        await wait("skills to call") { talk.form?.rows("calls").isEmpty == false }
        let name = talk.form?.rows("calls").last?.text("name") ?? ""
        await tap("call:" + name)
        await wait("called skill in the message") { typed("message")?.hasPrefix("/") == true && typed("message")?.hasSuffix(" ") == true }
        m.drafts[talk.draft] = ""
    }

    private func menuWindow() async throws {
        m.addWindow(Place("list", "all"))
        m.window.ask("all", ["q": "吾輩"])
        m.window.name = "k92cvb"
        m.window.menu = true
        await wait("window in the menu") { shows("window:1") }
        check(m.whereabouts(m.window) == "すべてのタスク　吾輩", "window with its place and words")
        await capture("menu-windows")
    }

    private func menuWindowChosen() async throws {
        m.addWindow(Place("list", "all"))
        m.window.menu = true
        await tap("window:0")
        await wait("another window") { m.active == 0 && !m.window.menu }
    }

    private func menuWindowClosed() async throws {
        m.addWindow(Place("list", "all"))
        m.select(0)
        m.window.menu = true
        await tap("window-close:1")
        await wait("closed window") { m.windows.count == 1 && m.window.menu }
    }

    private func menuWindowNew() async throws {
        m.window.menu = true
        await tap("window-new")
        await enter("pane-search", "タイマー")
        await tap("menu:タイマー")
        await wait("window from the menu") { m.windows.count == 2 && m.window.place == Place("timer") }
    }

    private func lightGlass() async throws {
        await wait("icons in front of the glass") { inked("fab") && inked("app-menu") }
        if let menu = button("メニュー"), let end = button("app-menu") {
            let (left, right) = (menu.convert(menu.bounds, to: window), end.convert(end.bounds, to: window))
            check(left.minX + Big.s.margin >= 12 && window.bounds.maxX - right.maxX + Big.s.margin >= 12, "room at the ends of the header")
            check(abs(left.midY - right.midY) < 1, "one row in the header")
        }
        await wait("light glass on the open page") { colour(glassy).reduce(0, +) > 600 }
    }

    private func darkTheme() async throws {
        await tap("配色")
        await tap("menu:ダーク")
        await wait("dark theme") { window.traitCollection.userInterfaceStyle == .dark }
        await wait("dark glass on the open page") { colour(glassy).reduce(0, +) < 180 }
        say("Dark glass \(colour(glassy))")
        check(window.rootViewController?.preferredStatusBarStyle == .lightContent, "light clock on the dark page")
        check(m.window.browser.web.traitCollection.userInterfaceStyle == deviceStyle, "web page in the tone of the device")
        await tap("配色")
        await tap("menu:ライト")
        await wait("light theme") { window.traitCollection.userInterfaceStyle == .light }
    }

    private func darken() async throws {
        try await act("theme", ["value": "dark"])
        try await m.load()
        await wait("dark theme") { window.traitCollection.userInterfaceStyle == .dark }
    }

    private func darkHome() async throws {
        try await darken()
        m.window.go(Place())
        await capture("home-dark")
    }

    private func darkDetail() async throws {
        try await darken()
        await tap("task:" + task)
        await capture("detail-dark")
    }

    private func darkChat() async throws {
        try await put("bot", bot, "background", "fade:#182134,#31234a,alpha=0.35 sparkle:#ffeedd,shape=star,count=18")
        _ = try answering("cat")
        try await darken()
        m.window.go(Place("bot", bot))
        let talk = m.talk(bot)
        await wait("bot page") { talk.form != nil }
        talk.send(second)
        await wait("answer", 60) { !talk.running && talk.history.last?.text("text") == first }
        await capture("chat-dark")
        check(covered() < 0.5, "the background of a chat stays in the picture of a shake")
    }

    private func darkSettings() async throws {
        try await darken()
        await tap("設定")
        await tap("page-nav:Appearance")
        await capture("settings-appearance-dark")
    }

    private func away(_ work: (_ now: @escaping (Double) -> Void, _ asked: @escaping () -> Int) async throws -> Void) async throws {
        var (asked, now) = (0, 0.0)
        let (owner, clock) = (m.owner, m.clock)
        defer { (m.owner, m.clock) = (owner, clock) }
        m.owner = { _ in
            asked += 1
            return true
        }
        m.clock = { now }
        m.verified(true)
        try await put("settings", "", "AutoLock", "5")
        try await m.load()
        await wait("minutes until the lock") { m.base.text("autoLock") == "5" }
        m.resetTimer()
        m.background()
        try await work({ now = $0 }, { asked })
        m.verified()
        m.verified(false)
    }

    private func leaveShort() async throws {
        try await away { now, asked in
            now(299)
            m.lockIfIdle()
            m.resumed()
            check(!m.locked && asked() == 0, "open after a short time in another app")
            check(Mobile.stillOpen(m.profile) != nil, "still open after the app is closed")
        }
    }

    private func leaveLong() async throws {
        try await away { now, asked in
            now(300)
            m.lockIfIdle()
            check(m.locked, "locked after the minutes in another app")
            m.resumed()
            await wait("owner asked without a button") { !m.locked && asked() == 1 }
        }
    }

    private func leaveByHand() async throws {
        try await away { _, asked in
            m.resumed()
            m.lock()
            m.resumed()
            await pause(1)
            check(m.locked && asked() == 0, "locked by hand")
            check(Mobile.stillOpen(m.profile) == nil, "locked after the app is closed")
        }
    }

    private func leaveProfile() async throws {
        try await away { _, asked in
            m.resumed()
            m.prefs.set(true, forKey: "lock.data")
            m.selectProfile("data")
            await wait("another profile without asking") { m.profile == "data" && m.lockEnabled && !m.locked && asked() == 0 }
            m.lock()
            m.selectProfile(key)
            await wait("owner asked for the chosen profile") { m.profile == key && !m.locked && asked() == 1 }
            m.prefs.removeObject(forKey: "lock.data")
        }
    }

    private func autoUpdate() async throws {
        m.settings("Update")
        await tap("switch:AutoUpdate")
        await wait("automatic update") { m.base.obj("jobs").flag("refresh") }
        await capture("version")
        await tap("switch:AutoUpdate")
        await wait("no automatic update") { !m.base.obj("jobs").flag("refresh") }
    }

    private func pulseOnce() async throws {
        m.prefs.removeObject(forKey: "last.\(key).tick")
        check(Checks.begin(key), "free profile")
        check(await !m.pulse(), "one run at a time")
        Checks.finish(key)
        check(await m.pulse(), "work while the app is open")
        check(m.prefs.double(forKey: "last.\(key).tick") > 0, "time of the work")
    }

    private func connectionSaved() async throws {
        let store = m.connections
        let remote = Connection("https://vg53xk.example/p4yn8c", "default", token: "fx52zk", provider: "custom")
        try store.write("t4hb9x", remote)
        check(try Connections().read("t4hb9x") == remote, "saved connection")
        try store.write("t4hb9x", nil)
        check(try Connections().read("t4hb9x") == nil, "removed connection")
    }

    private var plan: Record? { m.services().first { $0.selfID == "chatgpt" } }

    private func accountPlan() async throws {
        let store = m.connections
        let services = m.services()
        guard let plan, let paid = services.first(where: { $0.selfID == "openai" }) else { throw Failure("services") }
        var api = Connection.make(paid)
        api.token = "r5mt28"
        try store.choose("q9st7b", services, api)
        let account = Connection.make(plan)
        check(account.plan && account.model == plan.text("model") && !account.model.isEmpty, "connection of the plan")
        check(m.models(account).first?.text("group") == "おすすめ", "models of the plan")
        do {
            try store.choose("q9st7b", services, account)
            flaw("plan without an account")
        } catch { check(error.localizedDescription == "ChatGPT アカウントでサインインしてください", "account is needed") }
        try store.savePlan("q9st7b", ["secret": "d5jg7r"])
        try store.choose("q9st7b", services, account)
        check(try store.read("q9st7b") == account && store.read("plan.q9st7b")?.token == "d5jg7r", "chosen plan")
        check(try store.option("q9st7b", "openai", services) == api, "kept key of the other service")
        check(try store.plan("q9st7b") != nil, "signed in to the plan")
        try store.savePlan("q9st7b", ["secret": "{\"client_id\":\"k5w9rd\",\"refresh_token\":null}"])
        check(try store.plan("q9st7b") == nil && store.read("plan.q9st7b") != nil, "signed out of the plan")
        for name in ["q9st7b", "plan.q9st7b", "option.openai.q9st7b"] { try store.write(name, nil) }
    }

    private func accountJob() async throws {
        let own: Record = ["provider": "openai", "endpoint": planEndpoint, "model": "xn3v7k", "token": "fx52zk"]
        let lacking = own.with(["provider": "chatgpt", "token": ""])
        let job = native("job", ["values": own.with(["bots": line(["r5mt28": lacking, "k92cvb": own] as Record)])])
        let sent = m.signed(job, "d5jg7r").obj("values")
        let bots = try parsed(sent.text("bots"))
        check(sent.text("token") == "fx52zk" && line(bots.obj("k92cvb")) == line(own), "other connections of the job")
        check(bots.obj("r5mt28").text("token") == "d5jg7r", "account of the bot on the plan")
        check(m.signed(native("ask", ["values": lacking]), "d5jg7r").obj("values").text("token") == "d5jg7r", "account of the talk")
    }

    private func jobWithoutPlan() async throws {
        let own: Record = ["provider": "openai", "endpoint": planEndpoint, "model": "xn3v7k", "token": "fx52zk"]
        let lacking = own.with(["provider": "chatgpt", "token": ""])
        let job = native("job", ["values": own.with(["bots": line(["r5mt28": lacking, "k92cvb": own] as Record)])])
        check(try m.connections.plan(m.profile) == nil, "no account of the plan")
        let going = job.with(["command": "settings"])
        check(try await m.send(going)["auto"] is Bool, "a job on another service goes on without the plan")
        do {
            _ = try await m.send(native("job", ["command": "settings", "values": lacking]))
            flaw("a job on the plan went on without an account")
        } catch { check(error.localizedDescription == "ChatGPT にサインインしていません", "a job on the plan needs the account") }
    }

    private func modelSearch() async throws {
        m.settings("AiModel")
        await seek("dialog-close")
        await tap("service")
        await tap("service:openai")
        func served() -> Served { Seat(m: m, fit: m.fitting).served() }
        check(served().id == "openai", "chosen service")
        let before = served().model
        await tap("model")
        await enter("pick-search", "q8y3pv")
        check(button("model:typed") == nil && served().model == before, "a search is not a model ID")
    }

    private func modelSheet() async throws {
        let talk = try await talking("cat")
        let chosen = try recommending()
        func served() -> Served { Seat(m: m, fit: m.fitting).served() }
        func height(_ tag: String) -> CGFloat { button(tag).map { $0.convert($0.bounds, to: window).minY } ?? -1 }
        await tap("model")
        await wait("models of the service") { served().id == "opencode" && m.listed(chosen)?.busy != true }
        let picks = m.models(chosen).filter { $0.flag("pick") }.map(\.selfID)
        check(picks.count > 4, "more recommended models than four: \(picks)")
        await wait("every recommended model on the sheet") { picks.allSatisfy { button("model:" + $0) != nil } }
        let order = [height("sheet-service"), height("model:" + (picks.first ?? "")), height("model:" + (picks.last ?? "")), height("sheet-effort"), height("sheet-models")]
        check(order == order.sorted() && order.first ?? -1 >= 0, "service, models, effort and other models: \(order)")
        let last = picks.last ?? ""
        await tap("model:" + last)
        await wait("chosen recommended model") { talk.served().model == last && button("sheet-models") == nil }
    }

    private func promoted() async -> Bool {
        m.offerAi()
        await settle()
        return button("ai-promo-open") != nil
    }

    private func promo() async throws {
        check(await promoted(), "promo without a service")
        await capture("ai-promo")
        await tap("ai-promo-open")
        await wait("chat from the promo") { m.window.place.kind == "bot" && m.layers.stack.isEmpty }
        check(await !promoted(), "promo over a chat")
        m.window.go(Place())
        check(await promoted(), "promo again")
        await tap("ai-promo-cancel")
        await wait("cancelled promo") { m.layers.stack.isEmpty }
        check(!m.base.flag("aiPromoHidden"), "a cancelled promo keeps the setting")
        check(await promoted(), "promo after a cancel")
        try await act("hide_ai_promo", ["on": true])
        await tap("ai-promo-cancel")
        await wait("closed promo") { m.layers.stack.isEmpty }
        try await m.load()
        check(m.base.flag("aiPromoHidden"), "a setting changed elsewhere stays")
        try await act("hide_ai_promo", ["on": false])
        try await m.load()
        check(await promoted(), "promo once more")
        await tap("ai-promo-never")
        await wait("hidden promo") { m.base.flag("aiPromoHidden") && m.layers.stack.isEmpty }
        check(await !promoted(), "promo hidden for good")
        try await act("hide_ai_promo", ["on": false])
        try await m.load()
        check(await promoted(), "promo shown again")
        await tap("ai-promo-local")
        await wait("chosen local AI") { Seat(m: m).served().id == "local" }
        await tap("ai-promo-open")
        await wait("local AI from the promo") { m.window.place.kind == "bot" && Seat(m: m).served().id == "local" }
        check(m.talk(m.base.text("mainBotId")).served().id == "local", "local AI in the chat from the promo")
    }

    private func firstLook() async throws {
        let worn = try await setting("Themes").rows("choices").first { $0.flag("on") }?.selfID
        m.offerLook()
        await wait("first look") { shows("theme:midnight") }
        check(button("theme-save") == nil, "only themes to choose in the first look")
        await wait("start without scrolling the first look") { shows("first-look-done") }
        await capture("first-look")
        await tap("theme:midnight")
        await wait("chosen theme") { (try? await setting("Themes").rows("choices").first { $0.selfID == "midnight" }?.flag("on")) == true }
        await tap("first-look-done")
        await wait("closed first look") { m.layers.stack.isEmpty }
        m.showLook()
        check(m.layers.stack.isEmpty, "first look only once")
        if let worn { try await put("settings", "", "preset", worn) }
        try await m.load()
    }

    private func addHinted() -> Bool { shows("tutorial-hint-close") && m.tutorial.text("task") == "add" }

    private func tutorial() async throws {
        m.tutorialOffered = true
        await wait("tutorial card") { shows("tutorial-start") }
        await capture("tutorial-card")
        let zoom = try await setting("TextZoom").text("value")
        try await put("settings", "", "TextZoom", "200")
        try await m.load()
        await settle(0.5)
        let start = button("tutorial-start")?.bounds.height ?? 0
        let dismiss = button("tutorial-dismiss")?.bounds.height ?? 0
        check(start > dismiss + 10, "whole name of the start at the largest text: \(start) \(dismiss)")
        try await put("settings", "", "TextZoom", zoom)
        try await m.load()
        await settle(0.5)
        await tap("tutorial-start")
        await wait("first tutorial hint") { addHinted() }
        check(!shows("tutorial-start"), "card after the start")
        await capture("tutorial-hint")
        await tap("tutorial-hint-close")
        await wait("closed tutorial") { !m.tutorial.flag("on") }
        m.startTutorial()
        await wait("tutorial again") { addHinted() }
        m.closeTutorial()
        await wait("closed tutorial again") { !m.tutorial.flag("on") }
        for _ in 0..<61 { _ = try await act("add_task", ["scope": space, "title": second]) }
        m.startTutorial()
        await wait("input of the tutorial under a long list") { addHinted() && button("tutorial-hint-close").map { reachable($0) } == true }
        m.closeTutorial()
    }

    private func firstLookAfterPromo() async throws {
        m.dressing = true
        check(await promoted(), "promo before the first look")
        check(button("first-look-done") == nil, "first look behind the promo")
        await tap("ai-promo-cancel")
        await wait("first look after the promo") { shows("first-look-done") }
        await tap("first-look-done")
        await wait("closed first look") { m.layers.stack.isEmpty }
    }

    private func promoAgents() async throws {
        _ = try await pcAgents()
        check(await promoted(), "promo with a PC")
        await wait("agent in use chosen first") { Seat(m: m).served().id == "acp-codex" }
        let tops = ["acp-codex", "acp-claude", "local"].compactMap { button("ai-promo-" + $0).map { $0.convert($0.bounds, to: window).minY } }
        check(tops.count == 3 && tops == tops.sorted(), "order of the agents \(tops)")
        await capture("ai-promo-agents")
        await tap("ai-promo-acp-claude")
        await wait("chosen agent") { Seat(m: m).served().id == "acp-claude" }
        await tap("ai-promo-open")
        await wait("agent from the promo") { m.window.place.kind == "bot" && m.talk(m.base.text("mainBotId")).served().id == "acp-claude" }
    }

    private func serverChosen() async throws {
        m.settings("AiModel")
        await seek("dialog-close")
        await tap("service")
        await tap("service:local")
        await enter("server-url", "https://r5mt28.example/q7xk2m")
        dismissKeyboard()
        await tap("server:http://w8r3kd.example:1234", 20)
        await wait("server chosen from the found ones") { Seat(m: m, fit: m.fitting).served().own.endpoint == "http://w8r3kd.example:1234" }
    }

    private func versionButton() async throws {
        m.settings("Update")
        await seek("app-version")
        let digits = Mobile.version.filter(\.isNumber)
        await wait("version on the button") {
            guard let view = button("app-version") else { return false }
            let at = view.convert(view.bounds, to: window).insetBy(dx: -8, dy: -8)
            let image = shot()
            let part = image.cgImage?.cropping(to: at.applying(CGAffineTransform(scaleX: image.scale, y: image.scale)))
            return (try? read(part))?.replacingOccurrences(of: "O", with: "0").filter(\.isNumber).contains(digits) == true
        }
    }

    private func press(_ section: String) async throws {
        let leaving: Set<String> = ["lock-now", "lock:on", "app-version"]
        let below = Set(controls().compactMap(\.accessibilityIdentifier))
        func inside() -> [String] { controls().compactMap(\.accessibilityIdentifier).filter { !$0.hasPrefix("page-nav:") && !below.contains($0) } }
        m.settings(section)
        if section == "Keys" { await settle(1) } else { await wait("nothing to press in \(section)", 30) { !inside().isEmpty } }
        await settle(1)
        await uncover()
        let here = inside()
        say("Pressing \(section) \(here.count)")
        for tag in here where !leaving.contains(tag) && pressed.insert(sort(tag)).inserted {
            await uncover()
            if m.layers.stack.count != 1 {
                await rest()
                m.settings(section)
                await settle(0.6)
            }
            m.layers.hush()
            guard let view = controls().last(where: { $0.accessibilityIdentifier == tag }) else { continue }
            let before = await sight()
            say("Press \(tag)")
            meter.begin("tap \(sort(tag))")
            view.fire()
            await wait("answer of \(tag) in \(section)", 2) { await sight() != before }
            await settle()
            await uncover()
        }
        await rest()
        await uncover()
    }

    private func pressedEnough() async throws { check(pressed.count > 60, "settings to press, \(pressed.count)") }

    private func statsBasis() async throws {
        m.stats("all")
        await tap("stats-basis")
        await wait("menu of the basis") { m.layers.stack.count == 2 }
    }

    private func chats() async throws -> [Record] { try await m.read(screen("chats", ["q": ""])).rows("rows") }

    private func fault(_ work: () async throws -> String) async -> String {
        do { return "answered " + (try await work()) } catch { return error.localizedDescription }
    }

    private func errands(_ how: String) async throws {
        _ = try answering(how)
        try await m.load()
        m.window.go(Place())
    }

    private func shortcutAnswer() async throws {
        try await errands("cat")
        check(try await m.choices().contains { $0.id == bot && $0.name == "5bep7f" }, "bots to choose in a shortcut")
        let draft = Talk.draftKey(bot, "")
        m.drafts[draft] = "k92cvb"
        var called: [String] = []
        let earlier = try await chats().map(\.selfID)
        let reply = try await m.errand(bot, second) { called.append($0) }
        check(reply == first && called.isEmpty, "answer to a shortcut")
        guard let made = try await chats().first(where: { !earlier.contains($0.selfID) }) else { throw Failure("chat of the shortcut") }
        let rows = try await m.read(screen("talk", ["bot": bot, "id": made.selfID])).rows("rows")
        check(rows.contains { $0.text("kind") == "me" && $0.text("text") == second } && rows.contains { $0.text("kind") == "bot" && $0.text("text") == first }, "words of the shortcut in its chat")
        check(m.drafts[draft] == "k92cvb", "draft beside a shortcut")
    }

    private func shortcutLong() async throws {
        try await errands("cat")
        var called: [String] = []
        let late = try await m.errand(bot, second, within: 0) { called.append($0) }
        check(late == first && called.count == 1 && m.window.place == Place("bot", bot), "long answer goes on in the app")
    }

    private func shortcutBehind() async throws {
        try await errands("cat")
        let draft = Talk.draftKey(bot, "")
        let count = try await chats().count
        m.drafts[draft] = third
        let left = await fault { try await m.errand(bot, third, within: 0) { _ in throw Failure("x9d3") } }
        check(left == "返事に時間がかかっています。アプリの会話で確認してください", "long answer behind other apps: \(left)")
        await wait("late answer in its chat") { (try? await chats().count) == count + 1 && m.drafts[draft] == third }
    }

    private func shortcutProposal() async throws {
        try await errands("echo")
        try await askBefore("delete_task")
        let proposal = "{\"tool\":\"delete_task\",\"args\":\(line(["id": task]))}"
        let proposed = await fault { try await m.errand(bot, proposal, within: 5) { _ in throw Failure("x9d3") } }
        check(proposed == "bot が許可を待っています。アプリで確認してください", "change that waits: \(proposed)")
        for talk in m.talks.values where talk.asks != nil { talk.decide("deny") }
        check(!(await sheet(task)).isEmpty, "task kept behind a shortcut")
    }

    private func shortcutLocked() async throws {
        try await errands("cat")
        m.verified(true)
        m.lock()
        let locked = await fault { try await m.errand(bot, second) { _ in throw Failure("x9d3") } }
        check(locked == "ロック中です。Malakt Mahoz を開いてロックを解除してください", "shortcut behind the lock: \(locked)")
        check((try? await m.choices()) == nil, "names behind the lock")
        let opened = try await m.errand(bot, second) { _ in m.verified() }
        check(opened == first && !m.locked, "shortcut after the lock")
        m.verified(false)
    }


    private func talking(_ how: String, _ id: String = "") async throws -> Talk {
        _ = try answering(how)
        try await m.load()
        let own = id.isEmpty ? bot : id
        m.window.go(Place("bot", own))
        await wait("bot page") { m.talk(own).form != nil }
        return m.talk(own)
    }

    private func answered(_ talk: Talk) async {
        talk.send(second)
        await wait("answer", 60) { !talk.running && talk.history.last?.text("text") == first }
        check(talk.fault.isEmpty, "answer: \(talk.fault)")
    }

    private func write(_ text: String) async {
        await enter("message", text)
        await tap("送信")
    }

    private func chatModel() async throws {
        try await put("bot", bot, "instructions", first)
        try await put("bot", bot, "checkIn", "09:05")
        try await put("bot", bot, "model", "xn3v7k")
        try await m.load()
        let still = try answering("cat")
        check(try Connections().read(key) == still, "saved service")
        check(try await m.send(native("models", ["values": still.json])).rows("models").map(\.selfID) == ["xn3v7k"], "models of the service")
        await tap("メニュー")
        await tap("bot:" + bot)
        await wait("bot page") { m.window.place == Place("bot", bot) && m.talk(bot).form != nil }
        await seek("model")
        check(!shows("allow") && !shows("pc"), "buttons below the message")
    }

    private func chatAnswer() async throws {
        let talk = try await talking("cat")
        await write(second)
        await wait("answer", 120) { !talk.running && talk.history.last?.text("text") == first }
        check(talk.fault.isEmpty, "answer: \(talk.fault)")
        await capture("chat")
    }

    private func nextMessage() async throws {
        let stood = Foresight.stand
        defer { Foresight.stand = stood }
        Foresight.stand = "「" + third + "」"
        let talk = try await talking("cat")
        await answered(talk)
        await wait("next message in the empty field") { talk.foresight.text == third }
        check(m.drafts[talk.draft].isEmpty, "next message written before it was taken")
        await wait("conversation offered to the keyboard") { Array(conversation().texts.suffix(2)) == [second, first] }
        let before = conversation()
        check(before.thread == talk.draft && before.people == ["me"], "thread and writer of the conversation")
        check(Set(before.ids).count == before.ids.count, "one identity for each message: \(before.ids)")
        await capture("next-message")
        Foresight.stand = second
        talk.send(first)
        check(talk.foresight.text.isEmpty, "next message kept after sending")
        check(talk.foresight.lines.isEmpty, "conversation kept after sending")
        await wait("next message written again after the answer", 120) { !talk.running && talk.foresight.text == second }
        await wait("conversation after the answer") {
            let now = conversation()
            return Array(now.texts.suffix(2)) == [first, first] && Array(now.ids.prefix(before.ids.count)) == before.ids
        }
    }

    private func conversation() -> (thread: String, people: Set<String>, ids: [String], texts: [String]) {
        guard #available(iOS 18.4, *), let context = (field("message") as? UITextView)?.conversationContext as? UIMessageConversationContext else { return ("", [], [], []) }
        let entries = context.entries.compactMap { $0 as? UIMessageConversationContext.MessageEntry }
        return (context.threadIdentifier ?? "", Set(context.selfIdentifiers), entries.map { $0.entryIdentifier ?? "" }, entries.map { $0.text ?? "" })
    }

    private func chatList() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        let kept = talk.id
        await tap("新しいチャット")
        await wait("new chat") { talk.form != nil && talk.history.isEmpty }
        await tap("会話の一覧")
        await wait("list of chats") { shows("chat:" + kept) }
        await capture("chats")
        await tap("chat:" + kept)
        await wait("opened chat") { talk.id == kept && talk.history.last?.text("text") == first }
    }

    private func chatsFolded() async throws {
        _ = try await talking("cat")
        let place = m.window.place
        await tap("会話の一覧")
        await wait("list to pull") { m.window.listing && button("chats-shade") != nil }
        try await pull(.left, -40)
        check(m.window.listing, "list of chats comes back after a short pull")
        try await pull(.left, -200)
        await wait("list folded by the pull") { !m.window.listing && button("chats-shade") == nil }
        await tap("会話の一覧")
        await wait("list to fold by the shade") { button("chats-shade") != nil }
        await settle()
        guard let shade = button("chats-shade") else { throw Failure("shade of the list") }
        let beside = shade.convert(CGPoint(x: shade.bounds.maxX - 12, y: shade.bounds.midY), to: window)
        check(meter.aside { window.hitTest(beside, with: nil) } === shade, "shade beside the list")
        shade.fire()
        await wait("list folded by the shade") { !m.window.listing && button("chats-shade") == nil }
        await tap("会話の一覧")
        await wait("list to fold by the button") { button("chats-shade") != nil }
        await tap("会話の一覧")
        await wait("list folded by the button") { !m.window.listing && button("chats-shade") == nil }
        check(m.window.place == place && !m.window.menu, "chat stays after the list")
    }

    private func chatSteady() async throws {
        try await put("bot", bot, "background", "fade:#182134,#31234a,alpha=0.35 sparkle:#ffeedd,shape=star,count=18")
        let talk = try await talking("cat")
        await answered(talk)
        await steady(talk)
    }

    private func typedGlass() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        await enter("message", first)
        await wait("send button for the words") { shows("送信") }
        await pause(0.3)
        var drawn: [Int] = []
        var which: [[String]] = []
        for text in ["吾輩", "吾輩は"] {
            Drawn.counts = [:]
            await enter("message", text)
            check(m.drafts[talk.draft] == text && typed("message") == text, "typed message \(text)")
            drawn.append(Drawn.counts["surface"] ?? 0)
            which.append(Drawn.counts.keys.filter { $0.hasPrefix("surface ") }.sorted())
        }
        check(drawn.contains(0), "glass drawn again for every word: \(drawn) \(which)")
    }

    private func chatConverted() async throws {
        let talk = try await talking("cat")
        await compose("message", third)
        await tap("送信")
        await wait("message box emptied of the words being converted") { typed("message") == "" && (field("message") as? UITextView)?.markedTextRange == nil }
        await wait("answer to the words being converted", 120) { !talk.running && talk.history.last?.text("text") == first }
        check(talk.history.contains { $0.text("text") == third }, "sent words that were being converted")
    }

    private func chatAuto() async throws {
        try await put("settings", "", "AiAutoRun", true)
        _ = try await talking("cat")
        await seek("auto")
        apart(["会話の一覧", "bot-pill", "auto", "新しいチャット", "chat-menu"])
        await capture("chat-auto")
        try await put("settings", "", "AiAutoRun", false)
        try await m.load()
        await wait("bar without the mark of running alone") { button("auto") == nil }
    }

    private func chatSettings() async throws {
        _ = try await talking("cat")
        await tap("chat-menu")
        await tap("menu:設定")
        await capture("bot")
        await tap("チャットに戻る")
        await wait("message box again") { field("message") != nil }
        await tap("bot-pill")
        await tap("menu:bot を編集")
        await seek("bot-delete:" + bot)
        check(m.layers.quiet, "a bot is edited without a dialog")
        await tap("チャットに戻る")
        await wait("message box after editing the bot") { field("message") != nil }
    }

    private func chatRoutine() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        let kept = talk.id
        let routine = try await act("make", ["kind": "routine", "workspace": nil]).selfID
        for (key, value) in [("bot", bot), ("prompt", second), ("enabled", false)] as [(String, Any)] { try await put("routine", routine, key, value) }
        try await m.load()
        m.automation("routine", "")
        await tap("routine-run:" + routine)
        await wait("answer to the routine", 120) { !talk.running && talk.id != kept && talk.history.last?.text("text") == first }
        check(talk.fault.isEmpty, "routine: \(talk.fault)")
    }

    @discardableResult
    private func held(_ work: (Talk) async throws -> Void) async throws -> Talk {
        _ = try await stage("hold")
        let talk = try await talking("hold")
        talk.send(first)
        await wait("answer being written") { talk.writing == "名前は" }
        try await work(talk)
        _ = try await stage("go")
        await wait("answer to every message", 120) { !m.talks.values.contains { $0.running } }
        check(talk.fault.isEmpty, "end of the answer: \(talk.fault)")
        return talk
    }

    private func liveActivity() async throws {
        try await held { _ in
            await wait("live activity while the bot answers") { Activity<BotActivity>.activities.contains { $0.activityState == .active } }
        }
        await wait("live activity closed after the answer") { !Activity<BotActivity>.activities.contains { $0.activityState == .active } }
    }

    private func waits(_ talk: Talk, _ text: String) async {
        await write(text)
        await wait("message waiting for its turn") { talk.later.isEmpty && talk.rows.contains { $0.text("text") == text && $0.maybe("wait")?.rows("acts").isEmpty == false } }
    }

    private func heldButtons() async throws {
        try await held { talk in
            await wait("stop button while the message box is empty") { shows("停止") && !shows("送信") }
            await enter("message", third)
            await wait("send button while the bot thinks") { shows("送信") && !shows("停止") }
            await tap("送信")
            await wait("message waiting for its turn") { talk.later.isEmpty && talk.rows.contains { $0.text("text") == third && $0.maybe("wait") != nil } }
        }
    }

    private func heldTakenBack() async throws {
        try await held { talk in
            await waits(talk, "どこで生れたか")
            await waits(talk, third)
            check(talk.fault.isEmpty, "sent while the bot thinks: \(talk.fault)")
            await capture("chat-waiting")
            if let last = talk.rows.last(where: { $0.text("kind") == "me" }) { talk.waiting(last, "cancel") }
            await wait("message taken back") { !talk.rows.contains { $0.text("text") == third } }
        }
    }

    private func heldNow() async throws {
        let talk = try await held { talk in
            await waits(talk, "どこで生れたか")
            await tap("waiting-now")
            await wait("message sent now") { talk.running && talk.rows.last?.text("kind") == "bot" && talk.rows.contains { $0.text("text") == "どこで生れたか" && $0.maybe("wait") == nil } }
            await write(third)
            await wait("another message waiting") { talk.rows.contains { $0.maybe("wait") != nil } }
        }
        check(talk.later.isEmpty && talk.rows.isEmpty, "nothing left to answer")
        check(talk.history.filter { $0.text("kind") == "me" }.map { $0.text("text") } == [first, "どこで生れたか", third], "messages in their order")
        check(!talk.history.contains { $0.text("text").hasPrefix("中止しました") }, "no mark of a stop when a message is sent now")
    }

    private func heldBehind() async throws {
        try await held { talk in
            await tap("新しいチャット")
            await wait("new chat while the bot thinks") { m.talk(bot) !== talk && m.talk(bot).form != nil }
            check(talk.running, "answer goes on behind the new chat")
            m.openChat(bot, talk.id)
            check(m.talk(bot) === talk, "chat of the running answer")
        }
    }

    private func heldApart() async throws {
        let apart = "ニャーニャー泣いて"
        try await held { talk in
            await write(apart)
            await wait("message in its own thread") { button("waiting-thread") != nil }
            await wait("row of the thread over the message box") { m.talks.values.contains { $0.thread != nil && $0.running && button("apart:" + $0.id) != nil } }
            await capture("chat-parallel")
            await tap("waiting-thread")
            await wait("thread of the message") { shows("thread-close") }
        }
        await tap("thread-close")
        await wait("mark of the answered thread") { m.talk(bot).history.contains { $0.text("text") == apart && $0.maybe("thread") != nil } }
    }

    private func attachMenu() async throws {
        _ = try await talking("cat")
        await tap("ファイルを添付")
        await wait("menu of what to attach") { shows("menu:写真") && shows("menu:ファイル") }
        await capture("attach-menu")
    }

    private func chatRestored() async throws {
        let talk = try await talking("cat")
        await write(first)
        await wait("first answer", 120) { !talk.running && talk.history.last?.text("text") == first }
        let kept = talk.id
        m.startChat(talk.bot)
        await wait("another chat") { m.talk(talk.bot).form != nil && m.talk(talk.bot).id != kept }
        await write(first)
        await wait("second answer", 120) { !m.talk(talk.bot).running && m.talk(talk.bot).history.last?.text("text") == first }
        m.openChat(talk.bot, kept)
        await wait("chosen chat") { m.talk(talk.bot).form != nil && m.talk(talk.bot).id == kept }
        m.saveWindows()
        let again = Mobile().talk(talk.bot)
        again.load()
        await wait("chosen chat after a restart") { again.id == kept }
    }

    private func attachedFiles() async throws {
        let talk = try await talking("cat")
        let picture = UIGraphicsImageRenderer(size: CGSize(width: 320, height: 200)).image { page in
            UIColor(red: 0.16, green: 0.5, blue: 0.56, alpha: 1).setFill()
            page.fill(CGRect(x: 0, y: 0, width: 320, height: 200))
        }
        guard let data = picture.pngData() else { throw Failure("画像") }
        talk.attach(data, "q7xk2m.png")
        talk.attach(Data("名前はまだ無い。".utf8), "w8dk3r.txt")
        await wait("files kept for the message") { talk.files.count == 2 && talk.files.allSatisfy { $0.part != nil } }
        await capture("attached")
        await write(first)
        await wait("answer to the files", 120) { !talk.running && talk.history.last?.text("text") == first }
        check(talk.fault.isEmpty && talk.files.isEmpty, "files of a message: \(talk.fault)")
        let sent = talk.history.last { $0.text("kind") == "files" }
        check(sent?.rows("rows").map { $0.text("name") } == ["q7xk2m.png", "w8dk3r.txt"], "files in the chat")
        await capture("attached-sent")
    }

    private func askBefore(_ tool: String) async throws {
        try await put("settings", "", "AiAutonomy", line(["operation": tool, "level": "ask"]))
    }

    private func propose(_ talk: Talk, _ tool: String, _ id: String) async {
        talk.send("{\"tool\":\"\(tool)\",\"args\":\(line(["id": id]))}")
        await wait("question or answer", 120) { talk.asks != nil || !talk.running }
    }

    private func left(_ id: String) async -> Bool { (try? await m.read(screen("list", ["scope": "all"])).rows("rows").contains { $0.selfID == id }) == true }

    private func settledAnswer(_ talk: Talk, _ what: String) {
        check(talk.fault.isEmpty && talk.history.last?.text("kind") == "bot", "answer after \(what): \(talk.fault)")
    }

    private func allowed() async throws {
        try await askBefore("delete_task")
        try await askBefore("delete_ai_bot")
        let made = try await act("add_task", ["scope": "unfiled", "title": first]).selfID
        let next = try await act("add_task", ["scope": "unfiled", "title": second]).selfID
        let talk = try await talking("echo")
        await propose(talk, "delete_task", made)
        check(await left(made), "task kept until it is allowed")
        await tap("pc-always")
        await wait("task deleted after it was allowed") { let kept = await left(made); return !talk.running && !kept }
        settledAnswer(talk, "the change")
        await propose(talk, "delete_task", next)
        await wait("task deleted without asking again") { let kept = await left(next); return !talk.running && !kept }
        settledAnswer(talk, "the change without asking")
        await propose(talk, "delete_ai_bot", m.base.text("mainBotId"))
        await seek("pc-always")
    }

    private func refused() async throws {
        try await askBefore("delete_ai_bot")
        let other = try await act("new_bot").selfID
        let talk = try await talking("echo")
        await propose(talk, "delete_ai_bot", other)
        await seek("pc-always")
        await capture("confirm")
        check(m.shell.rows("bots").contains { $0.selfID == other }, "another kind is asked again")
        await tap("pc-deny")
        await wait("refused") { !talk.running && talk.asks == nil }
        settledAnswer(talk, "the refusal")
        check(m.shell.rows("bots").contains { $0.selfID == other }, "bot kept after the refusal")
    }

    private func offered() async throws -> Talk {
        let talk = try await talking("offer")
        talk.send(first)
        await wait("choices of the bot", 60) { !talk.running && button("choice:見当がつかぬ") != nil }
        return talk
    }

    private func offer() async throws {
        let talk = try await offered()
        check(talk.history.map { $0.text("kind") }.suffix(4) == ["me", "tools", "bot", "choices"], "tool, answer and choices")
        await capture("offer")
    }

    private func offerChosen() async throws {
        let talk = try await offered()
        await tap("choice:見当がつかぬ")
        let asked = m.window
        m.addWindow(Place("timer"))
        await wait("page the bot moved to", 60) { asked.place == Place("list", "all") }
        check(m.window.place == Place("timer"), "window opened after the question")
        await wait("answer after moving", 60) { !talk.running && talk.history.last?.text("kind") == "choices" }
        m.closeWindow(m.active)
        await wait("window of the bot") { m.window === asked }
        await capture("moved")
    }

    private func arranged() async throws {
        let talk = try await talking("offer")
        talk.send("ニャーニャー泣いて")
        await wait("dialog the bot opened", 60) { !talk.running && !m.layers.stack.isEmpty }
        check(m.window.place.kind == "list" && m.window.query(m.window.place.id).int("priority") == 1, "list the bot narrowed")
        check(talk.served().model == "xn3v7k", "model the bot chose")
    }

    private func said(_ talk: Talk, _ kind: String) -> [Record] { talk.history.filter { $0.text("kind") == kind } }

    private func reacted() async throws -> Talk {
        let talk = try await talking("react")
        talk.send(first)
        await wait("reaction of the bot", 60) { !talk.running && button("reaction:👍") != nil }
        return talk
    }

    private func deletedBot() async throws {
        let next = try await act("new_bot").selfID
        try await act("rename_bot", ["id": next, "text": "h6zm9r"])
        let talk = try await talking("cat")
        await answered(talk)
        let chat = talk.id
        m.window.go(Place())
        await wait("page of the deleted bot closed") { button("bot-pill") == nil }
        try await act("delete_bot", ["id": bot])
        try await m.load()
        let main = m.base.text("mainBotId")
        m.window.go(Place("bot", main))
        await wait("page of the main bot") { m.talk(main).form != nil && button("bot-pill") != nil }
        await tap("会話の一覧")
        await tap("chat:" + chat)
        await wait("chat of the deleted bot") { m.talk(main).id == chat && m.talk(main).gone && button("bot-again") != nil }
        m.addWindow(Place("bot", main))
        m.openChat(main, chat)
        let other = m.window
        await wait("chat of the deleted bot in the other tab") { m.talk(main, other).gone }
        m.addWindow(Place("bot", main))
        m.openChat(main, chat)
        let away = m.window
        await wait("chat of the deleted bot in the third tab") { m.talk(main, away).gone }
        m.openChat(next)
        await wait("new chat of the other bot in the third tab") { m.talk(next, away).form != nil }
        m.talk(next, away).send(first)
        if await !wait("another chat in the third tab", 60, { !m.talk(next, away).running && said(m.talk(next, away), "bot").count == 1 }) {
            let now = m.talk(next, away)
            flaw("third tab: running \(now.running), history \(now.history.map { $0.text("kind") }), fault \(now.fault), failed \(now.failed)")
        }
        let apart = m.talk(next, away).id
        m.select(0)
        await wait("first tab again") { button("bot-again") != nil }
        await enter("message", second)
        check(views(window).contains { ($0 as? TouchView).map { $0.accessibilityIdentifier == "送信" && !$0.enabled } ?? false }, "message to a deleted bot")
        await capture("bot-gone")
        await tap("bot-again")
        await tap("menu:h6zm9r")
        await wait("chat of the chosen bot") { m.window.place.id == next && m.talk(next).id == chat && m.talk(next).form != nil && button("bot-again") == nil }
        check(m.drafts[m.talk(next).draft] == second, "draft in the chat of the chosen bot")
        await wait("chosen bot in the other tab") { other.place.id == next && m.talk(next, other).id == chat && !m.talk(next, other).gone }
        check(!apart.isEmpty && apart != chat && m.talk(next, away).id == apart && away.place.id == next, "other chat still in the third tab")
        m.closeWindow(2)
        m.closeWindow(1)
        await tap("送信")
        await wait("answer of the chosen bot", 60) { !m.talk(next).running && said(m.talk(next), "bot").count == 2 }
    }

    private func reaction() async throws {
        let talk = try await reacted()
        check(said(talk, "me").count == 1 && said(talk, "bot").isEmpty, "answer with only a reaction")
        await capture("reaction")
        let chat = talk.id
        await tap("新しいチャット")
        await wait("chat without reactions") { talk.history.isEmpty }
        talk.open(chat)
        await wait("reaction after opening again") { talk.id == chat && button("reaction:👍") != nil }
    }

    private func reactionChosen() async throws {
        let talk = try await reacted()
        _ = try answering("cat")
        try await m.load()
        await hold("said-me")
        await tap("menu:リアクションを付ける")
        await wait("list of reactions") { button("react:👍") != nil }
        await capture("reactions")
        await enter("pick-search", "いいね")
        await wait("reactions by name") { button("react:🎉") == nil }
        await tap("react:👍")
        await wait("reaction of both") { said(talk, "me").first?.rows("reactions").first?.flag("both") == true }
        await capture("reaction-both")
        await tap("reaction:👍")
        await wait("reaction taken off") { said(talk, "me").first?.rows("reactions").first?.flag("both") == false }
    }

    private func answerUnderReaction() async throws {
        let talk = try await reacted()
        _ = try answering("cat")
        try await m.load()
        await write(second)
        await wait("answer under the reaction", 60) { !talk.running && said(talk, "bot").count == 1 }
    }

    private func reactionHeard() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        await hold("said-bot")
        await tap("menu:リアクションを付ける")
        await tap("react:🎉")
        await wait("answer to the reaction", 60) { !talk.running && said(talk, "bot").count == 2 && button("reaction:🎉") != nil }
        await capture("reaction-heard")
    }

    private func rewritten() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        await hold("said-me")
        await tap("menu:編集")
        await enter("rewrite", third)
        await capture("rewrite")
        await tap("rewrite-done")
        await wait("answer to the rewritten message", 60) { !talk.running && said(talk, "me").first?.text("text") == third && said(talk, "bot").count >= 1 }
        check(said(talk, "me").first?.flag("edited") == true, "mark of the rewritten message")
    }

    private func lengthen(_ talk: Talk) async {
        for count in 1...3 {
            talk.send(Array(repeating: first, count: 12).joined(separator: "\n"))
            await wait("long chat", 60) { !talk.running && talk.fault.isEmpty && said(talk, "bot").count == count }
        }
    }

    func leaveLongChat() async throws {
        await wait("main bot", 60) { !m.base.text("mainBotId").isEmpty }
        await lengthen(try await talking("cat", m.base.text("mainBotId")))
        m.window.go(Place("list", "all"))
    }

    private func longChat() async throws {
        let talk = try await talking("cat")
        await lengthen(talk)
        guard let page = chatPage else { return check(false, "page of the chat") }
        await wait("end of the new answer") { page.contentOffset.y >= page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height - 4 }
        await settle(1)
        await lift(page, 300)
        await wait("button to the end of the chat") { shows("to-bottom") }
        await capture("to-bottom")
        await tap("to-bottom")
        await wait("end of the chat") { button("to-bottom") == nil }
        await settle(1)
        page.contentOffset.y += page.bounds.height * 2
        await wait("rows back on the screen") { page.contentOffset.y <= page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height + 4 }
    }

    private func languageKept() async throws {
        let before = Words.chosen
        for code in ["en", "ja", ""] {
            Words.choose(code)
            Words.load()
            check(Words.chosen == code, "language \(code) kept, not \(Words.chosen)")
            m.settings("AppLook")
            await settle(0.5)
            m.layers.clear()
            check(Words.chosen == code, "language \(code) after the settings, not \(Words.chosen)")
        }
        m.settings("Language")
        await tap("choice:Language:ja")
        await wait("language picked from the list") { Words.chosen == "ja" }
        check(!Words.grown && field("language-search") == nil, "a search box with no added language")
        m.layers.clear()
        Words.choose(before)
    }

    private func buttonSizes() async throws {
        try await put("settings", "", "AiAutoRun", true)
        _ = try await talking("cat")
        await enter("message", second)
        dismissKeyboard()
        await seek("auto")
        let header = ["メニュー", "app-menu"], chat = ["会話の一覧", "bot-pill", "auto", "新しいチャット", "chat-menu"], ends = ["ファイルを添付", "送信"]
        var small: CGFloat = 0
        for size in Buttons.sizes {
            m.resize(size)
            await settle(0.5)
            check(Buttons.chosen == size, "buttons at \(size) kept, not \(Buttons.chosen)")
            for bar in [header, chat, ends] {
                apart(bar)
                for tag in bar {
                    let rect = button(tag)?.rect ?? .zero
                    check(rect.width >= TOUCH - 0.5 && rect.height >= TOUCH - 0.5, "\(tag) at \(size) as large as a finger, not \(rect.size)")
                }
            }
            check(shows("app-menu"), "app menu on the screen at \(size)")
            let orb = button("送信")?.rect.width ?? 0
            check(orb >= small, "orb of \(orb) at \(size) after \(small)")
            small = orb
        }
        await capture("buttons-largest")
        await tap("app-menu")
        let names = ["配色", "タブを追加", "bots", "通知", "プロファイル", "設定"]
        await wait("app menu", 5) { names.allSatisfy { button($0) != nil } }
        if let first = button("配色")?.rect, let next = button("タブを追加")?.rect {
            let cell = next.midX - first.midX
            for name in names { check(measure(tr(name), Size.XS) <= cell, "\(name) whole in a cell of \(cell)") }
        }
        m.layers.closeMenus()
        for (room, orbs) in [(355, 4), (355, 3), (600, 4)] as [(CGFloat, Int)] {
            let orb = orbThatFits(room, orbs: orbs, pill: 61, most: 64)
            check(orb >= TOUCH && CGFloat(orbs) * (orb + u(4)) + 61 + Capped.words(orb) <= room, "buttons of \(orb) in \(room)")
            check((orb == 64) == (room == 600 || orbs == 3), "buttons of \(orb) as large as chosen in \(room)")
        }
        m.resize(100)
        m.settings("Display")
        await seek("choice:ButtonSize:100")
        m.resize(140)
        await settle(0.5)
        m.layers.clear()
        await settle(0.5)
        check(Buttons.chosen == 140, "size chosen elsewhere while the settings were open, not \(Buttons.chosen)")
        m.settings("Display")
        await seek("choice:ButtonSize:140")
        m.layers.clear()
        await settle(0.5)
        check(Buttons.chosen == 140, "size after opening and closing the settings, not \(Buttons.chosen)")
        m.settings("Display")
        await tap("choice:ButtonSize:\(Buttons.standard)")
        check(Buttons.chosen == Buttons.standard && UserDefaults.standard.object(forKey: Buttons.key) == nil, "usual size of the buttons")
        m.layers.clear()
    }

    private func step(_ from: [CGFloat], _ to: [CGFloat]) -> (gap: CGFloat, move: CGFloat) {
        (max(abs(from[1] - from[0]), abs(to[1] - from[0])), abs(to[0] - from[0]))
    }

    private func leap(_ step: (gap: CGFloat, move: CGFloat)) -> (gap: CGFloat, move: CGFloat, jumped: Bool) {
        (step.gap, step.move, step.gap > 8 && step.move > step.gap * 0.6)
    }

    private func glides() async throws {
        check(Stick.lift(top: 8, height: 300, head: 30, gap: 4) == 0, "heading of a card below the top")
        check(Stick.lift(top: 3, height: 300, head: 30, gap: 4) == 1, "heading held at the top")
        check(Stick.lift(top: -265, height: 300, head: 30, gap: 4) == 269, "heading near the end of its card")
        check(Stick.lift(top: -280, height: 300, head: 30, gap: 4) == 270, "heading leaving with its card")
        check(Glide.next(from: 100, to: 100, after: 0.016) == 100, "no move at the end")
        check(Glide.next(from: 99.6, to: 100, after: 0.016) == 100, "last half point in one move")
        check((1...50).contains(Glide.next(from: 0, to: 100, after: 0.016)), "part of the way down")
        check((50...99).contains(Glide.next(from: 100, to: 0, after: 0.016)), "part of the way up")
        check(Glide.clamped(from: 140, to: 100, end: 100, room: 600), "content that shrank by a row")
        check(!Glide.clamped(from: 140, to: 120, end: 100, room: 600), "move that stops before the end")
        check(!Glide.clamped(from: 400, to: 100, end: 100, room: 600), "move of half a page")
        check(Glide.clamped(from: 399, to: 100, end: 100, room: 600), "move under half a page")
        check(Glide.snapped(from: 41, to: 0, top: 0), "reset to the top")
        check(!Glide.snapped(from: 40, to: 0, top: 0), "last step of a move to the top")
        check(!Glide.snapped(from: 400, to: 1, top: 0), "move that stops below the top")
        check(!leap(step([679, 756], [697, 708])).jumped, "step toward the end from before a row left")
        check(leap(step([756, 756], [708, 708])).jumped, "move at the end as a row left")
        let talk = try await talking("cat")
        await lengthen(talk)
        await settle(1)
        guard let page = chatPage else { return check(false, "page of the chat") }
        func end() -> CGFloat { page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height }
        let film = Film { [self] in
            let mine = views(window).filter { $0 is TouchView && $0.accessibilityIdentifier == "said-me" }.map { $0.convert($0.bounds, to: window).minY }
            return [page.contentOffset.y, end(), page.contentSize.height, page.adjustedContentInset.bottom, page.bounds.height, mine.max() ?? 0]
        }
        talk.send(second)
        await wait("answer that glides", 60) { !talk.running && said(talk, "bot").count == 4 }
        await settle(1)
        film.stop()
        let steps = zip(film.frames, film.frames.dropFirst()).map { leap(step($0, $1)) }
        let jumps = steps.filter { $0.jumped }.map { (gap: $0.gap, move: $0.move) }
        check(steps.contains { $0.move > 1 }, "chat moved to the new message")
        for at in steps.indices.filter({ steps[$0].jumped }).prefix(3) {
            for frame in max(0, at - 3)...min(film.frames.count - 1, at + 4) { say("Jump at \(at), frame \(frame): \(film.frames[frame])") }
        }
        check(jumps.isEmpty, "chat jumped by \(jumps.prefix(8))")
        check(abs(page.contentOffset.y - end()) < 2, "chat rests at the end, \(page.contentOffset.y) of \(end())")
        await lift(page, 300)
        await settle(1)
        let read = page.contentOffset.y
        talk.writing = first
        await settle(1)
        check(abs(page.contentOffset.y - read) < 2, "place kept while reading above, \(page.contentOffset.y), not \(read)")
        talk.writing = ""
    }

    private func threaded() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        await hold("said-bot")
        await tap("menu:スレッド")
        await wait("thread") { shows("thread-close") }
        guard let of = talk.branch else { return check(false, "message of the thread") }
        let thread = m.thread(talk, of, m.window)
        await wait("start of the thread") { thread.form?.text("root").isEmpty == false }
        await capture("thread-new")
        thread.send(second)
        await wait("answer in the thread", 60) { !thread.running && thread.history.contains { $0.text("kind") == "bot" } }
        check(!shows("chat-menu"), "thread over the whole chat")
        await capture("thread")
        await feels("thread closes", most: 16) { await tap("thread-close") }
        await wait("mark of the thread") { button("thread-close") == nil && button("thread:\(of.at)") != nil }
        await capture("thread-mark")
        await tap("thread:\(of.at)")
        await wait("thread to pull") { button("thread-close") != nil }
        try await feels("thread pulled back", most: 16) { try await pull(.right, 200) }
        await wait("thread folded by the pull") { talk.branch == nil && button("thread-close") == nil }
    }

    private func threadDraft() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        guard let row = talk.history.last(where: { $0.text("kind") == "bot" }) else { return check(false, "message of the thread") }
        let of = talk.of(row)
        check(!of.seat.isEmpty, "seat of the message")
        m.drafts["chat:\(of.chat)/\(of.at)"] = "k92cvb"
        try m.drafts.save()
        try m.drafts.load(key)
        talk.load()
        await wait("draft moved to its message") { m.drafts["chat:\(of.key)"] == "k92cvb" && m.drafts["chat:\(of.chat)/\(of.at)"].isEmpty }
        await hold("said-bot")
        await tap("menu:スレッド")
        await wait("draft in the thread") { shows("thread-close") && talk.branch.map { m.drafts[m.thread(talk, $0, m.window).draft] } == "k92cvb" }
        await tap("thread-close")
    }

    private func firstMessage() async throws {
        let talk = try await talking("cat")
        await single()
        await enter("message", second)
        await wait("keyboard over the empty chat") { field("message")?.isFirstResponder == true }
        await pause(0.6)
        await still("first message") {
            await tap("送信")
            await wait("answer to the first message", 120) { !talk.running && talk.history.last?.text("text") == first }
            await pause(0.5)
        }
    }

    private func firstMessageWithFile() async throws {
        let talk = try await talking("cat")
        talk.attach(Data(third.utf8), "w8dk3r.txt")
        await wait("file kept for the first message") { talk.files.count == 1 && talk.files.allSatisfy { $0.part != nil } }
        await enter("message", second)
        dismissKeyboard()
        await pause(0.6)
        await still("first message with a file") {
            await still("file of the first message", "file:w8dk3r.txt") {
                await tap("送信")
                await wait("answer to the first message with a file", 120) { !talk.running && talk.history.last?.text("text") == first }
                await pause(0.5)
            }
        }
        check(talk.history.map { $0.text("kind") } == ["time", "files", "me", "bot"], "time, file, message and answer in the chat")
    }

    private func writing() async throws {
        let talk = try await talking("cat")
        func answers() -> Int { views(window).filter { $0 is TouchView && $0.accessibilityIdentifier == "said-bot" }.count }
        await answered(talk)
        await seek("said-bot")
        let replies = talk.history.filter { $0.text("kind") == "bot" }.count
        await wait("bubble of the written answer gone") { answers() == replies }
        let earlier = answers()
        talk.writing = "\(first)\(first)"
        await wait("answer while it is written") { answers() > earlier }
        await capture("writing")
        talk.writing = ""
    }

    private func modelsOfChats() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        let chat = talk.id
        talk.choose(["model": "xn3v7k"])
        check(m.ownChoices().map(bot)["model"] == "xn3v7k", "model for the jobs of the bot")
        await tap("新しいチャット")
        if !(await wait("another chat") { talk.form != nil && talk.history.isEmpty }) {
            say("Chat \(talk.id) after \(chat), running \(talk.running), kept \(m.talk(bot) === talk), history \(talk.history.count), fault \(talk.fault)")
        }
        talk.choose(["model": "default"])
        await answered(talk)
        let other = talk.id
        talk.open(chat)
        await wait("model of the first chat") { talk.id == chat && talk.served().model == "xn3v7k" }
        talk.open(other)
        await wait("model of the other chat") { talk.id == other && !talk.history.isEmpty && talk.served().model == "default" }
        let earlier = "talk.\(m.profile).\(bot).\(other)"
        m.prefs.set(line(["model": "xn3v7k"]), forKey: earlier)
        try await m.load()
        await wait("model kept by an earlier version") { talk.served().model == "xn3v7k" && m.prefs.object(forKey: earlier) == nil }
    }

    private func selectWords() async throws {
        let talk = try await talking("cat")
        await answered(talk)
        func selectable() -> Int { views(window).compactMap { $0 as? UITextView }.filter { !$0.isEditable && $0.isSelectable && $0.text.contains(first) }.count }
        await seek("said-bot")
        let shown = selectable()
        await hold("said-bot")
        await tap("menu:一部を選択")
        await wait("words to select") { selectable() > shown }
        await capture("select")
    }

    private func serviceGroup() async throws {
        _ = try await talking("cat")
        await openServices()
        let groups = Dictionary(grouping: m.services()) { $0.text("group") }
        guard let group = groups.first(where: { entry in !entry.key.isEmpty && !entry.value.contains { m.called($0).contains(entry.key) } }) else { throw Failure("group") }
        await enter("pick-search", group.key)
        for row in group.value { await seek("service:" + row.selfID) }
    }

    private func serviceUnset() async throws {
        let talk = try await talking("cat")
        let (usual, own) = (Seat(m: m).served().id, talk.served().id)
        let last = m.shelved(m.services()).last
        check(last?.unset == true && last?.rows.contains { $0.selfID == "gemini" } == true, "services without a key come last")
        await openServices()
        await enter("pick-search", "Gemini")
        await tap("service:gemini")
        await wait("settings of the service without a key") { m.fitting == "gemini" && shows("dialog-close") && field("key") != nil }
        check(Seat(m: m).served().id == usual && talk.served().id == own, "a service without a key is not chosen")
        await rest()
        m.settings("AiBots")
        await tap("bot-row:" + bot)
        await tap("bot-service")
        await enter("pick-search", "Gemini")
        await tap("service:gemini")
        await wait("settings from the bot") { m.fitting == "gemini" && shows("dialog-close") && field("key") != nil }
        check(Seat(m: m).served().id == usual && talk.served().id == own, "the bot keeps its service")
        await rest()
        m.setUp("gemini")
        await wait("settings to save the key") { shows("dialog-close") && field("key") != nil }
        let before = try m.connections.read(key)
        try m.stand(nil)
        let kept = Seat(m: m).served().id
        await enter("key", "h4q9xw")
        await tap("key-save")
        await wait("service with its key") { !m.unset("gemini") }
        check(m.standard.isEmpty && Seat(m: m).served().id == kept, "saving a key does not choose the service")
        await tap("key-delete")
        await wait("service without its key") { m.unset("gemini") }
        try m.stand(before)
    }

    private func keyWithoutModels() async throws {
        guard let service = m.services().first(where: { $0.selfID == "gemini" }) else { throw Failure("service") }
        var entered = Connection.make(service)
        (entered.endpoint, entered.token) = ("https://q7xk2mvp.example", "h4q9xw")
        check(entered.model.isEmpty, "service without a model")
        m.keep(service, entered)
        check(try Connections().option(key, "gemini", m.services()) == entered, "key kept before the models load")
        await wait("models that fail to load") { m.listed(entered)?.fault.isEmpty == false }
        check(try Connections().option(key, "gemini", m.services()) == entered, "key kept after the models fail to load")
        m.unsaved = [:]
        check(m.connection(service) == entered && !m.unset("gemini"), "key read again")
        m.dropKey(Seat(m: m, fit: "gemini").served())
        check(try Connections().option(key, "gemini", m.services())?.token == "" && m.unset("gemini"), "deleted key")
        m.forget(service)
    }

    private func twoPanes() -> Terminal {
        m.window.go(Place("terminal"))
        let shell = m.window.terminal
        shell.add(Console())
        return shell
    }

    private func terminalOfTask() async throws {
        await tap("task:" + task)
        await tap("task-terminal")
        let shell = m.window.terminal
        check(m.window.place == Place("terminal") && shell.panes.count == 1 && shell.pane.title == first, "terminal of the task")
        await enter("terminal-input", "tasks", done: true)
        await wait("task list") { !shell.pane.busy && shell.console.output.contains(third) }
    }

    private func terminalGh() async throws {
        m.window.go(Place("terminal"))
        let shell = m.window.terminal
        await enter("terminal-input", "gh --version", done: true)
        await wait("gh") { !shell.pane.busy && shell.console.output.contains("gh version") }
        await tap("terminal-menu")
        await tap("menu:画面を消す")
        await wait("cleared terminal") { shell.console.parts.isEmpty && button("terminal-menu") == nil }
    }

    private func terminalPanes() async throws {
        m.window.go(Place("terminal"))
        let shell = m.window.terminal
        await tap("pane-add")
        await tap("pane-here")
        await enter("terminal-input", "k92cvb")
        await tap("pane:0")
        check(shell.panes.map { ($0 as? Console)?.input } == ["", "k92cvb"], "input of each pane")
        await capture("terminal")
    }

    private func pageBesideTerminal() async throws {
        m.window.go(Place("terminal"))
        let shell = m.window.terminal
        shell.console.input = "k92cvb"
        await tap("pane-add")
        await tap("pane-page")
        await wait("page in the row of terminals") { shell.panes.map(\.kind) == ["terminal", "browser"] && m.window.place == Place("browser") && field("browser-url") != nil }
        await capture("terminal-and-page")
        await tap("pane:0")
        await wait("terminal chosen in the row") { m.window.place == Place("terminal") && field("terminal-input") != nil }
        m.window.go(Place("browser"))
        check(shell.index == 1, "page opened again")
        shell.close(1)
        check(shell.panes.map(\.kind) == ["terminal"], "page closed")
    }

    private func grouped() async throws -> (shell: Terminal, group: Int) {
        let shell = twoPanes()
        await hold("pane:1")
        await tap("menu:新しいグループに追加")
        m.naming = ""
        guard let group = shell.strip.groups.first?.int("id") else { throw Failure("group of terminals") }
        return (shell, group)
    }

    private func groupFilled() async throws {
        let (shell, _) = try await grouped()
        await hold("pane:0")
        await tap("menu:グループに追加")
        await tap("menu:グループ 1")
        check(shell.strip.groups.first?.strings("tabs").count == 2, "terminals in a group")
        await capture("terminal-group")
        await hold("pane:0")
        await tap("menu:グループから外す")
        check(shell.strip.groups.first?.strings("tabs").count == 1, "terminal out of the group")
    }

    private func groupFolded() async throws {
        let (shell, group) = try await grouped()
        let inside = shell.strip.groups.first?.strings("tabs") ?? []
        await tap("group:\(group)")
        check(!inside.contains(shell.pane.id) && shell.strip.hides(inside.first ?? ""), "folded group")
        await settle()
        check(!m.layers.quiet && shows("group:\(group)"), "list open after folding")
        await tap("group:\(group)")
        await tap("pane:\(shell.index == 0 ? 1 : 0)")
        await wait("list closed by a choice") { m.layers.quiet }
        await hold("group:\(group)")
        await tap("menu:名前を変更")
        await enter("name", "m2c7yd8r", done: true)
        await wait("name of the group") { m.naming.isEmpty && shell.strip.groups.first?.text("name") == "m2c7yd8r" }
        await hold("group:\(group)")
        await tap("menu:グループを解除")
        check(shell.strip.groups.isEmpty && shell.panes.count == 2, "group let go")
    }

    private func groupClosed() async throws {
        let (shell, group) = try await grouped()
        guard let waiting = shell.panes.first(where: { shell.strip.groups.first?.strings("tabs").contains($0.id) == true }) else { throw Failure("terminal in the group") }
        (waiting as? Console)?.input = "k92cvb"
        await hold("group:\(group)")
        await tap("menu:グループを閉じる")
        check(shell.panes.count == 1 && shell.background.contains { $0 === waiting }, "closed terminal in the background")
        await tap("pane-background")
        await capture("terminal-background")
        await tap("background:0")
        check(shell.pane === waiting && shell.background.isEmpty, "terminal back from the background")
    }

    private func terminalEnded() async throws {
        let shell = twoPanes()
        shell.console.input = "k92cvb"
        shell.close(shell.index)
        await tap("pane-background")
        await tap("background-end:0")
        check(shell.background.isEmpty && shell.panes.count == 1, "ended terminal")
    }

    private func webPage() async -> Browsing {
        m.window.go(Place("browser"))
        let web = m.window.browser
        await wait("place of the first page") { web.web.window === window }
        web.web.loadHTMLString(
            "<title>m5zx82</title><body style='font:17px sans-serif;padding:24px'><h1>\(first)</h1><p>\(second)</p></body>", baseURL: URL(string: "https://a7k4bv.invalid/")
        )
        await wait("page", 90) { web.host == "a7k4bv.invalid" && web.title == "m5zx82" && !web.loading }
        return web
    }

    private func browserPage() async throws {
        let web = await webPage()
        let passkey = await told(web.web, "typeof PublicKeyCredential")
        check(passkey == "undefined", "no passkeys offered without the permission")
        check(Passkeys.granted(Data("<key>com.apple.developer.web-browser.public-key-credential</key>".utf8)), "profile with the permission")
        check(!Passkeys.granted(Data("<key>application-identifier</key>".utf8)), "profile without the permission")
        await capture("browser")
        let top = views(window).first { $0.accessibilityIdentifier == "browser-reload" }.map { $0.convert($0.bounds, to: window).maxY } ?? 0
        check(Look.foot == window.safeAreaInsets.bottom, "dock measured from the bottom of the screen")
        let paper = web.web.convert(web.web.bounds, to: window)
        check(top > 0 && web.web.scrollView.contentInset.top >= top && web.web.scrollView.contentOffset.y <= -top, "page below the floating bars")
        check(paper == window.bounds && web.web.scrollView.contentInset.bottom >= Dock.height, "end of the page above the dock")
        guard #available(iOS 26.0, *) else { return }
        let scroll = web.web.scrollView
        web.web.loadHTMLString("<title>h6rk2d</title><body style='height:3000px'></body>", baseURL: URL(string: "https://a7k4bv.invalid/"))
        await wait("long page", 90) { web.title == "h6rk2d" && !web.loading && scroll.contentSize.height > scroll.bounds.height }
        let start = -scroll.contentInset.top
        scroll.contentOffset.y = start
        check(scroll.topEdgeEffect.isHidden, "clear top of the page at its start")
        scroll.contentOffset.y = start + 400
        check(!scroll.topEdgeEffect.isHidden, "blurred top of the scrolled page")
        scroll.contentOffset.y = start
        check(scroll.topEdgeEffect.isHidden, "clear top of the page back at its start")
    }

    private func browserClock() async throws {
        let web = await webPage()
        func clock() -> UIStatusBarStyle? { window.rootViewController?.preferredStatusBarStyle }
        func page(_ colour: String, _ host: String) async {
            web.web.loadHTMLString("<title>\(host)</title><body style='background:\(colour)'></body>", baseURL: URL(string: "https://\(host).invalid/"))
            await wait("page of \(colour)", 90) { web.host == "\(host).invalid" && !web.loading }
        }
        await page("#000", "q5m38g")
        await wait("light clock over a dark page") { clock() == .lightContent }
        await page("#fff", "w3p8rk")
        await wait("dark clock over a light page") { clock() == .darkContent }
        try await darken()
        await wait("dark clock over a light page of the dark app") { clock() == .darkContent }
        m.window.go(Place())
        await wait("clock of the app away from the page") { clock() == .lightContent }
    }

    private func browserLinks() async throws {
        let web = await webPage()
        web.hold(URL(string: "https://a7k4bv.invalid:443/a"))
        await wait("same site") { shows("download-signed") }
        for other in ["https://a7k4bv.invalid:9443/a", "https://q5m38g.invalid/a"] {
            web.hold(URL(string: other))
            await wait("another site") { shows("download-save") && button("download-signed") == nil }
        }
        await tap("download-close")
    }

    private func browserFind() async throws {
        let web = await webPage()
        await tap("browser-menu")
        await tap("menu:ページ内を検索")
        await enter("browser-find", "k92cvb")
        await wait("missing words") { web.missing }
        await enter("browser-find", "名前")
        await wait("found words") { !web.missing }
        await tap("browser-find-close")
    }

    private func browserTranslation() async throws {
        let web = await webPage()
        web.translator = { $0.map { _ in "q5m38g" } }
        defer { web.translator = nil }
        await tap("browser-menu")
        await capture("translate-menu")
        await tap("menu:ページを翻訳")
        await wait("translated page") { await told(web.web, "document.body.innerText").contains("q5m38g") }
        await capture("translated-page")
        let translated = await told(web.web, "document.body.innerText")
        check(!translated.contains(first) && !translated.contains(second), "words of the page replaced")
        await tap("browser-menu")
        await tap("menu:原文に戻す")
        await wait("original page") { await told(web.web, "document.body.innerText").contains(first) }
        let original = await told(web.web, "document.body.innerText")
        check(original.contains(second) && !original.contains("q5m38g"), "original words back")
        await tap("browser-menu")
        await wait("translation offered again") { shows("menu:ページを翻訳") }
        m.layers.clear()
    }

    private func fetchTwo() {
        m.window.go(Place("browser"))
        for name in ["k92c.bin", "w3p8.bin"] {
            let id = m.fetched.run(m.profile, ["fetched": "start", "url": "https://q7xk2mvp.example/k92c", "name": name])
            m.fetched.run(m.profile, ["fetched": "done", "id": id, "name": name, "size": 2048, "place": ""])
        }
    }

    private func downloads() async throws {
        fetchTwo()
        await tap("downloads")
        await capture("downloads")
        await tap("download-remove:1")
        check(m.fetched.shown(m.profile).rows("rows").map { $0.text("name") } == ["w3p8.bin"], "removed download")
    }

    private func downloadsCleared() async throws {
        fetchTwo()
        await tap("downloads")
        await tap("downloads-settings")
        await seek("download-folder")
        await tap("dialog-close")
        await tap("downloads")
        await tap("downloads-clear")
        check(!m.fetched.has(m.profile), "cleared downloads")
    }

    private func titleKept() async throws {
        await openTask(task)
        await tap("detail-title")
        await enter("title-input", third)
        await tap("detail-close")
        await wait("title kept by the close") { await sheet(task).text("title") == third }
    }

    private func commentKept() async throws {
        await openTask(task)
        await enter("composer", "k92cvb")
        await tap("detail-close")
        await wait("closed task") { m.window.task.isEmpty }
        await tap("task:" + task)
        await wait("kept comment") { typed("composer") == "k92cvb" }
        m.keep()
        let saved = Drafts()
        try saved.load(key)
        check(saved["comment:" + task] == "k92cvb", "saved comment")
        try saved.load("r95v4f")
        check(saved["comment:" + task].isEmpty, "comment of another profile")
    }

    private func longTimeline() async throws -> [String] {
        var made: [String] = []
        for _ in 0..<20 { made.append(try await act("comment", ["id": task, "body": first]).selfID) }
        try await m.load()
        return made
    }

    private func longTask() async throws {
        _ = try await longTimeline()
        await openTask(task)
        await wait("whole task") { field("composer") != nil }
        await pause(0.5)
        let stamp = m.stamp
        Drawn.counts = [:]
        await enter("composer", third)
        check(m.stamp != stamp || Drawn.counts["comment"] == nil, "comments drawn again while typing: \(Drawn.counts)")
        check(m.stamp != stamp || Drawn.counts["task prop"] == nil, "fields drawn again while typing: \(Drawn.counts)")
        check(m.drafts["comment:" + task] == third, "typed comment")
    }

    private func soughtComment() async throws {
        let made = try await longTimeline()
        m.window.comment = made[10]
        m.window.task = task
        await wait("sought comment on the screen") { shows("bubble:" + made[10]) }
        await wait("last comment below") { button("bubble:" + made[19]) != nil }
    }

    private func botByRomaji() async throws {
        let bot = try await act("new_bot").selfID
        try await act("rename_bot", ["id": bot, "text": "えて"])
        try await m.load()
        await openTask(task)
        await enter("composer", "@e")
        await tap("mention:えて")
        await wait("bot found by romaji") { typed("composer") == "@えて " }
    }

    private func unfinished(_ entries: [(kind: String, name: String)]) throws {
        let made: [Record] = entries.map { kind, name in
            let fields: [Record] = [["id": name, "name": "名前", "choices": [Any]()]]
            let source: Record = ["kind": kind, "id": NSNull(), "title": "を追加", "values": [name: "", "description": ""], "fields": fields]
            return ["source": source, "values": [name: first, "description": second]]
        }
        try JSONSerialization.data(withJSONObject: made).write(to: Drafts.folder().appendingPathComponent("\(key).json"))
        try m.drafts.save()
        try m.drafts.load(key)
        check(m.drafts.left.count == made.count, "texts of an earlier version")
    }

    private func leftDropped() async throws {
        try unfinished([("task", "title"), ("workspace", "name"), ("bot", "name")])
        await tap("メニュー")
        await tap("書きかけ")
        await tap("draft-drop:2")
        await wait("dropped text") { m.drafts.left.count == 2 }
        try m.drafts.load(key)
        check(m.drafts.left.map { $0.obj("source").text("kind") } == ["task", "workspace"], "texts beside the dropped one")
    }

    private func leftTask() async throws {
        try unfinished([("task", "title"), ("workspace", "name")])
        await tap("メニュー")
        await tap("書きかけ")
        await tap("draft-go:0")
        await wait("task that goes on") { !m.window.task.isEmpty }
        let going = await sheet(m.window.task)
        check(going.text("title") == first && going.text("description") == second, "words of the task that goes on")
        try m.drafts.load(key)
        check(m.drafts.left.map { $0.obj("source").text("kind") } == ["workspace"], "text left after the task")
        try await act("delete_tasks", ["ids": [going.selfID]])
        await tap("detail-close")
        check(await sheet(going.selfID).isEmpty, "deleted task")
    }

    private func leftSpace() async throws {
        try unfinished([("workspace", "name")])
        await tap("メニュー")
        await tap("書きかけ")
        await tap("draft-go:0")
        await wait("workspace that goes on") { m.shell.rows("workspaces").contains { $0.text("name") == first } }
        try m.drafts.load(key)
        check(m.drafts.left.isEmpty, "nothing left to go on with")
    }

    private func leftLinks() async throws {
        m.drafts.hold("k92cvb", [json(["url": "q7xk2m", "title": "pn3b4m"])])
        try m.drafts.save()
        try m.drafts.load(key)
        check(m.drafts.about("k92cvb").map { $0.text("title") } == ["pn3b4m"], "links kept with an unfinished message")
        m.drafts.hold("k92cvb", [])
        check(m.drafts.about("k92cvb").isEmpty, "links let go")
    }

    private func openSpaceDeleted() async throws {
        let made = try await act("new_workspace").selfID
        try await m.load()
        m.window.go(Place("list", made))
        await wait("open workspace") { m.window.place == Place("list", made) && m.space(made) != nil }
        try await act("delete_workspace", ["id": made])
        try await m.load()
        await wait("home after the open workspace is deleted") { m.window.place == Place() && m.window.back.allSatisfy { $0.kind != "list" || m.space($0.id) != nil || ["all", "unfiled"].contains($0.id) } }
        await pause(0.5)
        check(m.layers.notice == nil, "no error for the deleted workspace")
    }

    private func conditions() async throws {
        m.window.go(Place())
        await wait("home before every task") { shows("card:" + space) && field("list-search") == nil }
        m.window.go(Place("list", "all"))
        await enter("list-search", "吾輩")
        await wait("search kept by the list") { m.window.query("all").text("q") == "吾輩" }
        m.window.ask("all", ["sort": 2, "tab": "closed", "limit": 120])
        await tap("メニュー")
        await tap("space:" + space)
        if !(await wait("search in the next workspace") { typed("list-search") == "吾輩" }) { say("Lists \(m.window.lists) at \(m.window.place)") }
        let query = m.window.query(space)
        check(query.int("sort") == 2 && query.text("tab") == "closed" && query["limit"] == nil, "conditions in the next workspace")
        m.window.lists = [:]
        let window = Window().earlier(["location": ["tab": "tasks"], "workspace": "unfiled", "query": "吾輩", "filter": "finished", "order": "new"])
        let kept = window.query("unfiled")
        check(window.place == Place("list", "unfiled") && kept.text("q") == "吾輩" && kept.text("tab") == "closed" && kept.int("sort") == 2, "conditions of an earlier version")
    }

    private func forward() async throws {
        m.window.go(Place())
        m.window.go(Place("timer"))
        m.back()
        await wait("page before") { m.window.place == Place() }
        m.shortcut("進む")
        await wait("page after") { m.window.place == Place("timer") }
        check(window.accessibilityPerformEscape() && m.window.place == Place(), "gesture of the screen reader to go back")
        check(m.window.browser.web.allowsBackForwardNavigationGestures, "swipes of the browser")
    }

    private func columns() async throws {
        let before = Look.data.flag("cards") ? "cards" : Look.data.flag("floating") ? "float" : "overlay"
        m.settings("Layout")
        await tap("layout:three")
        await wait("three columns") { Look.beside && Look.columns == 3 }
        await rest()
        let frame = window.frame
        meter.finish()
        window.frame.size.width = 1000
        await wait("wide screen") { Look.wide >= 700 }
        m.window.go(Place("list", space))
        await seek("task:" + task)
        m.window.task = task
        await seek("detail-close")
        await seek("task:" + task)
        await wait("menu, list and task side by side") {
            if let row = button("task:" + task), !reachable(row) { reveal(row) }
            return shows("space:" + space) && shows("task:" + task) && shows("detail-close")
        }
        await tap("detail-close")
        await seek("task:" + task)
        await wait("closed column") { m.window.task.isEmpty && !shows("detail-close") && shows("task:" + task) }
        meter.finish()
        window.frame = frame
        await wait("narrow screen") { Look.wide < 700 }
        m.settings("Layout")
        await tap("layout:" + before)
        await wait("layout before") { !Look.beside }
        await rest()
    }

    private var stops: UITabBar? { views(window).compactMap { $0 as? UITabBar }.last { $0.accessibilityIdentifier == "dock" && raised($0.superview) } }

    private func raised(_ view: UIView?) -> Bool { view.map { !$0.bounds.isEmpty && $0.convert($0.bounds, to: window).midY < window.bounds.maxY } ?? false }

    private var docked: Stop? {
        if !m.rolls && !m.sorting { return stops?.selectedItem.flatMap { item in m.stops.first { $0.stop.tag == item.accessibilityIdentifier }?.stop } }
        return m.stops.map(\.stop).first { raised(button($0.tag)) && button($0.tag)?.accessibilityTraits.contains(.selected) == true }
    }

    private func choose(_ stop: Stop) async {
        guard !m.rolls else { return await tap(stop.tag) }
        await wait("dock") { stops != nil }
        guard let bar = stops, let item = bar.items?.first(where: { $0.accessibilityIdentifier == stop.tag }) else { return flaw("stop \(stop.tag)") }
        bar.selectedItem = item
        bar.delegate?.tabBar?(bar, didSelect: item)
        await settle()
    }

    private func settled(_ label: String) {
        let home = window.safeAreaInsets.bottom
        if let slot = stops?.superview as? StopSlot {
            let plate = slot.convert(slot.plate, to: window)
            say("Glass of the dock \(plate)")
            check(abs(plate.minX - 21) < 2 && (!m.edits || abs(window.bounds.maxX - plate.maxX - 31 - Dock.height) < 2) && abs(plate.height - Dock.height) < 2 && abs(window.bounds.maxY - plate.maxY - (22 - max(10, home) + home)) < 2, label)
        }
    }

    private var places: [CGRect] {
        let bar = m.stops.compactMap { button($0.stop.tag) }.map { $0.convert($0.bounds, to: window) }
        var drawn = bar
        if let slot = stops?.superview as? StopSlot { drawn = [slot.convert(slot.plate, to: window)] }
        return drawn + [button("fab")].compactMap { $0.map { $0.convert($0.bounds, to: window) } }
    }

    private func still(_ label: String, _ spots: [CGRect]) async {
        for _ in 0..<12 {
            let now = places
            check(now.count == spots.count && zip(now, spots).allSatisfy { abs($0.minX - $1.minX) < 1 && abs($0.width - $1.width) < 1 }, "dock moved on \(label): \(now), not \(spots)")
            await pause(0.05)
        }
    }

    private func inRow(_ stop: Stop) -> Bool {
        guard let left = button("dock:tasks"), let at = button(stop.tag), let right = button("dock:more") else { return false }
        let (from, spot, to) = (left.convert(left.bounds, to: nil), at.convert(at.bounds, to: nil), right.convert(right.bounds, to: nil))
        return spot.minX >= from.maxX - 1 && spot.maxX <= to.minX + 1
    }

    private func plain(_ label: String, under lowest: CGFloat) {
        var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        UIColor(C.background).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        let page = [red, green, blue].map { Int(($0 * 255).rounded()) }
        let top = lowest + Shade.reach, bottom = window.bounds.height - Dock.height - 30 - Shade.reach
        check(top < bottom, "room for \(label) from \(top) to \(bottom)")
        for part in [0.25, 0.5, 0.75] {
            for x in [4, window.bounds.width - 4] {
                let seen = colour(CGPoint(x: x, y: top + (bottom - top) * part)).prefix(3)
                check(seen.count == 3 && zip(seen, page).allSatisfy { abs($0 - $1) < 8 }, "\(label) at \(x) \(part): \(seen), not \(page)")
            }
        }
    }

    private func shaded(_ card: CGRect, _ label: String) {
        guard Look.casts, !C.deep else { return }
        let below = colour(CGPoint(x: card.midX, y: card.maxY + 4)), clear = colour(CGPoint(x: 4, y: window.bounds.midY))
        check(zip(below, clear).allSatisfy { $0 < $1 }, "\(label): \(below) beside \(clear)")
    }

    private func colour(_ at: CGPoint) -> [Int] {
        let image = shot()
        guard let part = image.cgImage?.cropping(to: CGRect(x: at.x * image.scale, y: at.y * image.scale, width: 1, height: 1)) else { return [] }
        var bytes = [UInt8](repeating: 0, count: 4)
        let space = CGColorSpaceCreateDeviceRGB()
        bytes.withUnsafeMutableBytes { raw in
            let paper = CGContext(data: raw.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            paper?.draw(part, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        return bytes.prefix(3).map { Int($0) }
    }

    private func inked(_ tag: String) -> Bool {
        guard let view = button(tag) else { return false }
        let at = view.convert(view.bounds, to: window)
        let image = shot()
        let wide = Int(at.width / 2)
        let strip = CGRect(x: (at.midX - at.width / 4) * image.scale, y: at.midY * image.scale, width: at.width / 2 * image.scale, height: 1)
        guard wide > 0, let part = image.cgImage?.cropping(to: strip) else { return false }
        var bytes = [UInt8](repeating: 0, count: 4 * wide)
        bytes.withUnsafeMutableBytes { raw in
            let paper = CGContext(data: raw.baseAddress, width: wide, height: 1, bitsPerComponent: 8, bytesPerRow: 4 * wide, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            paper?.draw(part, in: CGRect(x: 0, y: 0, width: wide, height: 1))
        }
        let greens = (0..<wide).map { Int(bytes[4 * $0 + 1]) }
        return (greens.max() ?? 0) - (greens.min() ?? 0) > 60
    }

    private func ticked(above tag: String) -> Bool {
        guard let view = field(tag) else { return false }
        let at = view.convert(view.bounds, to: window)
        let image = shot()
        let area = CGRect(x: at.midX * image.scale, y: (at.minY - 40) * image.scale, width: at.width / 2 * image.scale, height: 40 * image.scale).integral
        guard let part = image.cgImage?.cropping(to: area) else { return false }
        let (wide, tall) = (part.width, part.height)
        var bytes = [UInt8](repeating: 0, count: 4 * wide * tall)
        bytes.withUnsafeMutableBytes { raw in
            let paper = CGContext(data: raw.baseAddress, width: wide, height: tall, bitsPerComponent: 8, bytesPerRow: 4 * wide, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            paper?.draw(part, in: CGRect(x: 0, y: 0, width: wide, height: tall))
        }
        var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        UIColor(C.success).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        let ink = [red, green, blue].map { Int($0 * 255) }
        let inked = (0..<(wide * tall)).filter { spot in (0..<3).allSatisfy { abs(Int(bytes[4 * spot + $0]) - ink[$0]) < 40 } }
        return inked.count >= 8
    }

    private func glass() async throws {
        let part = onScreen(-500, 3000, 800)
        check(part.top == 360 && part.height == 1080, "glass only around the screen")
        check(onScreen(-501, 3000, 800) == part, "same glass while scrolling a little")
        check(onScreen(100, 200, 800) == (0, 200), "whole glass of a short card")
        let gray = sheer("#e6e6e6", over: "#ffffff", strength: 1)
        check(abs(gray.red * gray.alpha + 1 - gray.alpha - 230.0 / 255) < 0.01 && gray.alpha < 0.2, "same colour through the glass")
        check(sheer("#ffffff", over: "#ffffff").alpha == 0, "nothing over the same colour")
        check(luma("#ffffff") > 0.99 && luma("#101010") < 0.1, "bright and dark pages")
        let black = Look.data.obj("light").with(["background": "#101010", "foreground": "#f2eff5"])
        check(Palette(black, solid: false).deep && !Palette(Look.data.obj("light"), solid: false).deep, "glass that follows the page")
        check(Look.solid == UIAccessibility.isReduceTransparencyEnabled, "setting of the phone")
        let tokens = Look.data.obj("light")
        func depth(_ color: Color) -> CGFloat { UIColor(color).cgColor.alpha }
        let (clear, full) = (Palette(tokens, solid: false), Palette(tokens, solid: true))
        check([clear.raised, clear.inner, clear.muted, clear.secondary, clear.primaryFill].allSatisfy { depth($0) < 1 }, "faces to see through")
        check([full.raised, full.inner, full.muted, full.secondary, full.primaryFill, full.veil].allSatisfy { depth($0) == 1 }, "faces without transparency")
        contrast()
    }

    private func contrast() {
        check(Look.sharp == UIAccessibility.isDarkerSystemColorsEnabled, "contrast of the phone")
        check(Look.bold == UIAccessibility.isBoldTextEnabled, "bold text of the phone")
        func light(_ color: Color, on page: Color) -> Double {
            func parts(_ color: Color) -> [CGFloat] {
                var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
                UIColor(color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
                return [red, green, blue, alpha]
            }
            let (top, under) = (parts(color), parts(page))
            let made = (0..<3).map { index -> Double in
                let part = Double(top[index] * top[3] + under[index] * (1 - top[3]))
                return part <= 0.04045 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * made[0] + 0.7152 * made[1] + 0.0722 * made[2]
        }
        for name in ["light", "dark"] {
            let tokens = Look.data.obj(name)
            let (plain, sharp) = (Palette(tokens, dark: name == "dark"), Palette(tokens, dark: name == "dark", sharp: true))
            func apart(_ color: Color) -> Double {
                let (one, two) = (light(color, on: plain.background), light(plain.background, on: plain.background))
                return (max(one, two) + 0.05) / (min(one, two) + 0.05)
            }
            check(apart(plain.mutedText) < apart(sharp.mutedText) && apart(sharp.mutedText) >= 7, "darker pale letters in \(name)")
            check(apart(plain.border) < apart(sharp.border) && apart(sharp.border) >= 3, "darker lines in \(name)")
            check(apart(plain.faint) < apart(sharp.faint), "darker resting letters in \(name)")
        }
        let kept = Look.bold
        defer { Look.bold = kept }
        Look.bold = false
        let heavy = Look.face(16, bold: true)
        check(Look.face(16) != heavy, "plain letters")
        Look.bold = true
        check(Look.face(16) == heavy, "bold letters")
    }

    private func quote() async throws {
        await tap("task:" + task)
        await seek("description-quote")
        guard let words = views(window).compactMap({ $0 as? UITextView }).first(where: { !$0.isEditable && $0.text.contains(second) }) else { throw Failure("description") }
        words.becomeFirstResponder()
        words.selectedRange = (words.text as NSString).range(of: "名前")
        await tap("description-quote")
        await wait("chosen words") { m.window.composing(task).quote == "名前" }
        await enter("composer", third)
        await tap("comment-send")
        await wait("comment about the words") { line(await sheet(task).rows("timeline")).contains("\"text\":\"名前\"") }
        await tap("detail-close")
    }

    private func tracked() async throws {
        let before = try m.connections.read(key)
        func percent() async -> Int { await sheet(late).rows("props").first { $0.text("kind") == "percent" }?.int("value") ?? -1 }
        try await put("settings", "", "AiTrack", true)
        _ = try answering("refuse")
        try await act("comment", ["id": late, "body": first, "review": false])
        try await m.load()
        let old = await percent()
        m.window.task = late
        m.arrange(late, comment: true)
        await seek("arrange-again", 60)
        _ = try answering("track")
        await tap("arrange-again")
        await wait("progress from the comment", 60) { await percent() == 60 }
        await seek("tracked-undo")
        await tap("ai-log")
        await capture("track-done")
        await tap("tracked-undo")
        await tap("confirm")
        await wait("progress before the comment") { await percent() == old && !shows("tracked-undo") }
        await tap("detail-close")
        try await put("settings", "", "AiTrack", false)
        try m.stand(before)
        try await m.load()
    }

    private var artifactView: WKWebView? { views(window).compactMap { $0 as? WKWebView }.last { $0.accessibilityIdentifier == "artifact-view" } }

    private func artifactMade() async throws -> String {
        try await act("new_artifact", ["task": nil, "kind": "markdown", "body": "# \(first)\n\n\(second)"]).selfID
    }

    private func artifactLoaded(_ label: String) async throws -> WKWebView {
        guard await wait(label, 60, { artifactView.map { !$0.isLoading && $0.title == first } ?? false }), let view = artifactView else { throw Failure("artifact page") }
        return view
    }

    private func artifactOpen() async throws -> (id: String, view: WKWebView) {
        let made = try await artifactMade()
        m.window.go(Place("artifact", made))
        return (made, try await artifactLoaded("preview"))
    }

    private func told(_ view: WKWebView, _ script: String) async -> String {
        await reply(or: "") { finish in view.evaluateJavaScript(script) { value, _ in finish(value as? String ?? "") } }
    }

    private func found(_ text: String, _ view: WKWebView) async -> Bool {
        await reply(or: false) { finish in view.__find(text, with: WKFindConfiguration()) { finish($0.matchFound) } }
    }

    private let pageText = "document.getElementById('page')?.contentDocument?.querySelector('[data-md]')"

    private func artifactEdited() async throws -> (id: String, view: WKWebView) {
        let (made, view) = try await artifactOpen()
        await tap("edit-artifact")
        await wait("edit on the page", 30) { view.url?.path.hasPrefix("/.edit") == true && !view.isLoading }
        await wait("text to write in") { await told(view, "String(!!\(pageText)?.closest('[contenteditable=true]'))") == "true" }
        _ = await told(view, "{ const at = \(pageText); at.textContent = '\(third)'; at.dispatchEvent(new Event('input', { bubbles: true })); } ''")
        await wait("draft of the page") { m.drafts["direct:" + made].contains(third) }
        return (made, view)
    }

    private func artifactAdded() async throws {
        await tap("メニュー")
        await tap("アーティファクト")
        await tap("add-artifact")
        await tap("menu:Markdown")
        await enter("artifact-title", first)
        await tap("dialog-close")
        await wait("closed editor") { field("artifact-title") == nil }
        guard let row = try await m.read(screen("artifacts")).rows("rows").first else { throw Failure("artifact") }
        let made = row.selfID
        await seek("artifact:" + made)
        await capture("artifacts")
        await enter("artifact-search", "q7xk2mvp")
        await wait("no artifact for other words") { button("edit:" + made) == nil }
        await enter("artifact-search", row.text("title"))
        await wait("artifact found by its title") { button("edit:" + made) != nil }
        await enter("artifact-search", "")
        await tap("edit:" + made)
        await wait("half-written artifact") { typed("artifact-title") == first }
    }

    private func artifactSnapshot() async throws {
        let (_, view) = try await artifactOpen()
        let script = try await m.send(["snapshot": "script"])
        _ = await told(view, script.text("start"))
        var answer = "null"
        await wait("page read") {
            answer = await told(view, script.text("poll"))
            return (try? await m.send(["snapshot": "look", "answer": answer, "title": first]))?.flag("ready") == true
        }
        let file = Folder.cache.appendingPathComponent(UUID().uuidString)
        defer { Folder.remove(file) }
        _ = try await m.send(["snapshot": "write", "answer": answer, "title": first, "path": file.path])
        let saved = try String(contentsOf: file, encoding: .utf8)
        if !saved.contains(second) { throw Failure("saved page") }
    }

    private func artifactWritten() async throws {
        let made = try await act("new_artifact", ["task": nil, "kind": "markdown"]).selfID
        m.editArtifact(made)
        await enter("artifact-title", first)
        await enter("artifact-body", "# \(first)\n\n\(second)")
        await tap("open-artifact")
        let view = try await artifactLoaded("page of the written artifact")
        check(m.window.place == Place("artifact", made), "place of the written artifact")
        check(await found(second, view), "text of the written artifact")
    }

    private func artifactShown() async throws {
        let (_, view) = try await artifactOpen()
        await capture("artifact")
        let paper = view.convert(view.bounds, to: nil)
        say("Page \(paper)")
        check(abs(paper.maxY - window.bounds.maxY) < 1, "page down to the edge")
        check(await found(second, view), "text of the preview")
    }

    private func artifactTone() async throws {
        let (_, view) = try await artifactOpen()
        _ = await told(view, "window.kept = 'k92cvb'; ''")
        for tone in ["dark", "light"] {
            try await act("theme", ["value": tone])
            try await m.load()
            await wait("\(tone) artifact") { await told(view, "String(matchMedia('(prefers-color-scheme: \(tone))').matches && window.kept === 'k92cvb')") == "true" }
            check(artifactView === view, "\(tone) artifact without reading it again")
        }
    }

    private func artifactAnswer() async throws {
        let (_, view) = try await artifactOpen()
        _ = await told(view, "window.seen = ''; malakt.render('# \(first)').then((html) => { window.seen = html }); ''")
        await wait("answer to the page") { await told(view, "window.seen").contains("<h1>\(first)</h1>") }
    }

    private func artifactDraft() async throws {
        let (made, _) = try await artifactEdited()
        await capture("artifact-direct")
        m.window.go(Place())
        await wait("left page") { artifactView == nil }
        m.window.go(Place("artifact", made))
        let again = try await artifactLoaded("page again")
        await tap("edit-artifact")
        await wait("draft on the page again") { await told(again, "\(pageText)?.textContent ?? ''").contains(third) }
    }

    private func artifactSaved() async throws {
        let (made, view) = try await artifactEdited()
        _ = await told(view, "document.getElementById('save').click(); ''")
        await wait("text written on the page") { ((try? await m.read(native("edit", ["kind": "artifact", "id": made]))) ?? [:]).obj("values").text("body").contains(third) }
        await wait("draft dropped after saving") { m.drafts["direct:" + made].isEmpty }
    }

    private let closedOrigin = "http://127.0.0.1:9"

    private var pageRequest: String { line(["id": 9, "name": "fetch", "args": ["url": closedOrigin + "/w5hk8d"]]) }

    private func artifactAsks() async throws {
        let (made, _) = try await artifactOpen()
        let traffic = m.traffic(made)
        var answers: [String] = []
        m.run { [self] in try await traffic.hear(pageRequest) { answers.append($0) } }
        await seek("net-ask-allow")
        await capture("net-ask")
        await tap("net-ask-allow")
        await wait("answer after the choice") { answers.count == 1 && traffic.log.first?.text("state") == "失敗" }
        await tap("open-net")
        await seek("net-sent:0")
    }

    private func artifactCert() async throws {
        let (made, _) = try await artifactOpen()
        let traffic = m.traffic(made)
        try await traffic.decide(closedOrigin, true, "")
        try await traffic.hear(pageRequest) { _ in }
        await tap("open-net")
        await seek("net-sent:0")
        guard let p12 = Bundle.main.url(forResource: "legacy", withExtension: "p12") else { throw Failure("p12") }
        let cert = try await traffic.add(p12, "w8dz3nq7")
        try await traffic.decide(closedOrigin, true, cert)
        check(traffic.hosts.first?.text("cert") == cert, "certificate of the place")
        await tap("net-sent:0")
        await capture("net")
        await tap("net-cert-remove:legacy.p12")
        await wait("certificate taken away") { traffic.certs.isEmpty }
        await tap("net-forget:" + closedOrigin)
        await wait("choice taken back") { traffic.hosts.isEmpty }
    }

    private func history() async throws {
        func values(_ id: String?) async throws -> Record { try await m.send(native("edit", ["kind": "artifact", "id": id])).obj("values") }
        func keep(_ id: String?, _ entries: [String: Any?]) async throws -> String {
            let before = try await values(id)
            return try await m.send(native("save", ["kind": "artifact", "id": id, "original": before, "values": before.with(entries)])).text("id")
        }
        let part = try await keep(nil, ["title": "w3p8zt", "body": first])
        _ = try await keep(part, ["body": second])
        let whole = try await keep(nil, ["title": "t6ub4x", "format": "composed", "parts": part])
        let form = try await m.send(native("edit", ["kind": "artifact", "id": whole]))
        let choices = form.rows("fields").first { $0.selfID == "version" }?.rows("choices") ?? []
        guard let old = choices.first(where: { $0.selfID == "\(part):1" })?.text("name") else { throw Failure("version of the part") }
        m.window.go(Place("artifact", whole))
        await tap("バージョン履歴")
        await tap("menu:" + old)
        await tap("restore-version")
        await wait("restored part") { (try? await values(part))?.text("body") == first }
        check(try await values(whole).text("body").contains(part), "whole after its part came back")
    }

    private func still(_ label: String, _ tag: String = "said-me", _ work: () async -> Void) async {
        let film = Film { [self] in
            views(window).filter { $0 is TouchView && $0.accessibilityIdentifier == tag }.map { $0.convert($0.bounds, to: window).minY }
        }
        await work()
        film.stop()
        let shown = film.frames.drop { $0.isEmpty }
        let tops = shown.flatMap { $0 }
        say("\(label): \(shown.count) frames, tops \(tops.reduce(into: [CGFloat]()) { if $0.last != $1 { $0.append($1) } })")
        check(shown.count > 10, "frames of the \(label)")
        let odd = shown.enumerated().filter { $0.element.count != 1 }.map { "\($0.offset): \($0.element.count)" }
        check(odd.isEmpty, "\(label) shown once in every frame, not in \(odd.prefix(8)) of \(shown.count)")
        check((tops.max() ?? 0) - (tops.min() ?? 0) <= 1, "\(label) stays where it appeared")
    }

    private func single() async {
        await wait("menu button") { shows("メニュー") }
        guard let menu = button("メニュー") else { return }
        let at = menu.convert(menu.bounds, to: window)
        for step in stride(from: CGFloat(2), through: 14, by: 2) {
            let ink = colour(CGPoint(x: at.maxX + step, y: at.midY))
            check(!(ink.count == 3 && ink[0] > 200 && ink[2] < 110), "no star between the menu and the face, \(ink) at \(step)")
        }
    }

    private func stage(_ what: String) async throws -> Record { try await m.send(linked("stage", ["do": what])) }

    private func newPc() async throws {
        _ = try await stage("fresh")
        m.verified(true)
    }

    private func paired() async throws -> (profile: String, pc: Record) {
        try await newPc()
        let kept = m.pcSecret()
        let code = try await stage("invite").text("code")
        let asked = try await m.send(pcAction("join", ["code": code, "name": "p3v8rk", "secret": kept, "lock": true]))
        if kept.isEmpty { try m.connections.keepLinkKey(asked.text("secret")) }
        return (asked.text("profile"), try await m.send(pcAction("joined")).obj("pc"))
    }

    private func ownPc() async throws -> String {
        let pc = try await paired().pc.selfID
        await m.remote.load()
        guard !pc.isEmpty, m.remote.pcs.map(\.selfID) == [pc] else { throw Failure("PC") }
        return pc
    }

    private func mirroring() async throws -> String {
        let (far, pc) = try await paired()
        try await m.joined(far, pc)
        await wait("profile of the PC", 30) { m.profile == far && !m.locked && m.edits }
        return far
    }

    private func mirroredTasks() async throws -> String {
        let far = try await mirroring()
        m.window.go(Place("list", "all"))
        await wait("tasks of the PC") { await titles().contains(first) && button("fab") != nil }
        return far
    }

    private func forgetMirrors() async throws {
        for far in m.profiles.keys where Mobile.mirrors(far) {
            _ = try await m.send(distant("forget"), far)
            m.forgetProfile(far)
        }
    }

    private func pcCode() async throws {
        try await newPc()
        m.addPc()
        await wait("code of the PC") { field("pc-code") != nil }
    }

    private func pcLock() async throws {
        await tap("プロファイル")
        await capture("profile")
        await tap("profile-sync")
        await seek("lock-turn-on")
        check(field("pc-code") == nil, "code without the lock")
        await capture("pc-needs-lock")
        m.verified(true)
        await wait("code after the lock") { field("pc-code") != nil }
    }

    private func pcLetters() async throws {
        try await pcCode()
        await enter("pc-code", "k7o2m")
        await wait("letters of the code") { typed("pc-code") == "K702 M" }
        await capture("pc-code")
    }

    private func pcStopped() async throws {
        try await pcCode()
        await enter("pc-code", try await stage("code").text("typed").replacingOccurrences(of: " ", with: "").lowercased())
        await seek("pc-stop")
        await wait("PC that was asked") { (try? await stage("joining").flag("joining")) == true }
        await capture("pc-joining")
        await tap("pc-stop")
        await wait("code again") { field("pc-code") != nil }
    }

    private func pcRefused() async throws {
        try await pcCode()
        _ = try await stage("knock")
        await tap("pc-no")
        await wait("code after no") { field("pc-code") != nil }
        check(!m.mirrored && m.profile == key, "own profile after no")
    }

    private func pcAccepted() async throws {
        try m.connections.keepSecret("link", nil)
        try await pcCode()
        _ = try await stage("knock")
        await seek("pc-yes")
        await capture("pc-asked")
        await tap("pc-yes")
        await wait("profile of the PC", 30) { m.mirrored && !m.locked && m.edits && m.layers.stack.isEmpty }
        check(try !m.connections.linkKey().isEmpty, "saved key")
        try await m.change(key, m.profiles[key] ?? "")
        await m.remote.load()
        check(m.remote.pcs.map { $0.text("name") } == ["t4hz9wqm"], "added PC")
    }

    private func titles() async -> String { ((try? await m.send(screen("list", ["scope": "all"]))).map { line($0) }) ?? "" }

    private func kept(_ id: String) async -> Record {
        let shown = (try? await m.send(screen("settings", ["q": ""]))) ?? [:]
        let rows = shown.rows("pages").flatMap { $0.rows("sections") }.flatMap { $0.rows("rows") }
        return rows.first { $0.selfID == id } ?? [:]
    }

    private func turned() async throws -> String {
        _ = try await mirroring()
        let chat = try await stage("turns").text("chat")
        let bot = m.base.text("mainBotId")
        await wait("chat of the PC with every kind of message") {
            let all = try? await m.read(screen("chats", ["q": ""]))
            return all?.rows("rows").contains { $0.selfID == chat } == true
        }
        m.openChat(bot, chat)
        await seek("choice:y64ncr")
        return bot
    }

    private func turnsShown() async throws {
        _ = try await turned()
        await capture("turns-end")
        await seek("file:b8nq3v.txt")
        await seek("ref:k92cvb")
        await capture("turns")
    }

    private func turnsPicture() async throws {
        _ = try await turned()
        await seek("file:h7wq3z.bmp")
        await wait("picture that takes a long press") { touches("file:h7wq3z.bmp").contains { $0.hold != nil } }
        await hold("file:h7wq3z.bmp")
        await wait("menu of a picture") { button("menu:ほかのアプリで開く") != nil }
        await tap("menu:ほかのアプリで開く")
        await wait("sheet that opens a picture in another app") { window.rootViewController?.presentedViewController is UIActivityViewController }
        window.rootViewController?.dismiss(animated: false)
        await wait("sheet closed") { window.rootViewController?.presentedViewController == nil }
    }

    private func turnsDeleted() async throws {
        let bot = try await turned()
        await tap("ref:k92cvb")
        await wait("deleted task named") { m.talk(bot).fault.contains("「k92cvb」は削除されています") }
        m.talk(bot).fault = ""
    }

    private func turnsAgent() async throws {
        _ = try await turned()
        await tap("open:Claude Code の返事")
        await wait("question and answer of the agent") { m.layers.stack.count == 1 }
        await capture("turns-talk")
        m.layers.clear()
        await tap("continue-run")
        await wait("agent goes on in a terminal of the PC") { m.window.place.kind == "terminal" }
    }

    private func signInOnPc() async throws {
        _ = try await mirroring()
        let chat = try await stage("signed_out").text("chat")
        let bot = m.base.text("mainBotId")
        await wait("chat of the PC that is signed out") {
            let all = try? await m.read(screen("chats", ["q": ""]))
            return all?.rows("rows").contains { $0.selfID == chat } == true
        }
        m.openChat(bot, chat)
        await seek("sign-in")
        await capture("turns-sign-in")
        await tap("sign-in")
        await wait("sign-in in a terminal of the PC") { m.window.place.kind == "terminal" }
    }

    private func mirrorShown() async throws {
        let far = try await mirroredTasks()
        await wait("name from the PC") { m.profiles[far] == "g6r1nxkd" }
        await wait("look of the PC") { Look.scene == "sky" }
        m.act("add_task", ["scope": "unfiled", "title": "w8dk3r"])
        await wait("task written on the PC") { await titles().contains("w8dk3r") }
        await capture("mirror")
    }

    private func mirrorSynced() async throws {
        _ = try await mirroredTasks()
        await wait("online") { m.signal == "online" }
        await tap("sync-now")
        await wait("updating") { m.signal == "updating" }
        await wait("synced") { m.signal == "synced" }
        await capture("mirror-synced")
        await wait("online again") { m.signal == "online" }
    }

    private func takeOffered() async throws -> String {
        let far = try await mirroredTasks()
        _ = try await stage("offer")
        await seek("take-yes")
        return far
    }

    private func taken(_ far: String) async throws {
        await wait("profile of the PC on the phone", 30) {
            !m.mirrored && !m.locked && m.profiles[m.profile] == "g6r1nxkd" && m.layers.stack.isEmpty && !m.taker.busy
        }
        let own = m.profile
        check(await titles().contains(first), "tasks taken from the PC")
        check(try m.connections.read("option.claude.\(own)")?.token == "r5vbn8qk", "key taken from the PC")
        check(m.profiles[far] == nil, "copy of the PC gone")
        try await m.change(key, m.profiles[key] ?? "")
        m.forgetProfile(own)
    }

    private func leftOnThePc(_ far: String) async {
        await wait("answer on the PC") { (try? await stage("refused").flag("refused")) == true }
        await wait("closed question") { m.layers.stack.isEmpty && !m.taker.busy }
        check(m.mirrored && m.profile == far, "profile still on the PC")
    }

    private func takeDone() async throws {
        let far = try await takeOffered()
        await capture("take")
        await tap("take-yes")
        try await taken(far)
    }

    private func takeRefused() async throws {
        let far = try await takeOffered()
        await tap("take-no")
        await leftOnThePc(far)
    }

    private func takeStopped() async throws {
        let far = try await takeOffered()
        _ = try await stage("hold")
        await tap("take-yes")
        await seek("take-stop")
        await capture("take-running")
        await tap("take-stop")
        await leftOnThePc(far)
        _ = try await stage("go")
    }

    private func takeAgain() async throws {
        let far = try await takeOffered()
        _ = try await stage("drop")
        await tap("take-yes")
        try await taken(far)
    }

    private func mirrorView() async throws {
        _ = try await mirroredTasks()
        _ = try await stage("view")
        await wait("view only") { !m.edits && button("fab") == nil }
        await capture("mirror-view")
        m.window.go(Place("bot", m.base.text("mainBotId")))
        await wait("bot without a message box") { field("message") == nil }
        _ = try await stage("edit")
        await wait("message box again") { m.edits && field("message") != nil }
    }

    private func mirrorBot() async throws {
        _ = try await mirroring()
        m.window.go(Place("bot", m.base.text("mainBotId")))
        await wait("model of the PC") { button("model")?.accessibilityLabel?.contains("n3v8qd") == true }
    }

    private func mirrorUsage() async throws {
        try await mirrorBot()
        await capture("mirror-bot")
        await wait("usage of the PC") { button("usage")?.accessibilityLabel == "使用量 残り 16%" }
        await tap("usage")
        await seek("usage-page")
        await capture("usage-plan")
        await tap("usage-close")
        await wait("usage closed") { button("usage-page") == nil }
    }

    private func mirrorModel() async throws {
        try await mirrorBot()
        await tap("model")
        await tap("sheet-models")
        await seek("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6")
        check(button("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6").map { $0.bounds.width > ($0.window?.bounds.width ?? .infinity) } == true, "a long model name is whole")
        check(button("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6").map { $0.bounds.width < ($0.window?.bounds.width ?? 0) * 1.6 } == true, "the list is no wider than its longest name")
        await tap("model:w5t2kr")
        await wait("model chosen on the phone") { button("model")?.accessibilityLabel?.contains("w5t2kr") == true }
    }

    private func mirrorAi() async throws {
        _ = try await mirroring()
        m.settings("AiModel")
        await seek("service")
        await wait("service of the PC") { m.minds[m.mindKey()]?.said.obj("service").selfID == "claude" }
    }

    private func mirrorEffort() async throws {
        try await mirrorAi()
        await tap("effort:high")
        await wait("effort chosen on the phone") { m.minds[m.mindKey()]?.said.text("effort") == "high" }
        await tap("fast:on")
        await wait("setting of the model turned on") { m.minds[m.mindKey()]?.said.rows("controls").last?.text("value") == "on" }
        await capture("mirror-ai")
    }

    private func mirrorService() async throws {
        try await mirrorAi()
        await wait("nothing left to read") {
            let before = m.stamp
            await pause(0.5)
            return m.stamp == before
        }
        await tap("service")
        await seek("service:local")
        let shown = m.stamp
        button("service:local")?.fire()
        await wait("server of the chosen service") { m.minds[m.mindKey()]?.said.obj("service").selfID == "local" && field("text:AiServer") != nil }
        check(button("effort:high") == nil && m.stamp == shown, "settings of the chosen service without waiting")
    }

    private func mirrorLocal() async throws {
        try await mirrorAi()
        Seat(m: m).service("local")
        await wait("server of the service") { m.minds[m.mindKey()]?.said.obj("service").selfID == "local" && field("text:AiServer") != nil }
    }

    private func mirrorServer() async throws {
        try await mirrorLocal()
        await tap("server:http://w8r3kd.example:11434")
        await wait("server chosen from the found ones") { m.minds[m.mindKey()]?.said.obj("rows").obj("AiServer").text("value") == "http://w8r3kd.example:11434" }
        await tap("server-search")
    }

    private func mirrorFirstService() async throws {
        try await mirrorLocal()
        await tap("service")
        await tap("service:claude")
        await wait("settings of the first service") { m.minds[m.mindKey()]?.said.obj("service").selfID == "claude" && field("text:AiServer") == nil }
        await seek("effort:high")
    }

    private func mirrorKeyKept() async throws {
        try await mirrorAi()
        await seek("key-save")
        await enter("key", "h4q9xw")
        dismissKeyboard()
        await pause(0.6)
        await wait("key out of sight") {
            await scroll(1)
            return field("key").map { !window.bounds.intersects($0.convert($0.bounds, to: window)) } ?? true
        }
        await wait("settings in sight at the end") { controls().contains { !($0.accessibilityIdentifier ?? "").hasPrefix("page-nav:") && $0.accessibilityIdentifier != "dialog-close" && reachable($0) } }
        await scroll(0)
        await seek("key-save", 30)
        check(typed("key") == "h4q9xw", "key that is not saved yet")
    }

    private func mirrorKey() async throws {
        try await mirrorAi()
        await seek("key-save")
        await enter("key", "h4q9xw")
        await tap("key-save")
        await seek("key-delete")
        await capture("mirror-key")
        await tap("key-delete")
        await wait("key removed on the PC") { button("key-delete") == nil && field("key") != nil }
    }

    private func mirrorCustom() async throws {
        try await mirrorAi()
        await enter("custom-name", "d6m2zt", done: true)
        await wait("name of the service on the PC") { await kept("AiCustom").text("name") == "d6m2zt" }
        await capture("mirror-services")
    }

    private func mirrorGithub() async throws {
        _ = try await mirroring()
        m.settings("AiGithub")
        await tap("github-read")
        await capture("mirror-github")
    }

    private func mirrorSwitch() async throws {
        _ = try await mirroring()
        m.settings("Pc")
        await tap("switch:PcDownload1")
        await wait("setting of the app on the PC") { await kept("PcDownload1").text("value") == "true" }
        await capture("mirror-pc")
    }

    private func mirrorPlugin() async throws {
        _ = try await mirroring()
        m.settings("Plugins")
        await tap("plugin-switch:k92cvb")
        await tap("plugin-approve")
        await wait("plugin enabled on the PC") {
            ((try? await m.send(native("plugin", ["command": "list"])))?.rows("packages").first?.flag("enabled")) == true
        }
        await capture("mirror-plugins")
    }

    private func fetchedPlugin() async throws -> Record? {
        try await m.send(native("plugin", ["command": "list"])).rows("packages").first { $0.text("folder") == "q7xk2mvp" }
    }

    private func mirrorPluginFetched() async throws {
        _ = try await mirroring()
        m.settings("Plugins")
        await tap("plugin-add")
        await tap("menu:URL")
        await enter("plugin-url", "https://q7xk2mvp.example/w5c8hz.toml")
        await capture("plugin-url")
        await tap("plugin-url-fetch")
        await wait("warning before the plugin is kept") { button("plugin-keep") != nil }
        let early = try await fetchedPlugin()
        await wait("nothing kept before the answer") { early == nil }
        await capture("plugin-warning")
        await tap("plugin-keep")
        await wait("plugin kept on the PC") { (try? await fetchedPlugin())?.flag("enabled") == false }
    }

    private func mirrorPluginUpdated() async throws {
        try await mirrorPluginFetched()
        guard let kept = try await fetchedPlugin() else { throw Failure("plugin from a URL") }
        await tap("plugin-update:\(kept.selfID)")
        await tap("plugin-keep")
        await wait("plugin updated on the PC") { (try? await fetchedPlugin())?.text("version") == "2" }
        await capture("plugin-updated")
    }

    private func mirrorAway() async throws {
        let before = Int(Date().timeIntervalSince1970 * 1000)
        _ = try await mirroredTasks()
        await wait("copy of the PC", 30) { ((try? await m.send(distant("info")))?.int("at") ?? 0) > before }
        _ = try await stage("off")
        await wait("away from the PC", 30) { !m.edits && button("fab") == nil }
        check(await titles().contains(first), "copy while away")
        await wait("time of the copy") { !m.far.flag("open") && !m.far.text("when").isEmpty }
        await capture("mirror-away")
        _ = try await stage("on")
        await wait("back on the PC", 60) { m.edits && button("fab") != nil }
    }

    private func mirrorRested() async throws {
        let (far, pc) = try await paired()
        _ = try await stage("off")
        let joining = Task { try await m.joined(far, pc) }
        await wait("PC being opened") { (try? await m.send(distant("info"), far))?.text("state") == "opening" }
        _ = try await m.send(linked("rest", ["now": true]))
        _ = try await stage("on")
        try await joining.value
        await wait("tasks of the PC after the rest") { m.profile == far && m.edits }
        check(await titles().contains(first), "tasks of the PC opened again")
    }

    private func bared() async throws -> String {
        let far = try await mirroredTasks()
        _ = try await stage("bare")
        await wait("no lock on the PC", 30) { m.pcUnguarded && shows("profile") && button("fab") == nil }
        return far
    }

    private func mirrorBare() async throws {
        _ = try await bared()
        check(await titles().isEmpty, "copy without the lock of the PC")
        await capture("mirror-pc-needs-lock")
        _ = try await stage("on")
        await wait("lock of the PC again", 60) { !m.locked && m.edits && button("fab") != nil }
    }

    private func mirrorBareLeft() async throws {
        let far = try await bared()
        m.selectProfile("data")
        await wait("another profile") { m.profile == "data" }
        await wait("own look of another profile") { Look.scene.isEmpty }
        m.selectProfile(far)
        await wait("back while the PC has no lock") { m.profile == far && !m.locked && m.pcUnguarded && shows("profile") && Look.scene == "sky" }
    }

    private func mirrorNamed() async throws -> String {
        let far = try await mirroring()
        await wait("name from the PC") { m.profiles[far] == "g6r1nxkd" }
        m.syncSheet(far)
        await wait("name of the PC") { typed("mirror-name") == "g6r1nxkd" }
        await tap("mirror-sync")
        await enter("mirror-name", "z6qp3n", done: true)
        await wait("own name") { m.profiles[far] == "z6qp3n" }
        return far
    }

    private func mirrorName() async throws {
        let far = try await mirroring()
        await wait("name from the PC") { m.profiles[far] == "g6r1nxkd" }
        await tap("プロファイル")
        await tap("profile-more:\(far)")
        await wait("name of the PC") { typed("mirror-name") == "g6r1nxkd" }
        await tap("mirror-sync")
        await pause(0.5)
        await wait("saved mark of the switch gone") { !ticked(above: "mirror-name") }
        await enter("mirror-name", "z6qp3n", done: true)
        await wait("own name") { m.profiles[far] == "z6qp3n" }
        await wait("saved mark") { ticked(above: "mirror-name") }
        await wait("closed keyboard") { field("mirror-name")?.isFirstResponder == false }
        await capture("mirror-name")
    }

    private func mirrorNameBack() async throws {
        let far = try await mirrorNamed()
        await tap("mirror-sync")
        await wait("name of the PC again") { m.profiles[far] == "g6r1nxkd" }
    }

    private func mirrorLocked() async throws {
        _ = try await mirroredTasks()
        m.lock()
        await wait("locked") { m.locked && shows("unlock") && button("fab") == nil }
        m.verified()
        await wait("unlocked", 30) { m.edits && button("fab") != nil }
    }

    private func mirrorUnguarded() async throws {
        _ = try await mirroredTasks()
        try await act("app_icon", ["icon": "squirrel", "color": nil])
        try await m.load()
        m.verified(false)
        await wait("no lock") { m.locked && shows("lock-turn-on") && button("fab") == nil }
        await wait("icon of the app without the lock") { !marks("app-mark-icon").isEmpty }
        await wait("copy without the lock") { await titles().isEmpty }
        await capture("mirror-needs-lock")
        m.verified(true)
        await wait("lock again", 30) { !m.locked && m.edits && button("fab") != nil }
        try await act("app_icon", ["icon": nil, "color": nil])
        try await m.load()
    }

    private func mirrorDropped() async throws {
        let far = try await mirroring()
        m.syncSheet(far)
        await tap("mirror-drop")
        await tap("confirm")
        await wait("removed profile") { m.profile == "data" && m.profiles[far] == nil }
        check(!FileManager.default.fileExists(atPath: Folder.documents.appendingPathComponent(far + ".sqlite3").path), "files of the removed profile")
    }

    private func mirrorDrafts() async throws {
        _ = try await mirroring()
        let left = "direct:w6jt3p"
        let other = "direct:k92cvb"
        try m.keepDraft(key, other, third)
        try m.keepDraft(key, left, first)
        check(m.drafts[left].isEmpty, "draft of another profile")
        try await m.change(key, m.profiles[key] ?? "")
        m.verified()
        await wait("own profile", 30) { m.profile == key && !m.locked && m.shell.rows("workspaces").first?.selfID == space }
        check(m.drafts[left] == first && m.drafts[other] == third, "drafts in the profile they were written in")
    }

    private func pcName() async throws {
        _ = try await ownPc()
        m.settings("Remote")
        await tap("pc-menu")
        await tap("menu:名前を変更")
        await enter("name", "m2c7yd8r", done: true)
        await wait("name of the PC") { m.remote.pcs.first?.text("name") == "m2c7yd8r" }
        await capture("settings-pcs")
    }

    private func pcRemoved() async throws {
        _ = try await ownPc()
        m.settings("Remote")
        await tap("pc-menu")
        await tap("menu:登録を取り消す")
        await tap("confirm")
        await wait("removed PC") { m.remote.pcs.isEmpty }
    }

    private func rows(_ pane: Far) -> [String] { pane.sheet.text().components(separatedBy: "\n") }

    private func farPane() async throws -> Far {
        let pane = Far(m, try await ownPc())
        m.window.go(Place("terminal"))
        m.window.terminal.add(pane)
        await wait("prompt of the PC") { pane.terminal != nil && rows(pane) == ["$"] }
        return pane
    }

    private func writtenPane() async throws -> (pane: Far, typing: PcTyping, grid: PcGrid) {
        let pane = try await farPane()
        guard let typing = field("pc-input") as? PcTyping, let grid = typing.superview as? PcGrid else { throw Failure("screen of the PC") }
        _ = typing.becomeFirstResponder()
        await wait("keyboard of the PC") { typing.isFirstResponder }
        await settle(1)
        return (pane, typing, grid)
    }

    func leaveTerminal() async throws {
        TerminalZoom.keep(1)
        _ = try await farPane()
    }

    func leaveNotices() async throws {
        for text in ["q7xk2mvp", "m2vx8rjd"] { _ = try await m.send(native("fault", ["text": text])) }
        m.refresh()
        await wait("notices for the finger", 60) { m.shell.int("unread") == 2 }
    }

    func leavePicker() async throws {
        await wait("main bot", 60) { !m.base.text("mainBotId").isEmpty }
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_PICKER"] == "recommended" {
            _ = try await talking("cat", m.base.text("mainBotId"))
            _ = try recommending()
            return
        }
        try await mirrorBot()
    }

    private func recommending() throws -> Connection {
        guard let row = m.services().first(where: { $0.selfID == "opencode" }) else { throw Failure("service") }
        var chosen = Connection.make(row)
        chosen.token = "r5mt28"
        try m.stand(chosen)
        return chosen
    }

    private func pcZoomed() async throws {
        TerminalZoom.keep(1)
        defer { TerminalZoom.keep(1) }
        let (pane, _, grid) = try await writtenPane()
        pane.type("seq 90\n")
        await wait("long answer") { rows(pane).contains("90") }
        let middle = CGPoint(x: grid.bounds.midX, y: grid.bounds.midY)
        grid.pinchBegan(middle)
        grid.stretch(0.5, middle)
        grid.pinchEnded()
        pane.bottom()
        await wait("past lines over the small letters") { pane.sheet.back > 0 && pane.sheet.cursor.map { $0.y >= pane.sheet.rows } == true }
        grid.pinchBegan(middle)
        grid.stretch(4, middle)
        grid.pinchEnded()
        let kept = TerminalZoom.kept
        check(kept > 1.5, "spread letters kept")
        let font = UIFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        let reopened = PcGrid(pane)
        reopened.dress(font, 12)
        check(TerminalZoom.kept == kept, "kept size left by opening")
        TerminalZoom.keep(1)
        let usual = PcGrid(pane)
        usual.dress(font, 12)
        check(reopened.letters > usual.letters * 1.5, "screen opened again with the kept size")
    }

    private func pcPlaces() async throws {
        _ = try await ownPc()
        m.window.go(Place("terminal"))
        await tap("pane-add")
        await seek("pc-new")
        await capture("pc-places")
        await tap("pc-new")
        await wait("terminal of the PC") { m.window.terminal.pane is Far }
        guard let pane = m.window.terminal.pane as? Far else { return }
        await wait("prompt of the PC") { rows(pane) == ["$"] }
    }

    private func pcFirstPage() async throws {
        _ = try await mirroring()
        m.window.go(Place("browser"))
        await wait("first page in the row of the PC", 30) { ((m.window.terminal.pane as? Web)?.tab ?? 0) > 0 }
    }

    private func pcRow() async throws {
        _ = try await mirroring()
        m.window.go(Place("terminal"))
        let shell = m.window.terminal
        await tap("pane-add")
        await seek("pc-new")
        await tap("pc-new")
        await wait("terminal in the row of the PC", 30) { shell.panes.count == 1 && (shell.pane as? Far)?.terminal != nil }
        guard let far = shell.pane as? Far, let tab = far.terminal else { return }
        await tap("pane-add")
        await tap("pane-page")
        await wait("page in the row of the PC") { shell.panes.map(\.kind) == ["terminal", "browser"] && m.window.place == Place("browser") }
        guard let page = shell.pane as? Web else { throw Failure("page of the PC") }
        await capture("pc-row")
        let ask = { (what: Record) in _ = try await self.m.send(linked("ask", ["id": far.pc, "ask": what.with(["do": "strip"])])) }
        try await ask(["strip": "show", "tab": tab])
        await wait("tab chosen on the PC") { shell.pane === far && m.window.place == Place("terminal") }
        let move = { (url: String) in try await ask(["strip": "page", "tab": page.tab, "url": url]) }
        try await move("https://q7xk2mvp.example/")
        await wait("page moved on the PC") { shell.pane === page && !page.browsing.fresh }
        try await move("http://q7xk2mvp.example/")
        await wait("page only the PC opens") { page.browsing.away == "http://q7xk2mvp.example/" }
        try await move("https://q7xk2mvp.example/")
        await wait("page the phone opens again") { page.browsing.away.isEmpty }
        shell.select(1)
        try await move("http://w8dk3r.example/")
        await wait("page moved while asking the PC") { page.browsing.away == "http://w8dk3r.example/" }
        shell.close(1)
        await wait("page closed on both") { shell.panes.count == 1 && shell.pane === far }
        shell.close(0)
        await wait("terminal in the background of the PC") { shell.behind.contains { $0.int("tab") == tab } }
        await tap("pane-background")
        await tap("behind:\(tab)")
        await wait("terminal back in the row") { (shell.pane as? Far)?.terminal == tab }
    }

    private func pcTyped() async throws {
        let (pane, typing, _) = try await writtenPane()
        typing.setMarkedText("吾輩は", selectedRange: NSRange(location: 3, length: 0))
        await pause(0.3)
        check(typing.composing && rows(pane) == ["$"], "text before it is settled")
        save(shot(), "pc-typing")
        typing.unmarkText()
        await wait("settled text") { rows(pane) == ["$ 吾輩は"] }
        typing.insertText("猫で")
        typing.deleteBackward()
        typing.insertText("\n")
        await wait("answer of the PC") { rows(pane).contains("> 吾輩は猫") }
        await capture("pc-terminal")
        typing.insertText("吾輩は猫である")
        for _ in 0..<3 {
            typing.deleteBackward()
            let caret = typing.selectedTextRange?.start
            check(caret.flatMap { typing.position(from: $0, offset: -1) } != nil, "something left for a held delete key")
        }
        await wait("repeated delete") { rows(pane).last == "$ 吾輩は猫" }
        typing.text = ""
        typing.textViewDidChange(typing)
        await wait("delete by the keyboard itself") { rows(pane).last == "$ 吾輩は" && typing.text == PcTyping.filler }
    }

    private func pcAboveKeyboard() async throws {
        check(Footing.lifted(0, floor: 840, top: 800) == 0 && Footing.lifted(0, floor: 841, top: 800) == 41, "screen left alone unless the keyboard covers it")
        check(Footing.lifted(300, floor: 540, top: 500) == 340 && Footing.lifted(300, floor: 200, top: 500) == 0, "lift that follows the keyboard")
        guard let stage = window.rootViewController as? Stage else { throw Failure("stage") }
        let (pane, typing, grid) = try await writtenPane()
        let low = { (view: UIView) in view.convert(view.bounds, to: self.window).maxY }
        let clear = { Footing.shared.top.map { low(grid) <= $0 && low(typing) <= $0 } ?? false }
        await wait("line being typed above the keyboard") { clear() }
        await pause(0.5)
        check(Footing.shared.lift == 0, "no second lift over the keyboard")
        dismissKeyboard()
        await wait("keyboard away") { Footing.shared.top == nil }
        await settle(1)
        let whole = low(grid)
        let regions = stage.safeAreaRegions
        stage.safeAreaRegions = .container
        defer { stage.safeAreaRegions = regions }
        _ = typing.becomeFirstResponder()
        await wait("line being typed above a keyboard the screen missed") { Footing.shared.lift > 0 && clear() }
        pane.type("seq 90\n")
        await wait("last line above the keyboard") { rows(pane).contains("90") && clear() }
        dismissKeyboard()
        await wait("whole screen after the keyboard") { Footing.shared.lift == 0 && abs(low(grid) - whole) < 1 }
    }

    private func pcPasteOffered() async throws {
        let (pane, _, grid) = try await writtenPane()
        let doubles = grid.subviews.flatMap { $0.gestureRecognizers ?? [] }.compactMap { $0 as? UITapGestureRecognizer }.filter { $0.numberOfTapsRequired == 2 }
        check(doubles.count == 1, "double tap of the screen")
        UIPasteboard.general.string = "q7xk2mvp"
        guard let typing = field("pc-input") as? PcTyping else { throw Failure("screen of the PC") }
        grid.choose(at: CGPoint(x: grid.bounds.midX, y: grid.bounds.midY))
        await wait("system menu to paste") { grid.offering }
        typing.paste(nil)
        await wait("pasted words") { rows(pane) == ["$ q7xk2mvp"] }
        pane.press("enter")
        await wait("menu put away by a key") { !grid.offering }
        pane.type("q7xk2mvp w3")
        await wait("typed words") { rows(pane).last?.hasSuffix("q7xk2mvp w3") == true }
        guard let row = rows(pane).indices.last else { return }
        let prompt = (rows(pane)[row].count - "q7xk2mvp w3".count)
        grid.choose(at: grid.middle(GridSpot(line: pane.sheet.first + row, col: prompt + 2)))
        await tap("pick:copy")
        await wait("copied word") { UIPasteboard.general.string == "q7xk2mvp" }
        grid.choose(at: grid.middle(GridSpot(line: pane.sheet.first + row, col: prompt + 2)))
        pane.push("type", ["text": "\nseq 90\n"])
        await wait("chosen word off the screen") { rows(pane).contains("90") && !rows(pane).contains { $0.contains("q7xk2mvp") } }
        check(pane.mark.map { pane.sheet.text($0) } == "q7xk2mvp", "words chosen before they scrolled away")
    }

    private func pcClicked() async throws {
        let (pane, _, grid) = try await writtenPane()
        pane.type("mouse\n")
        await wait("program that takes the mouse") { rows(pane).contains("$ mouse") }
        grid.click(CGPoint(x: grid.bounds.midX, y: u(12)))
        await wait("click on the PC") { rows(pane).contains { $0.hasPrefix("click ") } }
    }

    private func scrolledPane() async throws -> (pane: Far, picture: () -> Data) {
        let (pane, _, grid) = try await writtenPane()
        pane.type("seq 90\n")
        await wait("long answer") { rows(pane).contains("90") }
        check(grid.accessibilityScroll(.down), "scrolled screen")
        await wait("past lines") { pane.sheet.back > 0 && !rows(pane).contains("90") }
        return (pane, { UIGraphicsImageRenderer(bounds: grid.bounds).pngData { _ in grid.draw(grid.bounds) } })
    }

    private func pcScrolled() async throws {
        let (pane, picture) = try await scrolledPane()
        for under in 0...1 { check(pane.sheet.line(pane.sheet.first + pane.sheet.rows + under)?.isEmpty == false, "lines under the scrolled screen") }
        for _ in 0..<3 {
            let (back, seen) = (pane.sheet.back, picture())
            _ = try await stage("print")
            await wait("new lines below") { pane.sheet.back == back + 5 }
            check(seen == picture(), "lines that stay in place")
        }
    }

    private func pcCut() async throws {
        let (pane, picture) = try await scrolledPane()
        let (parked, kept) = (pane.sheet.back, picture())
        _ = try await stage("cut")
        _ = try await stage("print")
        await wait("same lines after the PC returns", 30) { pane.sheet.back == parked + 5 }
        check(kept == picture(), "lines that stay in place after the PC returns")
    }

    private func pcCtrl() async throws {
        let (pane, _) = try await scrolledPane()
        await tap("key:ctrl")
        pane.type("c")
        await wait("key with Ctrl") { pane.sheet.back == 0 && rows(pane).contains("$ ^C") && pane.ctrl }
        guard let typing = field("pc-input") as? PcTyping else { throw Failure("screen of the PC") }
        typing.setMarkedText("ｑ", selectedRange: NSRange(location: 1, length: 0))
        await wait("unsettled letter with Ctrl") { rows(pane).contains("$ [ctrl+q]") && !typing.composing && typing.text == PcTyping.filler }
        typing.setMarkedText("あ", selectedRange: NSRange(location: 1, length: 0))
        await tap("key:tab")
        await wait("keys while Ctrl is held") { rows(pane).contains("$ [ctrl+q][ctrl+a][ctrl+tab]") }
        await tap("key:break")
        check(pane.ctrl, "Ctrl held after ^C")
        await tap("key:ctrl")
        pane.type("c")
        await wait("letter after Ctrl is let go") { rows(pane).last == "$ c" && !pane.ctrl }
    }

    private func pcHeldKeys() async throws {
        let pane = try await farPane()
        let sent = { (key: String) in pane.sheet.text().components(separatedBy: "[\(key)]").count - 1 }
        await seek("key:left")
        guard let left = button("key:left"), let tab = button("key:tab") else { throw Failure("keys of the PC") }
        left.land(nil)
        left.stop()
        await wait("arrow sent as the finger lands") { sent("left") == 1 }
        tab.land(nil)
        await wait("Tab sent as the finger lands") { sent("tab") == 1 }
        await pause(0.6)
        tab.stop()
        left.land(nil)
        await wait("arrow repeated while held") { sent("left") > 3 }
        left.stop()
        await pause(0.4)
        let all = sent("left")
        await pause(0.2)
        check(sent("left") == all && sent("tab") == 1, "keys that stop with the finger")
    }

    private func pcRestarted() async throws {
        let pane = try await farPane()
        pane.type("exit\n")
        await tap("pc-restart")
        await wait("restarted terminal") { !pane.exited && rows(pane) == ["$"] }
    }

    private func pcTwin() async throws {
        let pane = try await farPane()
        guard let id = pane.terminal else { throw Failure("terminal of the PC") }
        m.addWindow(Place("terminal"))
        m.window.terminal.show(m, pane.pc, id, "")
        guard let twin = m.window.terminal.pane as? Far else { throw Failure("terminal in another tab") }
        await wait("terminal in another tab") { twin.sheet.text() == "$" }
        m.select(0)
        await seek("key:ctrl")
        await wait("terminal in the first tab") { pane.terminal == id && rows(pane) == ["$"] }
        pane.type(second + "\n")
        await wait("answer in the first tab") { rows(pane).contains("> " + second) }
    }

    private func pcEnded() async throws {
        let pane = try await farPane()
        await tap("terminal-menu")
        await tap("menu:ターミナルを終了")
        await tap("confirm")
        await wait("ended terminal") { pane.gone }
        await tap("pc-new")
        await wait("next terminal") { pane.terminal != nil && rows(pane) == ["$"] }
    }

    private func pcBackground() async throws {
        let pane = try await farPane()
        let shell = m.window.terminal
        shell.close(shell.index)
        check(shell.background.contains { $0 === pane }, "PC terminal in the background")
        await pause(0.8)
        await tap("pane-background")
        await tap("background-end:\(shell.background.firstIndex { $0 === pane } ?? 0)")
        await tap("confirm")
        await wait("ended background terminal of the PC", 30) { !shell.background.contains { $0 === pane } }
    }

    private func pcChat() async throws -> (own: String, talk: Talk) {
        let pc = try await ownPc()
        _ = try answering("shell")
        try await m.load()
        let own = m.base.text("mainBotId")
        m.openChat(own)
        let talk = m.talk(own)
        await wait("PC of the bot") { talk.pc == pc }
        return (own, talk)
    }

    private func pcAsking() async throws -> (own: String, talk: Talk) {
        let (own, talk) = try await pcChat()
        talk.send(second)
        await seek("pc-allow", 60)
        return (own, talk)
    }

    private func ended(_ talk: Talk) async {
        talk.stop()
        await wait("stopped answer", 60) { !talk.running }
    }

    private func pcAllowed() async throws {
        let (_, talk) = try await pcChat()
        await write(second)
        await seek("pc-allow", 60)
        await capture("pc-ask")
        await tap("pc-allow")
        await wait("next command", 60) { talk.steps.contains { $0.text("s") == "done" } && talk.asks != nil }
        await capture("pc-steps")
        let closed = chatPage?.contentSize.height ?? 0
        await tap("steps")
        await wait("opened commands") { (chatPage?.contentSize.height ?? 0) > closed }
        await capture("pc-steps-open")
        UIPasteboard.general.string = ""
        await hold("step")
        await tap("menu:コピー")
        await wait("copied command") { UIPasteboard.general.string?.isEmpty == false }
        await tap("steps")
        await tap("停止")
        await wait("stopped answer", 60) { !talk.running }
        check(talk.history.contains { $0.text("kind") == "tools" }, "commands of the answer")
        check(!talk.pc.isEmpty, "PC of the stopped answer")
    }

    private func pcAskedInClosedTab() async throws {
        let (own, talk) = try await pcAsking()
        m.addWindow()
        m.closeWindow(0)
        m.openChat(own)
        check(m.talk(own) === talk, "answer in a tab that was closed")
        await seek("pc-allow")
        await ended(talk)
    }

    private func pcAskedByShortcut() async throws {
        let (own, talk) = try await pcAsking()
        let asked = Task { try await m.errand(own, third) { _ in } }
        await wait("question of a shortcut beside a waiting answer", 60) { m.talk(own) !== talk && m.talk(own).asks != nil }
        await seek("pc-allow")
        await ended(m.talk(own))
        _ = try? await asked.value
        m.closeWindow(m.active)
        check(m.talk(own) === talk, "waiting answer behind a shortcut")
        await ended(talk)
    }

    private func pcRoutine() async throws {
        let (own, talk) = try await pcAsking()
        let routine = try await act("make", ["kind": "routine", "workspace": nil]).selfID
        for (key, value) in [("bot", own), ("prompt", first), ("enabled", false)] as [(String, Any)] { try await put("routine", routine, key, value) }
        try await m.load()
        m.addWindow()
        m.closeWindow(0)
        m.runRoutine(own, routine, "")
        let turn = m.talk(own)
        check(turn !== talk, "routine beside a waiting answer")
        await wait("command of the routine", 60) { turn.steps.contains { $0.text("s") == "done" } }
        check(turn.asks == nil, "question of the routine")
        await tap("停止")
        await wait("stopped routine", 60) { !turn.running }
        m.openChat(own, talk.id)
        check(m.talk(own) === talk, "waiting answer opened from another chat")
        await seek("pc-allow")
        await ended(talk)
    }

    private func pcAskedInLeftProfile() async throws {
        let (own, talk) = try await pcAsking()
        try await m.change("w6jt3p", "r5mt28")
        check(m.talks.isEmpty, "answers of another profile")
        try await m.change(key, m.profiles[key] ?? "")
        m.forgetProfile("w6jt3p")
        m.verified()
        m.openChat(own)
        check(m.talk(own) === talk, "answer in a profile that was left")
        await seek("pc-allow")
        await ended(talk)
    }

    private func pcShell() async throws {
        let (_, talk) = try await pcChat()
        let pc = talk.pc
        m.settings("AiBehavior")
        for (tag, text, used) in [("shell:off", "使わない", ""), ("shell:\(pc):sh", "t4hz9wqm　sh", pc), ("shell:auto", "自動", pc)] {
            await tap("menu:AiShell")
            await tap(tag)
            await wait("shell \(text)") { (try? await setting("AiShell").text("text")) == text }
            await wait("PC of the bot with \(text)") { talk.pc == used }
        }
        await capture("ai-shell")
    }

    private func pcGithub() async throws {
        _ = try await ownPc()
        m.settings("AiGithub")
        await seek("github-read")
        await capture("github-pc")
        await tap("menu:AiAccount")
        await tap("menu:このスマホ")
        await seek("github-in")
        await capture("github-phone")
        await tap("menu:AiAccount")
        await tap("menu:t4hz9wqm")
        await seek("github-read")
    }

    private func pageLeft() async throws {
        let page = UIViewController()
        m.present(page)
        await wait("page being opened") { page.isBeingPresented }
        m.dismiss(page)
        await wait("page closed after it opened") { window.rootViewController?.presentedViewController == nil }
    }

    private func keptOverLock() async throws {
        m.verified(true)
        let own = m.base.text("mainBotId")
        m.openChat(own)
        let talk = m.talk(own)
        await wait("bot page") { talk.form != nil }
        try m.stand(nil)
        talk.send(first)
        m.lock()
        await wait("failed answer") { !talk.running }
        m.verified()
        await wait("message kept over the lock") { !m.locked && m.drafts[talk.draft] == first }
    }

    private func pcAgents() async throws -> String {
        let pc = try await ownPc()
        await wait("agents added on the PC") {
            _ = try? await m.send(pcAction("open", ["id": pc, "secret": m.pcSecret(), "lock": true]))
            await m.remote.load()
            return m.services().contains { $0.text("name") == "c8j3yp" }
        }
        guard let service = m.services().first(where: { $0.text("kind") == "agent" })?.selfID else { throw Failure("agent") }
        return service
    }

    private func agentChosen() async throws {
        let service = try await pcAgents()
        m.settings("AiModel")
        await tap("service")
        await tap("service:" + service)
        await wait("agent chosen in the settings") { Seat(m: m, fit: m.fitting).served().id == service }
        await tap("model")
        await seek("model:y9fz3wqd", 60)
        await capture("acp-models")
        await tap("model:y9fz3wqd")
        await wait("depths of the model") { m.depths(Seat(m: m, fit: m.fitting).served()).map(\.0) == ["default", "high", "ultra"] }
        await tap("effort:ultra")
        await wait("chosen agent") { let served = Seat(m: m, fit: m.fitting).served(); return served.id == service && served.model == "y9fz3wqd" && served.effort == "ultra" }
        Seat(m: m, fit: m.fitting).effort("default")
        await wait("usual depth") { Seat(m: m, fit: m.fitting).served().effort == "default" }
    }

    private func agentTalk() async throws -> Talk {
        let service = try await pcAgents()
        Seat(m: m).service(service)
        await wait("agent of the PC") { Seat(m: m).served().id == service }
        Seat(m: m).model("y9fz3wqd")
        await wait("model of the agent") { Seat(m: m).served().model == "y9fz3wqd" }
        let own = m.base.text("mainBotId")
        m.openChat(own)
        let talk = m.talk(own)
        await wait("bot page") { talk.form != nil }
        return talk
    }

    private func agentAnswer() async throws {
        let talk = try await agentTalk()
        await write(second)
        await wait("answer that is being written", 60) { talk.running && talk.writing.hasPrefix("吾輩は猫") }
        await capture("acp-writing")
        await wait("answer of the agent", 60) { !talk.running && talk.history.last?.text("text").hasPrefix(first + second) == true }
        check(talk.fault.isEmpty, "agent: \(talk.fault)")
        await capture("acp-answer")
    }

    private func agentStopped() async throws {
        let talk = try await agentTalk()
        await write(first)
        await wait("next answer", 60) { !talk.writing.isEmpty }
        await tap("停止")
        await wait("stopped agent", 60) { !talk.running && talk.history.last?.text("text").hasPrefix("中止しました") == true }
    }

    private func agentRefused() async throws {
        let talk = try await agentTalk()
        _ = try await stage("view")
        await write(first)
        await wait("agent refused to a phone that only views", 60) { !talk.running && talk.history.last?.text("text").contains("このスマホは閲覧のみです") == true }
    }

    private func steady(_ talk: Talk) async {
        let moving = views(window).compactMap { $0 as? MotesView }.first?.layer.sublayers ?? []
        check(moving.count == 18 && moving.allSatisfy { $0.animationKeys()?.count == 2 }, "moving background: \(moving.count)")
        await pause(0.5)
        let stamp = m.stamp
        Drawn.counts = [:]
        for text in [first, first + second, first + second + third] {
            talk.writing = text
            await wait("answer being written") { Drawn.counts[text] != nil || Drawn.counts["prose:" + text] != nil }
        }
        let again = Drawn.counts.filter { $0.key.hasPrefix("\(ObjectIdentifier(talk))") }
        check(m.stamp != stamp || again.isEmpty, "earlier messages drawn again: \(again)")
        talk.writing = ""
        await pause(0.5)
        guard let page = chatPage else { return flaw("page of the chat") }
        let from = page.contentOffset
        Drawn.counts = [:]
        for step in 1...10 {
            page.contentOffset.y = from.y - CGFloat(step)
            await pause(0.03)
        }
        check(m.stamp != stamp || Drawn.counts.isEmpty, "drawn again while scrolling: \(Drawn.counts)")
        page.contentOffset = from
    }

    private func failedRun() async throws -> String {
        _ = try answering("cat")
        try await m.load()
        m.window.go(Place("bot", m.base.text("mainBotId")))
        let earlier = try await m.read(screen("runs")).rows("rows").map(\.selfID)
        m.check()
        var failed = ""
        await wait("failed check") {
            let rows = (try? await m.read(screen("runs")))?.rows("rows") ?? []
            failed = rows.first { $0.flag("failed") && !earlier.contains($0.selfID) }?.selfID ?? ""
            return !failed.isEmpty && !m.checking && m.autos.isEmpty
        }
        guard !failed.isEmpty else { throw Failure("実行") }
        return failed
    }

    private func checkFailed() async throws {
        let failed = try await failedRun()
        await tap("run:" + failed)
        await capture("run-failed")
        await tap("run-close:" + failed)
        await wait("closed reason") { button("run-close:" + failed) == nil }
    }

    private func runsListed() async throws {
        let failed = try await failedRun()
        await tap("run-close:" + failed)
        await wait("closed reason") { button("run-close:" + failed) == nil }
        await tap("chat-menu")
        await tap("menu:AI の実行履歴")
        await tap("run:" + failed)
        await capture("runs")
        await tap("チャットに戻る")
    }

    private func controls() -> [TouchView] {
        views(window).compactMap { $0 as? TouchView }.filter { $0.enabled && !$0.accessibilityTraits.contains(.selected) && !($0.accessibilityIdentifier ?? "").isEmpty }
    }

    private func sort(_ tag: String) -> String {
        tag.lowercased().replacingOccurrences(of: "[0-9a-hjkmnp-tv-z]{26}|[0-9a-f-]{36}|[0-9]+", with: "#", options: .regularExpression)
    }

    private func sight() async -> [String] {
        let sections = (try? await m.read(screen("settings", ["q": ""])))?.rows("pages") ?? []
        return meter.aside { seen(sections) }
    }

    private func seen(_ sections: [Record]) -> [String] {
        let all = views(window)
        let marks = all.compactMap { $0 as? TouchView }.map { "\($0.accessibilityIdentifier ?? "")|\($0.enabled)|\($0.accessibilityTraits.contains(.selected))|\(Int($0.bounds.width))" }
        let words = all.compactMap { ($0 as? UITextField)?.text ?? ($0 as? UITextView)?.text }
        let kept = sections.map { "\($0.rows("sections"))" }
        let state = ["\(m.layers.stack.count)", "\(m.layers.notice != nil)", "\(m.window.place)", "\(m.window.menu)", "\(window.rootViewController?.presentedViewController != nil)", "\(all.contains { $0.isFirstResponder })"]
        return marks + words + kept + state
    }

    private func uncover() async {
        for _ in 0..<10 {
            guard let shown = window.rootViewController?.presentedViewController else { return }
            await wait("opened \(type(of: shown))") { !shown.isBeingPresented }
            for _ in 0..<80 where !views(shown.view).contains(where: { "\(type(of: $0))".contains("Remote") || "\(type(of: $0))".contains("Host") }) { await pause(0.1) }
            await pause(3)
            shown.dismiss(animated: false)
            await pause(0.3)
        }
    }

    private func fonts() async throws {
        let (stock, mono) = (try await setting("Font").text("stock"), try await setting("MonoFont").text("stock"))
        func kept() async -> [String] { (try? await setting("Font").strings("fonts")) ?? [] }
        m.settings("Look")
        await tap("font:Font")
        await enter("フォントを検索", mono)
        await tap("font:" + mono)
        await wait("second font") { await kept() == [stock, mono] }
        let grip = views(window).compactMap { $0 as? GripView }.last { $0.accessibilityIdentifier == "font-grip:1" }
        for done in [false, true] { grip?.slide(-10, done) }
        await wait("first font") { await kept() == [mono, stock] && Look.face(12).fontName.hasPrefix("JetBrainsMono") }
        await capture("fonts")
        await tap("font-remove:0")
        await wait("standard font") { (try? await setting("Font").flag("changed")) == false && Look.face(12).fontName.hasPrefix("LINESeedJP") }
    }

    private func sync() async throws {
        m.settings("Sync")
        await tap("peer-listen")
        await wait("listening") { !m.sync.address.isEmpty || !m.sync.addresses.isEmpty }
        await capture("sync")
        m.sync.cancel()
        await wait("stopped sync") { shows("peer-listen") }
    }

    private var calendarNames: [String] { ["v4n8xw", "k9tq4z", "x2hv7c"] }

    private func events(_ place: EKCalendar, _ days: Double = 16) -> [EKEvent] {
        let store = EKEventStore()
        let found = store.predicateForEvents(withStart: Date(), end: daysAhead(days), calendars: store.calendars(for: .event).filter { $0.calendarIdentifier == place.calendarIdentifier })
        return store.events(matching: found)
    }

    private func ownPlace(_ type: EKEntityType, _ store: EKEventStore) throws -> EKCalendar {
        if let found = store.calendars(for: type).first(where: { $0.title == "malakt-mahoz" && $0.allowsContentModifications }) { return found }
        let made = EKCalendar(for: type, eventStore: store)
        made.title = "malakt-mahoz"
        made.source = (type == .event ? store.defaultCalendarForNewEvents : store.defaultCalendarForNewReminders())?.source
        try store.saveCalendar(made, commit: true)
        return made
    }

    private func calendarPlace() throws -> (store: EKEventStore, place: EKCalendar) {
        guard EKEventStore.authorizationStatus(for: .event).rawValue == 3 else { throw Failure("access to the calendar") }
        let store = EKEventStore()
        let place = try ownPlace(.event, store)
        func old() -> EKEvent? { store.events(matching: store.predicateForEvents(withStart: Date(), end: daysAhead(30), calendars: [place])).first { calendarNames.contains($0.title) } }
        while let event = old() { try store.remove(event, span: .futureEvents, commit: true) }
        return (store, place)
    }

    private func calendarTied(weekly: Bool) async throws -> EKCalendar {
        let (store, place) = try calendarPlace()
        let event = EKEvent(eventStore: store)
        event.calendar = place
        event.title = weekly ? "k9tq4z" : "v4n8xw"
        event.startDate = daysAhead(weekly ? 1 : 2)
        event.endDate = event.startDate.addingTimeInterval(weekly ? 1800 : 3600)
        if weekly {
            event.addRecurrenceRule(EKRecurrenceRule(recurrenceWith: .weekly, interval: 1, end: nil))
            event.addAlarm(EKAlarm(relativeOffset: -600))
        }
        try store.save(event, span: weekly ? .futureEvents : .thisEvent, commit: true)
        m.prefs.set(try JSONEncoder().encode([CalendarPair(calendar: place.calendarIdentifier, spaces: [space], into: space)]), forKey: "agenda.\(key).calendar")
        m.settings("Sync")
        await calendarSynced(place)
        return place
    }

    private func calendarSynced(_ place: EKCalendar) async {
        await tap("calendar-sync")
        await wait("end of the sync") { button("calendar-remove:" + place.calendarIdentifier) != nil }
    }

    private func calendarTasks(_ names: [String]) async throws -> [Record] {
        try await m.send(native("home"), key).rows("tasks").filter { names.contains($0.text("title")) }
    }

    private func calendarEdit(_ id: String, _ entries: [String: Any?]) async throws -> Record {
        let form = try await m.send(native("edit", ["kind": "task", "id": id])).obj("values")
        _ = try await m.send(native("save", ["kind": "task", "id": id, "original": form, "values": form.with(entries)]))
        return form
    }

    private func calendarChosen() async throws {
        let place = try calendarPlace().place
        m.settings("Sync")
        let id = place.calendarIdentifier
        if button("calendar-remove:" + id) == nil { await tap("calendar-start") }
        await wait("calendar to sync") { button("calendar-remove:" + id) != nil }
        await tap("calendar-space:" + id)
        await tap("pick:all")
        await tap("pick:" + space)
        await tap("dialog-close")
        await seek("calendar-sync")
        await capture("calendar")
    }

    private func calendarEvent() async throws {
        let place = try await calendarTied(weekly: false)
        guard let task = try await calendarTasks(["v4n8xw"]).first?.selfID else { throw Failure("task of the event") }
        let form = try await calendarEdit(task, ["description": first])
        check(!form.text("start").isEmpty && !form.text("due").isEmpty && form.text("workspace") == space, "start, end and workspace of the event")
        await calendarSynced(place)
        check(events(place).contains { $0.title == "v4n8xw" && $0.notes == first }, "event of the task")
        await calendarSynced(place)
        check(events(place).filter { $0.title == "v4n8xw" }.count == 1, "one event")
        check(try await calendarTasks(["v4n8xw"]).count == 1, "one task")
    }

    private func calendarRound() async throws {
        let place = try await calendarTied(weekly: true)
        let found = try await calendarTasks(["k9tq4z", "x2hv7c"])
        check(found.count == 1, "one round of the repeating event")
        guard let round = found.first?.selfID else { throw Failure("task of the round") }
        _ = try await calendarEdit(round, ["title": "x2hv7c"])
        await calendarSynced(place)
        await calendarSynced(place)
        let titles = events(place).compactMap(\.title)
        check(titles.filter { $0 == "x2hv7c" }.count == 1 && titles.filter { $0 == "k9tq4z" }.count == 2, "only one round changed")
        check(try await calendarTasks(["k9tq4z", "x2hv7c"]).count == 1, "one task of the round")
    }

    private func calendarLeft() async throws {
        let place = try await calendarTied(weekly: false)
        await tap("calendar-remove:" + place.calendarIdentifier)
        await tap("confirm")
        await wait("calendar let go") { button("calendar-sync") == nil && button("calendar-start") != nil }
        check(events(place).contains { $0.title == "v4n8xw" }, "event stays")
        check(try await calendarTasks(["v4n8xw"]).count == 1, "task stays")
    }

    private func calendarPickedAgain() async throws {
        let (store, place) = try calendarPlace()
        let space = try await workspaceShown("h3qd7m")
        let id = place.calendarIdentifier
        let held = "held.\(key).\(id)", armed = "armed.\(key).\(id)"
        m.prefs.set(try JSONEncoder().encode([CalendarPair(calendar: id, spaces: [space], into: space)]), forKey: "agenda.\(key).calendar")
        m.prefs.set(true, forKey: held)
        _ = Mobile()
        check(!m.prefs.bool(forKey: held), "pairing held no longer")
        let event = EKEvent(eventStore: store)
        event.calendar = place
        event.title = "v4n8xw"
        event.startDate = daysAhead(2)
        event.endDate = event.startDate.addingTimeInterval(3600)
        try store.save(event, span: .thisEvent, commit: true)
        await wait("task of the event", 20) { await !idOf("v4n8xw").isEmpty && m.prefs.bool(forKey: armed) }
        let task = await idOf("v4n8xw")
        m.settings("Sync")
        func toggled() async {
            await tap("calendar-space:" + id)
            await tap("pick:" + space)
            await tap("dialog-close")
        }
        await toggled()
        await wait("sync forgotten") { !m.prefs.bool(forKey: armed) }
        try store.remove(event, span: .thisEvent, commit: true)
        await toggled()
        await calendarSynced(place)
        await wait("synced again", 20) { m.prefs.bool(forKey: armed) }
        let kept = await idOf("v4n8xw")
        check(kept == task, "task stays")
    }

    private func calendars() async throws {
        func kept(_ name: String) async -> Record {
            let accounts = ((try? await m.send(native("caldav", ["command": "list"]))) ?? [:]).rows("accounts")
            return accounts.flatMap { $0.rows("calendars") }.first { $0.text("name") == name } ?? [:]
        }
        let places: [Record] = [("c7ge82", false), ("k3vw9r", true)].map { ["href": "/\($0.0)/", "name": $0.0, "read": $0.1] }
        let found: Record = ["base": "https://az5pk3.example/dav/", "user": "h4n8wq", "addresses": [String](), "calendars": places]
        let values: Record = ["found": line(found), "chosen": line(["/c7ge82/"]), "name": "t8mz4q"]
        let account = try await m.send(native("caldav", ["command": "add", "values": values])).text("added")
        let (id, own) = (await kept("c7ge82").selfID, await kept("c7ge82").text("workspace"))
        m.settings("Sync")
        await tap("caldav-on:" + id)
        await wait("calendar without a workspace") { await kept("c7ge82").text("workspace").isEmpty && button("caldav-link:" + id) == nil }
        await tap("caldav-on:" + id)
        await wait("same workspace again") { await kept("c7ge82").text("workspace") == own }
        await seek("caldav-link:" + id)
        await capture("caldav")
        await tap("caldav-link:" + id)
        await tap("menu:新しいワークスペース")
        await wait("new workspace of the calendar") { ![own, ""].contains(await kept("c7ge82").text("workspace")) }
        await wait("fault of the account") { m.accounts.faults[account] != nil && !m.accounts.syncing.contains(account) }
        let (healthy, busy): (Record, Record) = ([account: ["syncing": false]], [account: ["syncing": true]])
        m.accounts.hears(healthy, healthy)
        m.accounts.hears(healthy, busy)
        check(m.accounts.faults[account] != nil, "fault kept until a sync ends well")
        m.accounts.hears(busy, healthy)
        check(m.accounts.faults[account] == nil, "fault gone after a sync that ended well")
        await tap("caldav-remove:" + account)
        await tap("confirm")
        await wait("removed account") { await kept("c7ge82").isEmpty }
    }

    private func workspaceShown(_ name: String) async throws -> String {
        let made = try await act("new_workspace").selfID
        try await act("rename_workspace", ["id": made, "text": name])
        try await m.load()
        m.window.go(Place("list", made))
        await wait("list of \(name)") { m.window.place == Place("list", made) && button("fab") != nil }
        return made
    }

    private func idOf(_ title: String) async -> String { (try? await calendarTasks([title]))?.first?.selfID ?? "" }

    private func statusOf(_ id: String) async -> String { await sheet(id).obj("status").selfID }

    private func listed(_ id: String) -> Bool {
        guard let row = button("task:" + id) else { return false }
        return meter.aside {
            let point = row.convert(CGPoint(x: row.bounds.midX, y: 20), to: window)
            return window.bounds.contains(point) && window.hitTest(point, with: nil) === row
        }
    }

    private func writtenInTheList(_ title: String) async -> String {
        await tap("fab")
        await enter("title-input", title)
        dismissKeyboard()
        await tap("detail-close")
        await wait("task \(title)", 20) { await !idOf(title).isEmpty && m.window.task.isEmpty }
        let id = await idOf(title)
        await wait("row of \(title)") { listed(id) }
        return id
    }

    private func taskFromStartToEnd() async throws {
        _ = try await workspaceShown("h3qd7m")
        let names = ["b6wt2k", "n5rj8c"]
        var ids: [String] = []
        for name in names { ids.append(await writtenInTheList(name)) }
        for (at, id) in ids.enumerated() {
            await openTask(id)
            for (button, status) in [("完了にする", "completed"), ("再開する", "needs_action"), ("中止にする", "cancelled"), ("再開する", "needs_action")] {
                await tap(button)
                await wait("\(status) by \(button)") { await statusOf(id) == status }
            }
            await tap("このタスクを削除")
            await tap("キャンセル")
            await wait("delete cancelled") { button("キャンセル") == nil }
            let kept = await idOf(names[at])
            check(kept == id, "task kept by the cancel")
            await tap("このタスクを削除")
            await tap("confirm")
            await wait("deleted task") { await idOf(names[at]).isEmpty && m.window.task.isEmpty && button("task:" + id) == nil }
            if at == 0 {
                let other = await idOf(names[1])
                check(other == ids[1] && listed(ids[1]), "other task kept")
            }
        }
    }

    private func commented(_ id: String, _ body: String) async -> String {
        await sheet(id).rows("timeline").first { $0.text("body") == body }?.selfID ?? ""
    }

    private func workspaceOf(_ id: String) async -> String { (try? await m.send(native("edit", ["kind": "task", "id": id])))?.obj("values").text("workspace") ?? "" }

    private func partsOfATask() async throws {
        let other = try await act("new_workspace").selfID
        try await act("rename_workspace", ["id": other, "text": "s6pj2w"])
        _ = try await workspaceShown("h3qd7m")
        let ids = [await writtenInTheList("b6wt2k"), await writtenInTheList("n5rj8c")]
        let id = ids[0]
        m.window.go(Place("list", "all"))
        await wait("every task") { listed(id) }
        await openTask(id)
        await enter("composer", "w8kd3n")
        await tap("comment-send")
        await wait("comment") { await !commented(id, "w8kd3n").isEmpty }
        let comment = await commented(id, "w8kd3n")
        await tap("bubble:" + comment)
        await tap("編集")
        func editor() -> UITextView? {
            views(window).compactMap { $0 as? UITextView }.first { $0.text == "w8kd3n" && tagged($0.accessibilityIdentifier, "composer") }
        }
        await wait("editor of the comment") { editor() != nil }
        if let view = editor() {
            view.becomeFirstResponder()
            view.text = "j2vc9t"
            view.delegate?.textViewDidChange?(view)
            await settle()
        }
        await tap("edit-save")
        await wait("edited comment") { await commented(id, "j2vc9t") == comment }
        await tap("bubble:" + comment)
        await tap("削除")
        await wait("deleted comment") { await commented(id, "j2vc9t").isEmpty }

        await enter("subtask-input", "r4mz7q", done: true)
        await wait("subtask") { await sheet(id).obj("subtasks").rows("rows").first?.text("title") == "r4mz7q" }
        let sub = await sheet(id).obj("subtasks").rows("rows").first?.selfID ?? ""
        await tap("subtask:" + sub)
        await wait("page of the subtask") { m.window.task == sub }
        await tap("detail-close")
        await openTask(id)

        await enter("label-input", "k9tq4z", done: true)
        await wait("label") { button("unlabel:k9tq4z") != nil }
        await tap("unlabel:k9tq4z")
        await wait("label taken off") { button("unlabel:k9tq4z") == nil }

        await tap("URL を追加")
        await enter("url-input", "https://q7xk2mvp.example/x2hv7c", done: true)
        await wait("URL") { await !sheet(id).rows("urls").isEmpty }
        let label = await sheet(id).rows("urls").first?.text("label") ?? ""
        await tap("unlink:" + label)
        await wait("URL taken off") { await sheet(id).rows("urls").isEmpty }
        await tap("detail-close")

        for one in ids { await tap("pick:" + one) }
        await tap("移動")
        await tap("place:" + other)
        await wait("both moved") {
            let places = [await workspaceOf(ids[0]), await workspaceOf(ids[1])]
            return places == [other, other] && m.window.picked.isEmpty
        }
        for one in ids { await tap("pick:" + one) }
        await tap("削除")
        await tap("confirm")
        await wait("both deleted") {
            let left = [await idOf("b6wt2k"), await idOf("n5rj8c")]
            return left == ["", ""] && m.window.picked.isEmpty
        }
    }

    private func linkedByClosingTheSettings(_ tag: String, _ place: String, _ space: String) async {
        m.prefs.removeObject(forKey: "agenda.\(key).\(tag)")
        m.settings("Sync")
        await tap("\(tag)-start")
        await wait("\(tag) to link") { button("\(tag)-remove:" + place) != nil }
        await tap("\(tag)-space:" + place)
        await tap("pick:all")
        await tap("pick:" + space)
        await tap("dialog-close")
        if tag == "calendar" {
            await tap("\(tag)-into:" + place)
            await tap("pick:" + space)
        }
        await tap("dialog-close")
        await wait("settings closed") { m.layers.stack.isEmpty }
        await wait("\(tag) synced without the button", 20) { m.prefs.bool(forKey: "armed.\(key).\(place)") }
    }

    private func renamedInTheList(_ id: String, _ title: String) async {
        await openTask(id)
        await tap("detail-title")
        await enter("title-input", title)
        await tap("detail-close")
    }

    private func deletedInTheList(_ id: String) async {
        await openTask(id)
        await tap("このタスクを削除")
        await tap("confirm")
        await wait("deleted task") { m.window.task.isEmpty }
    }

    private func calendarFollows() async throws {
        let (store, place) = try calendarPlace()
        let space = try await workspaceShown("h3qd7m")
        await linkedByClosingTheSettings("calendar", place.calendarIdentifier, space)
        func made(_ title: String) throws {
            let event = EKEvent(eventStore: store)
            event.calendar = place
            event.title = title
            event.startDate = daysAhead(2)
            event.endDate = event.startDate.addingTimeInterval(3600)
            try store.save(event, span: .thisEvent, commit: true)
        }
        func there(_ title: String) -> Bool { events(place).contains { $0.title == title } }
        try made("b6wt2k")
        await wait("task of a new event", 20) { await !idOf("b6wt2k").isEmpty }
        let first = await idOf("b6wt2k")
        await renamedInTheList(first, "n5rj8c")
        await wait("renamed event", 20) { there("n5rj8c") && !there("b6wt2k") }
        let other = EKEventStore()
        let mine = other.calendars(for: .event).filter { $0.calendarIdentifier == place.calendarIdentifier }
        guard let event = other.events(matching: other.predicateForEvents(withStart: Date(), end: daysAhead(16), calendars: mine)).first(where: { $0.title == "n5rj8c" }) else { throw Failure("renamed event") }
        try other.remove(event, span: .thisEvent, commit: true)
        await wait("task deleted with its event", 20) { await idOf("n5rj8c").isEmpty }
        try made("d9xk4v")
        await wait("task of another event", 20) { await !idOf("d9xk4v").isEmpty }
        let second = await idOf("d9xk4v")
        await deletedInTheList(second)
        await wait("event deleted with its task", 20) { !there("d9xk4v") }
    }

    private var reminderNames: [String] { ["r4mz7q", "w8kd3n", "j2vc9t", "f7qx2n", "t3vk8m", "g5nw2c"] }

    private func reminderItems() async -> (store: EKEventStore, found: [EKReminder]) {
        let store = EKEventStore()
        let found: [EKReminder] = await withCheckedContinuation { done in
            store.fetchReminders(matching: store.predicateForReminders(in: nil)) { fetched in done.resume(returning: fetched ?? []) }
        }
        return (store, found.filter { reminderNames.contains($0.title) })
    }

    private func reminder(_ title: String) async -> EKReminder? { await reminderItems().found.first { $0.title == title } }

    private func remindersFollow() async throws {
        guard EKEventStore.authorizationStatus(for: .reminder).rawValue == 3 else { throw Failure("access to the reminders") }
        let old = await reminderItems()
        for item in old.found { try old.store.remove(item, commit: true) }
        let place = try ownPlace(.reminder, old.store)
        let space = try await workspaceShown("h3qd7m")
        await linkedByClosingTheSettings("reminders", place.calendarIdentifier, space)
        let id = await writtenInTheList("r4mz7q")
        await wait("reminder of a new task", 20) { await reminder("r4mz7q") != nil }
        await openTask(id)
        await tap("完了にする")
        await wait("completed reminder", 20) { await reminder("r4mz7q")?.isCompleted == true }
        await tap("再開する")
        await wait("reopened reminder", 20) { await reminder("r4mz7q")?.isCompleted == false }
        await tap("detail-close")
        let done = await reminderItems()
        guard let item = done.found.first(where: { $0.title == "r4mz7q" }) else { throw Failure("reminder to complete") }
        item.isCompleted = true
        try done.store.save(item, commit: true)
        await wait("task completed with its reminder", 20) { await statusOf(id) == "completed" }
        let gone = await reminderItems()
        guard let removed = gone.found.first(where: { $0.title == "r4mz7q" }) else { throw Failure("reminder to delete") }
        try gone.store.remove(removed, commit: true)
        await wait("task deleted with its reminder", 20) { await idOf("r4mz7q").isEmpty }
        let store = EKEventStore()
        let made = EKReminder(eventStore: store)
        made.calendar = store.calendars(for: .reminder).first { $0.calendarIdentifier == place.calendarIdentifier }
        made.title = "f7qx2n"
        try store.save(made, commit: true)
        let second = await writtenInTheList("j2vc9t")
        await wait("reminder of another task", 20) { await reminder("j2vc9t") != nil }
        await deletedInTheList(second)
        await wait("reminder deleted with its task", 20) { await reminder("j2vc9t") == nil }
        let taken = await idOf("f7qx2n")
        check(taken.isEmpty, "no task of a new reminder")
        let kept = await reminder("f7qx2n")
        check(kept != nil, "new reminder stays")
    }

    private func chip(_ label: String) async {
        func found() -> TouchView? {
            views(window).compactMap { $0 as? TouchView }.last { $0.accessibilityLabel == label && $0.enabled && reachable($0) }
        }
        await wait("chip \(label)") { found() != nil }
        found()?.fire()
        await settle()
    }

    private func chatted(_ text: String) async {
        await write(text)
        await wait("answer to \(text)", 60) {
            !m.talk(bot).running && said(m.talk(bot), "me").last?.text("text") == text && m.talk(bot).history.last?.text("text") == first
        }
    }

    private func chatsDeleted() async throws {
        _ = try await talking("cat")
        await chatted(second)
        let older = m.talk(bot).id
        await tap("新しいチャット")
        await wait("new chat") { m.talk(bot).id != older && said(m.talk(bot), "me").isEmpty }
        await chatted("x6dn3q")
        let newer = m.talk(bot).id
        check(newer != older, "two chats")
        await tap("会話の一覧")
        await tap("chat-delete:" + older)
        await tap("キャンセル")
        await wait("cancelled") { button("キャンセル") == nil && button("chat:" + older) != nil }
        await tap("chat-delete:" + older)
        await tap("confirm")
        await wait("older chat deleted") { button("chat:" + older) == nil && button("chat:" + newer) != nil }
        check(m.talk(bot).id == newer && !said(m.talk(bot), "me").isEmpty, "open chat stays")
        await tap("chat-delete:" + newer)
        await tap("confirm")
        await wait("open chat deleted") { button("chat:" + newer) == nil && m.talk(bot).id != newer && said(m.talk(bot), "me").isEmpty }
    }

    private func prop(_ task: String, _ name: String) async -> Record {
        await sheet(task).rows("props").first { $0.selfID == name } ?? [:]
    }

    private func tasksChangedTogether() async throws {
        let person = try await act("make", ["kind": "person", "workspace": nil]).selfID
        try await put("person", person, "name", "w8dk3r")
        _ = try await workspaceShown("h3qd7m")
        let ids = [await writtenInTheList("b6wt2k"), await writtenInTheList("n5rj8c")]
        m.window.go(Place("list", "all"))
        await wait("every task") { listed(ids[0]) }
        for id in ids { await tap("pick:" + id) }
        let day = today()
        func dues() async -> [String] {
            var found: [String] = []
            for id in ids { found.append(String(((try? await m.send(native("edit", ["kind": "task", "id": id])))?.obj("values").text("due") ?? "").prefix(10))) }
            return found
        }
        await tap("期限")
        await tap("day:" + day)
        await tap("変更する")
        await wait("due dates") { await dues() == [day, day] }
        await tap("期限")
        await tap("期限なしにする")
        await wait("no due dates") { await dues() == ["", ""] }

        func labeled(_ labels: [String]) async -> Bool {
            for id in ids {
                let found = await prop(id, "labels").strings("labels")
                if found != labels { return false }
            }
            return true
        }
        await tap("ラベル")
        await enter("ラベル", "t4hz9w")
        dismissKeyboard()
        await tap("変更する")
        await wait("labels added") { await labeled(["t4hz9w"]) }
        await tap("ラベル")
        await chip("外す")
        await enter("ラベル", "t4hz9w")
        dismissKeyboard()
        await tap("変更する")
        await wait("labels removed") { await labeled([]) }

        func assigned(_ expected: Bool) async -> Bool {
            for id in ids {
                let found = await prop(id, "people").rows("people")
                if found.contains(where: { $0.selfID == person }) != expected { return false }
            }
            return true
        }
        await tap("担当")
        await chip("w8dk3r")
        await tap("変更する")
        await wait("person added") { await assigned(true) }
        await tap("担当")
        await chip("外す")
        await chip("w8dk3r")
        await tap("変更する")
        await wait("person removed") { await assigned(false) }
        await tap("選択を解除")
        await wait("nothing picked") { m.window.picked.isEmpty }
    }

    private func pinAndReview() async throws {
        _ = try await workspaceShown("h3qd7m")
        let id = await writtenInTheList("b6wt2k")
        await openTask(id)
        await enter("composer", "w8kd3n")
        await tap("comment-send")
        await wait("comment") { await !commented(id, "w8kd3n").isEmpty }
        let comment = await commented(id, "w8kd3n")
        func pins() async -> [String] { await sheet(id).rows("pinned").map(\.selfID) }
        await tap("bubble:" + comment)
        await tap("ピン留め")
        await wait("pinned") { await pins() == [comment] }
        await tap("bubble:" + comment)
        await tap("ピン留めを外す")
        await wait("unpinned") { await pins().isEmpty }

        func review() async -> Record {
            await sheet(id).rows("timeline").first { $0.text("kind") == "thread" && $0.obj("comment").text("body") == "j2vc9t" } ?? [:]
        }
        await enter("composer", "j2vc9t")
        await tap("レビューとしてコメント")
        await wait("review") { await !review().isEmpty }
        let thread = await review().selfID
        dismissKeyboard()
        await tap("resolve:" + thread)
        await wait("resolved") { await review().flag("resolved") }
        await tap("resolve:" + thread)
        await wait("opened again") { await !review().flag("resolved") }
    }

    private func tasksExportedAndImported() async throws {
        _ = try await workspaceShown("h3qd7m")
        let names = ["b6wt2k", "n5rj8c"]
        var ids: [String] = []
        for name in names { ids.append(await writtenInTheList(name)) }
        _ = try await act("comment", ["id": ids[0], "body": "w8kd3n"])
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("x2hv7c.zip")
        defer { try? FileManager.default.removeItem(at: file) }
        _ = try await m.send(edit("export", ["path": file.path]))
        for id in ids {
            await openTask(id)
            await tap("このタスクを削除")
            await tap("confirm")
            await wait("deleted") { m.window.task.isEmpty && button("task:" + id) == nil }
        }
        m.importTasks(file, "all")
        await wait("imported", 20) { listed(ids[0]) && listed(ids[1]) }
        for (name, id) in zip(names, ids) {
            let found = await idOf(name)
            check(found == id, "imported \(name)")
        }
        await openTask(ids[0])
        await wait("imported comment") { await !commented(ids[0], "w8kd3n").isEmpty }
    }

    private func eventsOfNewTasks() async throws {
        let (_, place) = try calendarPlace()
        let names = ["p7hx3m", "q2vd9k"]
        func mine() -> (store: EKEventStore, found: [EKEvent]) {
            let store = EKEventStore()
            let places = store.calendars(for: .event).filter { $0.calendarIdentifier == place.calendarIdentifier }
            let found = store.events(matching: store.predicateForEvents(withStart: Date(), end: daysAhead(16), calendars: places))
            return (store, found.filter { (names + ["t5nb8r"]).contains($0.title) })
        }
        func titles() -> [String] { mine().found.compactMap(\.title).sorted() }
        func removeMine() throws {
            let old = mine()
            for event in old.found { try old.store.remove(event, span: .thisEvent, commit: true) }
        }
        try removeMine()
        let space = try await workspaceShown("h3qd7m")
        await linkedByClosingTheSettings("calendar", place.calendarIdentifier, space)
        var ids: [String] = []
        for name in names { ids.append(await writtenInTheList(name)) }
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd"
        let day = format.string(from: daysAhead(2))
        for id in ids {
            _ = try await act("date", ["id": id, "field": "due", "value": "\(day) 15:00"])
            _ = try await act("date", ["id": id, "field": "start", "value": "\(day) 14:00"])
        }
        try await m.load()
        await wait("events of the new tasks", 20) { titles() == names }
        let other = mine()
        guard let event = other.found.first(where: { $0.title == "q2vd9k" }) else { throw Failure("event to rename") }
        event.title = "t5nb8r"
        try other.store.save(event, span: .thisEvent, commit: true)
        await wait("task renamed with its event", 20) { await idOf("t5nb8r") == ids[1] }
        let kept = await idOf("p7hx3m")
        check(kept == ids[0] && titles() == ["p7hx3m", "t5nb8r"], "one event for each task")
        try removeMine()
    }

    private func emptyReminders() async throws -> String {
        guard EKEventStore.authorizationStatus(for: .reminder).rawValue == 3 else { throw Failure("access to the reminders") }
        let old = await reminderItems()
        for item in old.found { try old.store.remove(item, commit: true) }
        return try ownPlace(.reminder, old.store).calendarIdentifier
    }

    private func linkRows() async throws {
        let space = try await workspaceShown("h3qd7m")
        let calendar = try calendarPlace().place.calendarIdentifier
        let list = try await emptyReminders()
        for (tag, place) in [("calendar", calendar), ("reminders", list)] {
            m.prefs.set(try JSONEncoder().encode([CalendarPair(calendar: place, spaces: [], into: space)]), forKey: "agenda.\(key).\(tag)")
            m.settings("Sync")
            let remove = "\(tag)-remove:" + place
            await seek(remove)
            await settle(0.9)
            let store = EKEventStore()
            let account = withExtendedLifetime(store) { store.calendar(withIdentifier: place)?.source?.title ?? "" }
            let whole = account.uppercased().replacingOccurrences(of: " ", with: "")
            let lines = try linesBeside(remove)
            check(!whole.isEmpty && lines.contains { $0.contains(whole) }, "account of the \(tag) link on one line: wanted \(whole), read \(lines)")
            await tap(remove)
            await tap("confirm")
            await wait("\(tag) link let go") { button("\(tag)-start") != nil }
            m.layers.clear()
        }
    }

    private func linesBeside(_ tag: String) throws -> [String] {
        guard let mark = button(tag) else { throw Failure("row of \(tag)") }
        let at = mark.convert(mark.bounds, to: window)
        let picture = shot()
        let row = CGRect(x: 0, y: at.minY * picture.scale, width: window.bounds.width * picture.scale, height: at.height * picture.scale)
        guard let image = picture.cgImage?.cropping(to: row) else { throw Failure("picture to read") }
        say("Row \(tag) at \(at), \(image.width)x\(image.height) of \(picture.size), \(touches(tag).count) touches, reachable \(reachable(mark))")
        save(UIImage(cgImage: image), "row-\(tag.prefix { $0 != ":" })")
        let margin = image.height
        let size = CGSize(width: image.width + 2 * margin, height: image.height + 2 * margin)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let padded = UIGraphicsImageRenderer(size: size, format: format).image { context in
            UIColor.white.setFill()
            context.fill(CGRect(origin: .zero, size: size))
            UIImage(cgImage: image).draw(at: CGPoint(x: margin, y: margin))
        }
        guard let spaced = padded.cgImage else { throw Failure("picture to read") }
        let request = VNRecognizeTextRequest()
        try VNImageRequestHandler(cgImage: spaced).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string.uppercased().replacingOccurrences(of: " ", with: "") }
    }

    private func remindersRenamed() async throws {
        let place = try await emptyReminders()
        let space = try await workspaceShown("h3qd7m")
        await linkedByClosingTheSettings("reminders", place, space)
        let ids = [await writtenInTheList("r4mz7q"), await writtenInTheList("w8kd3n")]
        await wait("reminders of the new tasks", 20) {
            let found = await reminderItems().found.compactMap(\.title).sorted()
            return found == ["r4mz7q", "w8kd3n"]
        }
        await renamedInTheList(ids[0], "j2vc9t")
        await wait("renamed reminder", 20) {
            let found = await reminderItems().found.compactMap(\.title).sorted()
            return found == ["j2vc9t", "w8kd3n"]
        }
        let there = await reminderItems()
        guard let item = there.found.first(where: { $0.title == "j2vc9t" }) else { throw Failure("reminder to rename") }
        item.title = "r4mz7q"
        try there.store.save(item, commit: true)
        await wait("task renamed with its reminder", 20) { await idOf("r4mz7q") == ids[0] }
        m.settings("Sync")
        await seek("reminders-sync")
        await capture("reminders")
        await tap("reminders-remove:" + place)
        await tap("confirm")
        await wait("list let go") { button("reminders-sync") == nil && button("reminders-start") != nil }
        let left = await reminderItems()
        check(left.found.compactMap(\.title).sorted() == ["r4mz7q", "w8kd3n"], "reminders stay")
        let tasks = try await calendarTasks(["r4mz7q", "w8kd3n"])
        check(tasks.count == 2, "tasks stay")
        for one in left.found { try left.store.remove(one, commit: true) }
    }

    private func remindersOnReturn() async throws {
        let place = try await emptyReminders()
        let space = try await workspaceShown("h3qd7m")
        await linkedByClosingTheSettings("reminders", place, space)
        let id = await writtenInTheList("t3vk8m")
        await wait("reminder of a new task", 20) { await reminder("t3vk8m") != nil }
        try await away { now, _ in
            now(300)
            m.lockIfIdle()
            let store = EKEventStore()
            let made = EKReminder(eventStore: store)
            made.calendar = store.calendars(for: .reminder).first { $0.calendarIdentifier == place }
            made.title = "g5nw2c"
            try store.save(made, commit: true)
            let there = await reminderItems()
            guard let item = there.found.first(where: { $0.title == "t3vk8m" }) else { throw Failure("reminder to complete") }
            item.isCompleted = true
            try there.store.save(item, commit: true)
            await pause(2)
            m.resumed()
            await wait("task completed while away", 20) { await statusOf(id) == "completed" && !m.locked }
        }
        let taken = await idOf("g5nw2c")
        check(taken.isEmpty, "no task of a reminder made while away")
        let left = await reminderItems()
        for one in left.found { try left.store.remove(one, commit: true) }
    }

    private func feels(_ what: String, most: Int? = nil, _ work: () async throws -> Void) async rethrows {
        Drawn.counts = [:]
        try await work()
        let drawn = Drawn.counts.values.reduce(0, +)
        say("Feel \(what): \(drawn) parts drawn")
        if let most { check(drawn <= most, "\(what): \(drawn) parts drawn, limit \(most)") }
    }

    private func pull(_ way: Way, _ far: CGFloat, speed: CGFloat = 0, edge: Bool = false, held: (() async throws -> Void)? = nil) async throws {
        if way != .down { await rest() }
        let views = window.gestureRecognizers?.compactMap { ($0 as? UIPanGestureRecognizer)?.delegate as? PullView } ?? []
        guard let pull = views.last(where: { $0.pull?.down == (way == .down) })?.pull else { throw Failure("pull \(way)") }
        guard await wait("page to pull \(way)", 10, { pull.ready(way, edge) }) else { throw Failure("nothing to pull \(way)") }
        pull.start(way, edge)
        for step in 1...5 {
            pull.drag(far * CGFloat(step) / 5)
            try await Task.sleep(nanoseconds: 16_000_000)
        }
        try await held?()
        pull.release(far, speed)
        try await Task.sleep(nanoseconds: 260_000_000)
        if way != .down { await rest() }
    }

    private var glassy: CGPoint {
        guard let view = button("app-menu") else { return .zero }
        let area = view.convert(view.bounds, to: window)
        return CGPoint(x: area.midX, y: area.maxY + 5)
    }

    private func starred() async {
        guard let chief = m.shell.rows("bots").first(where: { $0.flag("main") })?.selfID else { return flaw("main bot") }
        m.window.go(Place("bot", chief))
        await wait("bot page") { m.window.place == Place("bot", chief) }
        await tap("新しいチャット")
        await seek("bot-face")
        await wait("whole star of the main bot") {
            guard let face = button("bot-face") else { return false }
            let at = face.convert(face.bounds, to: window)
            return stride(from: 0.7, through: 0.95, by: 0.03).contains { part in
                let ink = colour(CGPoint(x: at.maxX + at.width * 0.02, y: at.minY + at.height * part))
                return ink.count == 3 && ink[0] > 200 && ink[2] < 110
            }
        }
        await capture("main-bot")
    }

    private func lock() async throws {
        m.window.go(Place("list", space))
        await tap("task:" + task)
        await enter("composer", "k92cvb")
        let (shut, open) = (try await issue(false), try await issue(true))
        let idle = try await m.send(native("mcp", ["command": "status"]))
        let server = try await m.send(native("mcp", ["command": "start", "port": 39217, "epoch": idle["epoch"]])).text("url")
        m.verified(true)
        try await act("app_icon", ["icon": "squirrel", "color": nil])
        try await m.load()
        let greeting = m.greeting
        m.lock()
        m.lock()
        check(m.greeting == greeting + 1, "one greeting for each lock")
        await wait("locked") { m.locked && m.layers.stack.isEmpty && shows("unlock") }
        await wait("lock screen in the middle") { middled() }
        check(marks("app-mark-icon").isEmpty, "icon of the app on the lock screen")
        await bobbing()
        await wait("content gone behind the lock", 2) { button("メニュー") == nil && button("detail-close") == nil && field("composer") == nil }
        check(m.shell.isEmpty && m.base["mainBot"] == nil && m.base.obj("jobs")["waiting"] == nil && !m.base.rows("services").isEmpty && m.minds.isEmpty, "names forgotten behind the lock")
        check(!m.talks.values.contains { !$0.held && $0.thread == nil && $0.editing == nil && $0.routine.isEmpty && $0.later.isEmpty && !$0.history.isEmpty }, "still chats forgotten behind the lock")
        check(Mobile().locked, "lock of the next start")
        await capture("lock")
        check(await !answers(server, shut), "key kept out while locked")
        check(await answers(server, open), "key allowed while locked")
        let film = Film { [self] in [button("unlock") == nil ? 0 : 1, button("メニュー") == nil ? 0 : 1] }
        m.verified()
        await wait("unlocked") { !m.locked && m.window.task == task && typed("composer") == "k92cvb" && !m.shell.isEmpty && m.base["mainBot"] != nil }
        await wait("lock faded away") { button("unlock") == nil }
        film.stop()
        check(film.frames.contains([1, 1]), "lock fades over the screen behind it")
        m.verified(false)
        check(!m.lockEnabled, "lock turned off")
        check(await answers(server, shut), "key after the lock")
        try await act("app_icon", ["icon": nil, "color": nil])
        try await m.load()
        Rust.stopHttp()
        for key in [shut, open] { _ = try await m.send(native("access", ["command": "revoke", "id": key.selfID])) }
        await enter("composer", "")
        await tap("detail-close")
    }

    private func marks(_ tag: String) -> [UIView] { views(window).filter { $0.accessibilityIdentifier == tag } }

    private func bobbing() async {
        var seen: [CGFloat] = []
        await wait("face of the lock bobbing", 3) {
            if let face = marks("lock-bot").last { seen.append(face.convert(face.bounds, to: window).midY) }
            return (seen.max() ?? 0) - (seen.min() ?? 0) > 18
        }
        check(marks("lock-bot").last?.bounds.size == CGSize(width: 102, height: 102), "size of the face on the lock screen")
        check(marks("lock-shadow").last?.bounds.size == CGSize(width: 58, height: 6), "size of the shadow on the lock screen")
    }

    private func middled() -> Bool {
        guard let mark = marks("app-mark-box").last, let last = button("profile") ?? button("unlock") else { return false }
        let (top, bottom) = (mark.convert(mark.bounds, to: window).minY, last.convert(last.bounds, to: window).maxY)
        return abs((top + bottom) / 2 - window.bounds.midY) < 4
    }

    private func form() async throws {
        m.verified(true)
        m.spaceSettings(space)
        await enter("説明の雛形", first)
        m.lock()
        await wait("form behind the lock") { m.locked && shows("unlock") && !shows("保存") }
        await capture("lock-mark")
        m.verified()
        await wait("form after the lock") { !m.locked && typed("説明の雛形") == first }
        await rest()
        m.verified(false)
    }

    private func bare() async throws {
        let before = try m.connections.read(key)
        guard let service = m.services().first(where: { $0.selfID == "openai" }) else { throw Failure("service") }
        var config = Connection.make(service)
        (config.model, config.token) = ("z8c5rt", "z42jq6")
        m.wanted = service.selfID
        m.keep(service, config)
        m.settings("Ai")
        await tap("key-delete")
        await wait("deleted key") { (try? m.connections.read(key))?.token == "" }
        check(try m.connections.read(key)?.model == "z8c5rt", "model kept without its key")
        await rest()
        try m.stand(before)
    }

    private func issue(_ held: Bool) async throws -> Record {
        let made = try await m.send(native("access", ["command": "issue"]))
        let id = made.text("made")
        _ = try await m.send(native("access", ["command": "while_locked", "id": id, "values": ["value": String(held)]]))
        return ["id": id, "secret": made.text("secret")]
    }

    private func answers(_ place: String, _ key: Record) async -> Bool {
        guard let url = URL(string: place), let host = url.host, let port = url.port else { return false }
        let body = #"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_tasks","arguments":{}}}"#
        let head = [
            "POST \(url.path) HTTP/1.1", "Host: \(host):\(port)", "Authorization: Bearer \(key.text("secret"))", "Content-Type: application/json",
            "Accept: application/json, text/event-stream", "Content-Length: \(body.utf8.count)", "Connection: close",
        ].joined(separator: "\r\n")
        let sent = Array((head + "\r\n\r\n" + body).utf8)
        return await Task.detached {
            var input: InputStream?
            var output: OutputStream?
            Stream.getStreamsToHost(withName: host, port: port, inputStream: &input, outputStream: &output)
            guard let input, let output else { return false }
            input.open()
            output.open()
            defer {
                input.close()
                output.close()
            }
            _ = output.write(sent, maxLength: sent.count)
            var reply = Data()
            var part = [UInt8](repeating: 0, count: 65536)
            while true {
                let count = input.read(&part, maxLength: part.count)
                if count <= 0 { break }
                reply.append(contentsOf: part[..<count])
            }
            return String(decoding: reply, as: UTF8.self).contains("\"isError\":false")
        }.value
    }

    private func profiles() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("em4sq9.zip")
        _ = try await m.send(native("export", ["path": file.path]))
        m.dock = [.more, .bot("r5mt28"), .tasks, .bot("k92cvb")]
        try await m.change("em4sq9", "r5mt28")
        check(m.dock == Mobile.usual([]), "usual stops in another profile")
        check(m.shell.rows("workspaces").isEmpty && Look.data.text("theme") == "system", "empty profile")
        m.importProfile(file)
        await wait("imported profile", 30) { m.profiles[m.profile] == "em4sq9" && m.shell.rows("workspaces").first?.text("name") == "m5zx82" }
        await tap("プロファイル")
        await tap("profile:" + key)
        await wait("first profile", 30) { m.profile == key && m.shell.rows("workspaces").first?.selfID == space && Look.data.text("theme") == "light" }
        check(m.dock == [.more, .bot("r5mt28"), .tasks, .bot("k92cvb")], "stops of the first profile in order")
        m.dock = Mobile.usual([])
        try FileManager.default.removeItem(at: file)
    }

    private func faults() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("q7xk2mvp")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let about = """
        id = "q7xk2mvp"
        name = "t4hz9w"
        version = "1.0.0"
        api = 1
        description = "\(second)"
        permissions = ["read"]
        [[fields]]
        id = "x9d3"
        title = "k7vq2m"
        [[columns]]
        id = "p4yn"
        title = "w8dk3r"
        """
        try about.write(to: folder.appendingPathComponent("plugin.toml"), atomically: true, encoding: .utf8)
        try Data(base64Encoded: "AGFzbQEAAAABBQFgAAF/AwIBAAcSAgZjb2x1bW4AAAVmaWVsZAAACgUBAwAACw==")?.write(to: folder.appendingPathComponent("plugin.wasm"))
        let kept = try await m.send(native("plugin", ["command": "install", "values": ["path": folder.path]]))
        guard let made = kept.rows("packages").first(where: { $0.text("name") == "t4hz9w" })?.selfID else { throw Failure("broken plugin") }
        _ = try await m.send(native("plugin", ["command": "enable", "values": ["id": made]]))
        try await m.load()
        m.window.go(Place("list", space))
        await seek("task:" + task)
        await capture("fault-list")
        await tapTitle(task)
        await seek("detail-close")
        await tap("detail-close")
        _ = try await m.send(native("plugin", ["command": "disable", "values": ["id": made]]))
        try await m.load()
    }
}

private final class Refusal: NSObject, UITextFieldDelegate {
    var open = false

    func textFieldShouldBeginEditing(_ field: UITextField) -> Bool { open }
}

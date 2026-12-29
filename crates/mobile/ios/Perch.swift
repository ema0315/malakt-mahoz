import SwiftUI
import UIKit

struct Held: Equatable {
    let row: Int
    let below: CGFloat
}

enum Glide {
    static func next(from now: CGFloat, to end: CGFloat, after passed: CFTimeInterval) -> CGFloat {
        let gap = end - now
        guard abs(gap) > 0.5 else { return abs(gap) < 0.01 ? now : end }
        let step = max(abs(gap) * (1 - exp(-min(passed, 0.034) * 16)), 0.5)
        return now + (gap < 0 ? -1 : 1) * min(step, abs(gap))
    }

    static func snapped(from last: CGFloat, to now: CGFloat, top: CGFloat) -> Bool { last - now > 40 && now - top < 1 }

    static func clamped(from last: CGFloat, to now: CGFloat, end: CGFloat, room: CGFloat) -> Bool {
        now < last - 0.5 && last - now < room / 2 && abs(now - end) < 1
    }
}

enum Stick {
    static func lift(top: CGFloat, height: CGFloat, head: CGFloat, gap: CGFloat) -> CGFloat {
        min(max(0, gap - top), max(0, height - head))
    }
}

@MainActor final class Perch: NSObject, ObservableObject {
    @Published private(set) var away = false
    private(set) var held: Held?
    private var rows: [Int: Anchor] = [:]
    var redraw: (() -> Void)?
    private var looking: Task<Void, Never>?
    private var tries = 0
    private weak var page: UIScrollView?
    private var watch: NSKeyValueObservation?
    private var sizes: NSKeyValueObservation?
    private var pinned = false
    private var snapped = false
    private var fell = Date.distantPast
    private var stood: CGFloat = 0
    private var rest: Task<Void, Never>?
    private(set) var lifts = 0
    private var climbs = 0
    private(set) var touches = 0
    private var link: CADisplayLink?
    private var ticked: CFTimeInterval = 0
    private var calm: CFTimeInterval = 0
    private var moving = false
    private var fromEnd = false
    private var returning = false
    private var waited: CFTimeInterval = 0
    private var released = Date.distantPast
    private var lifted = Date.distantPast
    private var last = CGPoint.zero
    private var high: CGFloat = 0
    private var chat = ""
    private var key = ""
    private var prefs: UserDefaults?

    func open(_ chat: String, _ key: String, _ prefs: UserDefaults) -> Bool {
        guard chat != self.chat else { return false }
        rest?.cancel()
        self.chat = chat
        self.key = key
        self.prefs = prefs
        let kept = (prefs.string(forKey: key) ?? "").split(separator: ".").compactMap { Int($0) }
        held = kept.count == 2 ? Held(row: kept[0], below: CGFloat(kept[1])) : nil
        return true
    }

    func end() { held = nil }

    func pin(_ on: Bool) { pinned = on }

    func raise(_ by: CGFloat) {
        guard let page else { return }
        lifts += 1
        pinned = false
        snapped = false
        halt()
        put(page, max(-page.adjustedContentInset.top, page.contentOffset.y - by))
    }

    var holding: Bool { pinned && held == nil }

    var unmoved: Bool { page.map { $0.contentOffset.y <= 1 - $0.adjustedContentInset.top } ?? false }

    func recheck() { if away { moved() } }

    func leave() {
        chat = ""
        key = ""
        held = nil
        pinned = false
        if away { away = false }
    }

    func anchor(_ at: Int) -> Anchor {
        if let kept = rows[at] { return kept }
        let made = Anchor()
        rows[at] = made
        return made
    }

    func find(_ view: UIView) {
        var above = view.superview
        while let now = above, !(now is UIScrollView) { above = now.superview }
        guard let found = above as? UIScrollView, found !== page else { return }
        halt()
        snapped = false
        page?.panGestureRecognizer.removeTarget(self, action: #selector(dragged))
        page = found
        found.panGestureRecognizer.addTarget(self, action: #selector(dragged))
        last = found.contentOffset
        high = found.contentSize.height
        watch = found.observe(\.contentOffset) { [weak self] _, _ in
            MainActor.assumeIsolated {
                self?.followed()
                self?.moved()
                self?.look()
            }
        }
        sizes = found.observe(\.contentSize) { [weak self] _, _ in
            MainActor.assumeIsolated {
                self?.returnToEnd()
                self?.resized()
                self?.look()
            }
        }
    }

    private func top(_ page: UIScrollView) -> CGFloat {
        page.convert(page.bounds, to: nil).minY + page.adjustedContentInset.top
    }

    private func onPage(_ at: Int) -> CGRect? {
        guard let view = rows[at]?.view, view.window != nil else { return nil }
        return view.convert(view.bounds, to: nil)
    }

    func sees(_ at: Int) -> Bool { onPage(at) != nil }

    func place(_ kept: Held) {
        guard let page, let rect = onPage(kept.row) else { return }
        let move = rect.minY + kept.below - top(page)
        if abs(move) > 0.5 { page.contentOffset.y += move }
    }

    private func left(_ page: UIScrollView) -> CGFloat {
        page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height - page.contentOffset.y
    }

    private func resized() {
        guard holding, let page, !page.isTracking, left(page) > s(6) else { return }
        if link == nil, left(page) > page.bounds.height {
            DispatchQueue.main.async { [weak self] in
                guard let self, self.holding, self.link == nil, let page = self.page, !page.isTracking, self.left(page) > page.bounds.height else { return }
                self.put(page, self.end(page))
            }
        }
        moved()
    }

    private func returnToEnd() {
        guard pinned, snapped, held == nil, Date().timeIntervalSince(fell) < 0.3, let page, !page.isTracking else { return }
        let goal = min(stood, end(page))
        if page.contentOffset.y < goal - 0.5 { put(page, goal) }
        if link == nil { glide() }
    }

    private func followed() {
        guard let page else { return }
        let before = last.y
        if !moving, Glide.snapped(from: before, to: page.contentOffset.y, top: -page.adjustedContentInset.top) {
            snapped = true
            fell = Date()
            stood = before
            last = page.contentOffset
            high = page.contentSize.height
            return returnToEnd()
        }
        if link != nil, !moving, !page.isTracking, Glide.clamped(from: before, to: page.contentOffset.y, end: end(page), room: page.bounds.height) {
            return put(page, before)
        }
        if !moving, page.contentSize.height == high, page.contentOffset.y < before - 1, left(page) > s(6) {
            climbs = Date().timeIntervalSince(lifted) < 0.1 ? climbs + 1 : 1
            lifted = Date()
            if climbs > 2 {
                lifts += 1
                snapped = false
                if left(page) > rem(8) { pinned = false }
                halt()
            }
        }
        last = page.contentOffset
        high = page.contentSize.height
    }

    var gliding: Bool { link != nil && !returning }

    var atEnd: Bool { within(s(6)) }

    func within(_ slack: CGFloat) -> Bool { page.map { left($0) <= slack } ?? false }

    var strayed: Bool { page.map { left($0) <= rem(8) && Date().timeIntervalSince(lifted) > 0.25 } ?? false }

    var pulled: Bool {
        guard let page, fromEnd else { return false }
        return page.isTracking || page.isDecelerating || Date().timeIntervalSince(released) < 0.3
    }

    @discardableResult func glide(afterFinger: Bool = false) -> Bool {
        guard let page, page.window != nil, abs(end(page) - page.contentOffset.y) <= page.bounds.height else {
            halt()
            return false
        }
        calm = 0
        returning = afterFinger
        waited = 0
        guard link == nil else { return true }
        ticked = 0
        let made = CADisplayLink(target: self, selector: #selector(tick))
        made.add(to: .main, forMode: .common)
        link = made
        return true
    }

    func halt() {
        link?.invalidate()
        link = nil
    }

    private func blankBelow(_ page: UIScrollView) -> Bool {
        page.contentOffset.y <= 1 - page.adjustedContentInset.top && left(page) <= s(5) + 1
    }

    private func end(_ page: UIScrollView) -> CGFloat {
        max(-page.adjustedContentInset.top, page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height)
    }

    private func put(_ page: UIScrollView, _ y: CGFloat) {
        moving = true
        page.setContentOffset(CGPoint(x: page.contentOffset.x, y: y), animated: false)
        moving = false
    }

    @objc private func dragged(_ pan: UIPanGestureRecognizer) {
        guard let page else { return }
        switch pan.state {
        case .began:
            touches += 1
            lifts += 1
            pinned = false
            snapped = false
            fromEnd = gliding || left(page) <= s(6)
            halt()
        case .ended, .cancelled, .failed: released = Date()
        default: break
        }
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard let page, page.window != nil else { return halt() }
        let passed = ticked == 0 ? link.duration : link.timestamp - ticked
        ticked = link.timestamp
        guard !page.isTracking else { return }
        if returning {
            waited += passed
            guard waited > 0.05 else { return }
            returning = false
            guard left(page) <= s(6) else { return halt() }
        }
        let now = page.contentOffset.y
        let next = blankBelow(page) ? now : Look.still ? end(page) : Glide.next(from: now, to: end(page), after: passed)
        if next != now || page.isDecelerating {
            calm = 0
            put(page, next)
        } else {
            calm += passed
            if calm > 0.6 { halt() }
        }
    }

    private var blank: Bool {
        guard let page, page.window != nil, !rows.isEmpty else { return false }
        let seen = page.bounds.inset(by: page.adjustedContentInset)
        return seen.height > 0 && !rows.values.contains { kept in
            guard let view = kept.view, view.window != nil else { return false }
            return view.convert(view.bounds, to: page).intersects(seen)
        }
    }

    private func look() {
        guard looking == nil else { return }
        looking = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 500_000_000)
            self?.looking = nil
            self?.recover()
        }
    }

    private func recover() {
        guard let page, blank else {
            tries = 0
            return
        }
        guard !page.isTracking, !page.isDecelerating else { return look() }
        guard tries < 3 else { return }
        tries += 1
        halt()
        let now = page.contentOffset.y
        if now > end(page) + 1 {
            put(page, end(page))
        } else if tries == 1 {
            put(page, now - 1)
            DispatchQueue.main.async { [weak self] in self?.put(page, now) }
        } else {
            redraw?()
        }
        look()
    }

    private func moved() {
        rest?.cancel()
        rest = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            guard !Task.isCancelled else { return }
            self?.rested()
        }
    }

    private func rested() {
        guard let page, page.window != nil, !key.isEmpty else { return }
        let next = left(page) > s(6)
        if next, holding {
            if !glide() { put(page, end(page)) }
            return
        }
        snapped = false
        if away != next { away = next }
        guard next else {
            held = nil
            prefs?.removeObject(forKey: key)
            return
        }
        let edge = top(page)
        let seen = rows.keys.filter { $0 >= 0 }.sorted().first { (onPage($0)?.maxY ?? 0) > edge }
        guard let seen, let rect = onPage(seen) else { return }
        prefs?.set("\(seen).\(Int(max(0, edge - rect.minY)))", forKey: key)
    }
}

struct PerchRow: View {
    let spot: Perch
    let at: Int

    var body: some View { Pin(anchor: spot.anchor(at)) }
}

struct PerchFinder: UIViewRepresentable {
    let spot: Perch

    func makeUIView(context: Context) -> UIView { Finder(spot) }
    func updateUIView(_ view: UIView, context: Context) {}

    private final class Finder: UIView {
        private let spot: Perch

        init(_ spot: Perch) {
            self.spot = spot
            super.init(frame: .zero)
            isUserInteractionEnabled = false
        }

        required init?(coder: NSCoder) { nil }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { spot.find(self) }
        }
    }
}

import SwiftUI
import UIKit

enum Leap {
    static let near: CGFloat = 8
    static let around = 6

    static func far(_ places: [CGFloat]) -> CGFloat {
        let steps = zip(places, places.dropFirst()).map { abs($1 - $0) }
        return steps.indices.reduce(0) { most, at in
            let beside = steps[max(0, at - around)...min(steps.count - 1, at + around)].reduce(0, +)
            return steps[at] > near && steps[at] >= beside * 0.8 ? max(most, steps[at]) : most
        }
    }

    static func far(_ frames: [CGRect]) -> CGFloat {
        [frames.map(\.minX), frames.map(\.minY), frames.map(\.maxX), frames.map(\.maxY)].map { far($0) }.max() ?? 0
    }
}

@MainActor final class Stutter: NSObject {
    static let slow = 0.05
    private static let filmed = 45
    private struct Track {
        let tag: String
        let view: UIView
        var frames: [CGRect]
        var seen: Int
    }

    private let window: UIWindow
    private let place: () -> String
    private let tell: (String) -> Void
    private var link: CADisplayLink?
    private var name = ""
    private var at = ""
    private var last: CFTimeInterval = 0
    private var own: CFTimeInterval = 0
    private var deep = 0
    private var worst: CFTimeInterval = 0
    private var stops = 0
    private var turn = 0
    private var tracks: [ObjectIdentifier: Track] = [:]
    private var leaps: [String: CGFloat] = [:]
    private var endless = false
    private var skips = 0
    private var leaping = false
    private static let whole = ["tap 縮小", "tap 拡大", "tap theme:", "tap layout:", "tap choice:density:", "tap page-nav:"]

    init(_ window: UIWindow, place: @escaping () -> String, tell: @escaping (String) -> Void) {
        self.window = window
        self.place = place
        self.tell = tell
    }

    func begin(_ next: String, endless: Bool = false) {
        finish()
        self.endless = endless
        leaping = !Self.whole.contains { next.hasPrefix($0) }
        name = next
        at = place()
        (worst, stops, turn, own, last) = (0, 0, 0, 0, CACurrentMediaTime())
        if skips == 0 { sample() }
        let made = CADisplayLink(target: self, selector: #selector(tick))
        made.add(to: .main, forMode: .common)
        link = made
    }

    func finish() {
        guard link != nil else { return }
        link?.invalidate()
        link = nil
        report()
        tracks = [:]
    }

    func aside<Value>(_ work: () -> Value) -> Value {
        guard deep == 0 else { return work() }
        deep += 1
        let from = CACurrentMediaTime()
        defer {
            own += CACurrentMediaTime() - from
            deep -= 1
        }
        return work()
    }

    func moved() {
        settleTracks()
        tracks = [:]
        skips = 2
    }

    private func report() {
        settleTracks()
        let after = place()
        let whole = at == after ? at : "\(at) to \(after)"
        if worst >= Self.slow { tell(String(format: "Hitch %.0f ms %@ | %@ | %d stops", worst * 1000, whole, name, stops)) }
        if leaping, let most = leaps.max(by: { $0.value < $1.value }) {
            tell(String(format: "Jump %.0f pt %@ | %@ | %d parts, %@", most.value, whole, name, leaps.count, most.key))
        }
        leaps = [:]
    }

    private func settleTracks() {
        for track in tracks.values {
            let far = Leap.far(track.frames)
            if far > 0 { leaps[track.tag] = max(leaps[track.tag] ?? 0, far) }
        }
    }

    @objc private func tick() {
        let gap = CACurrentMediaTime() - last - own
        if gap >= Self.slow { stops += 1 }
        worst = max(worst, gap)
        turn += 1
        if skips > 0 { skips -= 1 } else if turn <= Self.filmed, !endless { sample() }
        if endless, turn % 60 == 0 {
            report()
            at = place()
            (worst, stops) = (0, 0)
        }
        own = 0
        last = CACurrentMediaTime()
    }

    private func sample() {
        let ground = window.layer.presentation() ?? window.layer
        func add(_ view: UIView) {
            if view.isHidden || view.alpha < 0.01 { return }
            if view is TouchView, let tag = view.accessibilityIdentifier, !tag.isEmpty, tag != "scrim" {
                let layer = view.layer.presentation() ?? view.layer
                let frame = layer.convert(layer.bounds, to: ground)
                let id = ObjectIdentifier(view)
                if frame.width > 0, frame.intersects(window.bounds) {
                    if tracks[id]?.seen == turn - 1 {
                        tracks[id]?.frames.append(frame)
                        tracks[id]?.seen = turn
                    } else if tracks[id] == nil { tracks[id] = Track(tag: tag, view: view, frames: [frame], seen: turn) }
                }
            }
            for part in view.subviews { add(part) }
        }
        add(window)
    }
}

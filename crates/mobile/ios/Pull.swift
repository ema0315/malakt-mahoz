import SwiftUI
import UIKit
import WebKit

enum Way { case right, left, down }

enum Fling {
    static let far: CGFloat = 80
    static let fast: CGFloat = 500

    static func opens(_ far: CGFloat, _ speed: CGFloat) -> Bool {
        guard far > 0 else { return false }
        return speed > fast || (far > Fling.far && speed > -fast)
    }
}

struct Pull: UIViewRepresentable {
    var down = false
    var narrow = false
    let ready: (Way, Bool) -> Bool
    let start: (Way, Bool) -> Void
    let drag: (CGFloat) -> Void
    let release: (CGFloat, CGFloat) -> Void

    func makeUIView(context: Context) -> PullView { PullView() }

    func updateUIView(_ view: PullView, context: Context) { view.pull = self }
}

final class PullView: UIView, UIGestureRecognizerDelegate {
    static let rim: CGFloat = 28
    var pull: Pull?
    private(set) var pan: UIPanGestureRecognizer?
    private var edge = false
    private var scrolls: [UIScrollView] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
    }

    required init?(coder: NSCoder) { nil }

    override func willMove(toWindow next: UIWindow?) {
        super.willMove(toWindow: next)
        if let pan { pan.view?.removeGestureRecognizer(pan) }
        pan = nil
        guard let next else { return }
        let made = UIPanGestureRecognizer(target: self, action: #selector(moved))
        made.maximumNumberOfTouches = 1
        made.delegate = self
        next.addGestureRecognizer(made)
        pan = made
    }

    private func far(_ pan: UIPanGestureRecognizer) -> CGPoint { pan.translation(in: pan.view) }

    @objc private func moved(_ pan: UIPanGestureRecognizer) {
        guard let pull else { return }
        let speed = pan.velocity(in: pan.view)
        let (gone, rate) = pull.down ? (far(pan).y, speed.y) : (far(pan).x, speed.x)
        switch pan.state {
        case .began:
            pull.start(way(speed), edge)
            pull.drag(gone)
        case .changed: pull.drag(gone)
        case .ended: pull.release(gone, rate)
        case .cancelled, .failed: pull.release(0, 0)
        default: break
        }
    }

    private func way(_ speed: CGPoint) -> Way { pull?.down == true ? .down : speed.x > 0 ? .right : .left }

    override func gestureRecognizerShouldBegin(_ first: UIGestureRecognizer) -> Bool {
        guard let pan, first === pan, let pull else { return false }
        let speed = pan.velocity(in: pan.view)
        if pull.down {
            guard speed.y > 0, speed.y > abs(speed.x) * 1.2 else { return false }
            guard scrolls.allSatisfy({ $0.contentOffset.y <= 1 - $0.adjustedContentInset.top }) else { return false }
        } else if abs(speed.x) <= abs(speed.y) * 1.2 { return false }
        return pull.ready(way(speed), edge)
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard let pull, let window else { return false }
        let point = touch.location(in: self)
        guard point.y >= 0, point.y <= bounds.height, !(pull.down || pull.narrow) || (point.x >= 0 && point.x <= bounds.width) else { return false }
        let across = touch.location(in: window).x
        edge = across < PullView.rim || across > window.bounds.width - PullView.rim
        scrolls = []
        let writing = UIResponder.writing
        var view = touch.view
        while let current = view {
            if current is UIControl || current is GripView || current is UITabBar { return false }
            if let writing, current === writing { return false }
            if (current as? FocusArea)?.offering == true { return false }
            if current is WKWebView, pull.down || !edge { return false }
            if let scroll = current as? UIScrollView {
                if pull.down {
                    if writing != nil && !Presses.away { return false }
                    scrolls.append(scroll)
                } else if !edge, scroll.contentSize.width > scroll.bounds.width + 1 { return false }
            }
            view = current.superview
        }
        return true
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        (other.view as? UIScrollView)?.panGestureRecognizer === other
    }
}

extension UIResponder {
    private static weak var found: UIResponder?

    static var writing: UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.report), to: nil, from: nil, for: nil)
        return found is UITextInput ? found : nil
    }

    @objc private func report() { UIResponder.found = self }
}

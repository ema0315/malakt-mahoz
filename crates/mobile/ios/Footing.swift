import SwiftUI
import UIKit

@MainActor final class Footing: NSObject {
    static let shared = Footing()

    weak var stage: UIViewController?
    private(set) var top: CGFloat?
    private(set) var lift: CGFloat = 0
    private var floor: CGFloat?
    private var held = false
    private var next: Task<Void, Never>?

    static func lifted(_ lift: CGFloat, floor: CGFloat, top: CGFloat) -> CGFloat {
        let hidden = floor - top
        return abs(hidden) > (lift > 0 ? 1 : 40) ? max(0, lift + hidden) : lift
    }

    private override init() {
        super.init()
        let center = NotificationCenter.default
        for name in [
            UIResponder.keyboardWillShowNotification, UIResponder.keyboardDidShowNotification,
            UIResponder.keyboardWillChangeFrameNotification, UIResponder.keyboardDidChangeFrameNotification,
        ] { center.addObserver(self, selector: #selector(moved), name: name, object: nil) }
        center.addObserver(self, selector: #selector(hidden), name: UIResponder.keyboardWillHideNotification, object: nil)
        for name in [UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification, UIApplication.didBecomeActiveNotification] {
            center.addObserver(self, selector: #selector(later), name: name, object: nil)
        }
    }

    func stand(_ next: CGFloat) {
        floor = next
        later()
    }

    func touch(_ event: UIEvent) {
        guard event.type == .touches else { return }
        let was = held
        held = event.allTouches?.contains { $0.phase != .ended && $0.phase != .cancelled } == true
        if was, !held { later() }
    }

    @objc private func moved(_ note: Notification) {
        guard !Keyboard.warming, let window = stage?.view.window, note.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool != false,
              let end = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue else { return }
        let frame = window.convert(end, from: window.screen.coordinateSpace)
        let docked = frame.height > 0 && frame.minY < window.bounds.maxY - 1 && frame.maxY >= window.bounds.maxY - 1
        top = docked ? frame.minY : nil
        if docked { later() } else { rest(note) }
    }

    @objc private func hidden(_ note: Notification) {
        top = nil
        rest(note)
    }

    private func rest(_ note: Notification) {
        next?.cancel()
        put(0, note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25)
    }

    @objc private func later() {
        next?.cancel()
        next = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            if !Task.isCancelled { self?.settle() }
        }
    }

    private func settle() {
        guard !held, !Keyboard.warming, let stage, stage.presentedViewController == nil, let floor, let top = top ?? guided else { return }
        put(Self.lifted(lift, floor: floor, top: top), 0.2)
    }

    private var guided: CGFloat? {
        guard #available(iOS 17.0, *), UIResponder.writing != nil, let window = stage?.view.window else { return nil }
        window.keyboardLayoutGuide.usesBottomSafeArea = false
        let frame = window.keyboardLayoutGuide.layoutFrame
        return frame.height > 100 && frame.maxY >= window.bounds.maxY - 1 ? frame.minY : nil
    }

    private func put(_ next: CGFloat, _ time: Double) {
        guard next != lift, let stage else { return }
        lift = next
        UIView.animate(withDuration: Look.still ? 0 : time) {
            stage.additionalSafeAreaInsets.bottom = next
            stage.view.layoutIfNeeded()
        }
    }
}

struct Floor: View {
    var body: some View {
        GeometryReader { room in
            let bottom = room.frame(in: .global).maxY
            Color.clear
                .onAppear { Footing.shared.stand(bottom) }
                .onChange(of: bottom) { Footing.shared.stand($0) }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

import UIKit
import SwiftUI

@MainActor
final class GlassNavigation: NSObject, UIGestureRecognizerDelegate {
    static let height: CGFloat = 66
    static let margin: CGFloat = 6
    static let clearance = height + 2 * margin
    weak var model: Mobile?
    private var tint: UIColor?
    private var revealing = false

    func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard let pan = gesture as? UIPanGestureRecognizer, let model else { return false }
        let v = pan.velocity(in:pan.view)
        return abs(v.x) > abs(v.y)*1.5 && (model.canSwipe(back:v.x > 0) || (v.x > 0 && model.canRevealMenu))
    }

    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        var view = touch.view
        while let current = view {
            if current === bar || current is UITextField || current is UITextView || current is UISlider { return false }
            if let scroll = current as? UIScrollView, scroll.alwaysBounceHorizontal || scroll.contentSize.width > scroll.bounds.width + 1 { return false }
            view = current.superview
        }
        return true
    }

    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        other.view is UIScrollView
    }

    @objc private func pan(_ gesture: UIPanGestureRecognizer) {
        guard let view = gesture.view else { return }
        switch gesture.state {
        case .began:
            let back = gesture.velocity(in:view).x > 0
            revealing = back && model?.canRevealMenu == true
            if !revealing { model?.beginSwipe(back:back) }
        case .changed:
            if !revealing { model?.swipe(gesture.translation(in:view).x / max(1,view.bounds.width)) }
        case .ended:
            let velocity = gesture.velocity(in:view).x
            if revealing {
                revealing = false
                if let model, model.canRevealMenu, gesture.translation(in:view).x > 62 || velocity > 570 {
                    withAnimation(.easeOut(duration:UIAccessibility.isReduceMotionEnabled ? 0.1 : 0.24)) { model.sidebar = true }
                }
            } else { model?.finishSwipe(velocity:velocity) }
        case .cancelled,.failed:
            revealing = false
            model?.finishSwipe(velocity:0,cancel:true)
        default: break
        }
    }

    func applyTint(_ color: UIColor?) {
        guard tint != color else {return}
        tint = color
        var style = add.configuration
        style?.baseBackgroundColor = color ?? UIColor(red:1, green:0.57, blue:0.24, alpha:1)
        style?.baseForegroundColor = color == nil ? UIColor(red:0.09, green:0.14, blue:0.24, alpha:1) : .white
        add.configuration = style
        if let current {
            self.current = nil
            update(current)
        }
    }

    private let send: (String) -> Void
    private let bar = UIStackView()
    private let tabs = UIStackView()
    private let add = UIButton(type: .system)
    private let selection = UIView()
    private var selected: NSLayoutConstraint?
    private var current: String?
    private let items = [
        ("tasks", "タスク", "checklist"),
        ("bots", "bot", "bubble.left.and.bubble.right"),
        ("sync", "同期", "arrow.triangle.2.circlepath"),
        ("more", "その他", "ellipsis")
    ]

    init(view: UIView, send: @escaping (String) -> Void) {
        self.send = send
        super.init()

        let pan = UIPanGestureRecognizer(target:self,action:#selector(pan(_:)))
        pan.maximumNumberOfTouches = 1
        pan.delegate = self
        view.addGestureRecognizer(pan)
        bar.accessibilityIdentifier = "bottom-navigation"
        let glass = UIVisualEffectView()
        var action = UIButton.Configuration.filled()
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) {
            glass.effect = UIGlassEffect(style: .regular)
            action = .prominentGlass()
        } else {
            glass.effect = UIBlurEffect(style: .systemMaterial)
        }
        #else
        glass.effect = UIBlurEffect(style: .systemMaterial)
        #endif
        glass.layer.cornerRadius = 33
        glass.layer.cornerCurve = .continuous
        glass.clipsToBounds = true
        glass.accessibilityTraits = .tabBar
        selection.backgroundColor = .secondarySystemFill
        selection.layer.cornerRadius = 28
        selection.layer.cornerCurve = .continuous
        selection.isUserInteractionEnabled = false
        selection.translatesAutoresizingMaskIntoConstraints = false
        glass.contentView.addSubview(selection)

        tabs.distribution = .fillEqually
        tabs.translatesAutoresizingMaskIntoConstraints = false
        for (id, title, symbol) in items {
            var style = UIButton.Configuration.plain()
            style.title = title
            style.image = UIImage(systemName: symbol)
            style.imagePlacement = .top
            style.imagePadding = 3
            style.contentInsets = .zero
            style.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 18, weight: .medium)
            style.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attributes in
                var result = attributes
                result.font = .systemFont(ofSize: 11, weight: .semibold)
                return result
            }
            let button = UIButton(type: .system)
            button.configuration = style
            button.addAction(UIAction { [weak self] _ in
                self?.send(id)
            }, for: .primaryActionTriggered)
            button.accessibilityIdentifier = id
            button.showsLargeContentViewer = true
            button.largeContentTitle = title
            button.largeContentImage = style.image
            tabs.addArrangedSubview(button)
        }
        tabs.addInteraction(UILargeContentViewerInteraction())
        glass.contentView.addSubview(tabs)

        action.image = UIImage(systemName: "plus", withConfiguration: UIImage.SymbolConfiguration(pointSize: 22, weight: .semibold))
        action.baseBackgroundColor = UIColor(red: 1, green: 0.57, blue: 0.24, alpha: 1)
        action.baseForegroundColor = UIColor(red: 0.09, green: 0.14, blue: 0.24, alpha: 1)
        action.cornerStyle = .capsule
        add.configuration = action
        add.accessibilityIdentifier = "add"
        add.addAction(UIAction { [weak self] _ in self?.send("add") }, for: .primaryActionTriggered)

        bar.isHidden = true
        bar.alignment = .center
        bar.spacing = 10
        bar.addArrangedSubview(glass)
        bar.addArrangedSubview(add)
        bar.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(bar)
        let safe = view.safeAreaLayoutGuide
        let width = bar.widthAnchor.constraint(equalTo: safe.widthAnchor, constant: -32)
        width.priority = .defaultHigh
        let addWidth = add.widthAnchor.constraint(equalToConstant: 60)
        addWidth.priority = UILayoutPriority(999)
        NSLayoutConstraint.activate([
            bar.centerXAnchor.constraint(equalTo: safe.centerXAnchor),
            bar.bottomAnchor.constraint(equalTo: safe.bottomAnchor, constant: -Self.margin),
            bar.widthAnchor.constraint(lessThanOrEqualToConstant: 460),
            width,
            glass.heightAnchor.constraint(equalToConstant: Self.height),
            addWidth,
            add.heightAnchor.constraint(equalToConstant: 60),
            tabs.leadingAnchor.constraint(equalTo: glass.contentView.leadingAnchor, constant: 5),
            tabs.trailingAnchor.constraint(equalTo: glass.contentView.trailingAnchor, constant: -5),
            tabs.topAnchor.constraint(equalTo: glass.contentView.topAnchor, constant: 5),
            tabs.bottomAnchor.constraint(equalTo: glass.contentView.bottomAnchor, constant: -5),
            selection.widthAnchor.constraint(equalTo: tabs.widthAnchor, multiplier: 1.0 / CGFloat(items.count)),
            selection.heightAnchor.constraint(equalTo: tabs.heightAnchor),
            selection.centerYAnchor.constraint(equalTo: tabs.centerYAnchor)
        ])
    }

    func update(_ state: String) {
        guard state != current else { return }
        current = state
        guard let index = items.firstIndex(where: { $0.0 == state }) else {
            bar.isHidden = true
            return
        }
        let animate = !bar.isHidden && !UIAccessibility.isReduceMotionEnabled
        bar.isHidden = false
        add.accessibilityLabel = items[index].1 + "を追加"
        let accent = UIColor { traits in
            traits.userInterfaceStyle == .dark
                ? UIColor(red: 1, green: 0.67, blue: 0.38, alpha: 1)
                : UIColor(red: 0.64, green: 0.24, blue: 0.02, alpha: 1)
        }
        for (offset, button) in tabs.arrangedSubviews.enumerated() {
            button.tintColor = offset == index ? (tint ?? accent) : .label
            button.accessibilityTraits = offset == index ? [.button, .selected] : .button
        }
        selected?.isActive = false
        selected = selection.centerXAnchor.constraint(equalTo: tabs.arrangedSubviews[index].centerXAnchor)
        selected?.isActive = true
        UIView.animate(withDuration: animate ? 0.36 : 0, delay: 0, usingSpringWithDamping:0.88, initialSpringVelocity:0, options: [.beginFromCurrentState, .allowUserInteraction]) {
            if self.add.isHidden != (state == "sync" || state == "more") {
                self.add.isHidden = state == "sync" || state == "more"
            }
            self.bar.layoutIfNeeded()
        }
    }
}

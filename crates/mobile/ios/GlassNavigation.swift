#if compiler(>=6.2)
import UIKit
import WebKit

@available(iOS 26.0, *)
@MainActor
final class GlassNavigation: NSObject, WKScriptMessageHandler {
    private weak var web: WKWebView?
    private let page: URL
    private let bar = UIStackView()
    private let tabs = UIStackView()
    private let add = UIButton(type: .system)
    private let selection = UIView()
    private var selected: NSLayoutConstraint?
    private var current: String?
    private let items = [
        ("tasks", "タスク", "checklist"),
        ("bots", "bot", "bubble.left.and.bubble.right"),
        ("sync", "端末間同期", "arrow.triangle.2.circlepath")
    ]

    init(web: WKWebView, page: URL, view: UIView) {
        self.web = web
        self.page = page
        super.init()

        let glass = UIVisualEffectView(effect: UIGlassEffect(style: .regular))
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

        var action = UIButton.Configuration.prominentGlass()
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
            bar.bottomAnchor.constraint(equalTo: safe.bottomAnchor, constant: -6),
            bar.widthAnchor.constraint(lessThanOrEqualToConstant: 460),
            width,
            glass.heightAnchor.constraint(equalToConstant: 66),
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

    private func send(_ action: String) {
        guard let web, web.url == page, !bar.isHidden else { return }
        web.callAsyncJavaScript("await navigateFromIOS(action)", arguments: ["action": action], in: nil, in: .page, completionHandler: nil)
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, message.webView === web, web?.url == page,
              let state = message.body as? String else { return }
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
            button.tintColor = offset == index ? accent : .label
            button.accessibilityTraits = offset == index ? [.button, .selected] : .button
        }
        selected?.isActive = false
        selected = selection.centerXAnchor.constraint(equalTo: tabs.arrangedSubviews[index].centerXAnchor)
        selected?.isActive = true
        UIView.animate(withDuration: animate ? 0.28 : 0, delay: 0, options: [.beginFromCurrentState, .allowUserInteraction]) {
            if self.add.isHidden != (state == "sync") {
                self.add.isHidden = state == "sync"
            }
            self.bar.layoutIfNeeded()
        }
    }
}
#endif

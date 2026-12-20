import UIKit
import WebKit

@MainActor
enum NavigationTest {
    private static func control(_ id: String, in view: UIView) -> UIButton? {
        if let button = view as? UIButton, button.accessibilityIdentifier == id {
            return button
        }
        for child in view.subviews {
            if let result = control(id, in: child) { return result }
        }
        return nil
    }

    private static func reachable(_ button: UIButton, in window: UIWindow) -> Bool {
        let point = button.convert(CGPoint(x: button.bounds.midX, y: button.bounds.midY), to: window)
        guard let hit = window.hitTest(point, with: nil) else { return false }
        return hit === button || hit.isDescendant(of: button)
    }

    private static func waitFor(_ label: String, _ check: () async -> Bool) async {
        for _ in 0..<100 {
            if await check() { return }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
        print("Navigation test failed: \(label)")
        exit(1)
    }

    static func run(window: UIWindow, web: WKWebView) async {
        func tap(_ id: String) async {
            await waitFor(id) {
                guard let button = control(id, in: window), reachable(button, in: window) else { return false }
                button.sendActions(for: .primaryActionTriggered)
                return true
            }
        }
        func expect(_ id: String, _ title: String, editing: Bool = false) async {
            await waitFor(title) {
                let selector = editing ? "dialog[open] h2" : "h1"
                let result = try? await web.evaluateJavaScript("document.querySelector('\(selector)')?.textContent")
                guard result as? String == title, let add = control("add", in: window) else { return false }
                for tab in ["tasks", "bots", "sync"] {
                    guard let button = control(tab, in: window),
                          button.accessibilityTraits.contains(.selected) == (tab == id),
                          reachable(button, in: window) == !editing else { return false }
                }
                return reachable(add, in: window) == (!editing && id != "sync")
            }
        }
        await expect("tasks", "タスク")
        await tap("bots")
        await expect("bots", "bot")
        await tap("add")
        await expect("bots", "botを追加", editing: true)
        _ = try? await web.evaluateJavaScript("document.getElementById('close').click()")
        await expect("bots", "bot")
        await tap("sync")
        await expect("sync", "端末間同期")
        await tap("tasks")
        await expect("tasks", "タスク")
        await tap("add")
        await expect("tasks", "タスクを追加", editing: true)
        print("Navigation test passed")
        exit(0)
    }
}

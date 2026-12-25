import SwiftUI
import UIKit
import UserNotifications

@main
final class Launch: UIResponder, UIApplicationDelegate {
    private let bell = Bell()

    func application(_ app: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        UNUserNotificationCenter.current().delegate = bell
        return true
    }
}

final class Stage: UIHostingController<App> {
    override var preferredStatusBarStyle: UIStatusBarStyle { Look.ready ? (C.deep ? .lightContent : .darkContent) : .default }

    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        DispatchQueue.main.async { [weak self] in
            guard let self, let foot = self.view.window?.safeAreaInsets.bottom, foot != Look.foot else { return }
            Look.foot = foot
            self.rootView.m.objectWillChange.send()
        }
    }
}

final class WorkScreen: UIWindow {
    weak var m: Mobile?

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let found = super.hitTest(point, with: event)
        guard event != nil, let found, !writes(found) else { return found }
        if let text = super.hitTest(point, with: nil), writes(text) { return text }
        if #available(iOS 26.0, *) { return found }
        return floating(self, point).last { covers($0, found) } ?? found
    }

    private func floating(_ view: UIView, _ point: CGPoint) -> [UIView] {
        guard !view.isHidden, view.alpha > 0.01, view.isUserInteractionEnabled else { return [] }
        if view is FocusArea || view is FocusField { return view.bounds.contains(convert(point, to: view)) ? [view] : [] }
        if view is UIScrollView { return [] }
        return view.subviews.flatMap { floating($0, point) }
    }

    private func covers(_ field: UIView, _ found: UIView) -> Bool {
        if field.isDescendant(of: found) { return true }
        var branch = field
        while let parent = branch.superview {
            if found.isDescendant(of: parent) {
                guard let under = parent.subviews.firstIndex(where: { found.isDescendant(of: $0) }), let over = parent.subviews.firstIndex(of: branch) else { return false }
                return over > under
            }
            branch = parent
        }
        return false
    }

    private func writes(_ view: UIView) -> Bool {
        var above: UIView? = view
        while let view = above {
            if view is FocusArea || view is FocusField { return true }
            above = view.superview
        }
        return false
    }

    override func sendEvent(_ event: UIEvent) {
        super.sendEvent(event)
        if event.type == .presses || event.allTouches?.contains(where: { $0.phase == .began }) == true { m?.resetTimer() }
    }

    override func accessibilityPerformEscape() -> Bool {
        m?.back()
        return m != nil
    }
}

@objc(MalaktSceneDelegate)
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let m = Mobile.shared
    private var pulse: Task<Void, Never>?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = WorkScreen(windowScene: scene)
        window.m = m
        window.rootViewController = Stage(rootView: App(m: m))
        self.window = window
        m.stage = window
        window.makeKeyAndVisible()
        #if NAVIGATION_TEST
        Task { await NavigationTest.run(window: window, m: m) }
        #else
        m.offerAi()
        #endif
    }

    func windowScene(
        _ scene: UIWindowScene, didUpdate space: UICoordinateSpace, interfaceOrientation side: UIInterfaceOrientation, traitCollection before: UITraitCollection
    ) { NotificationCenter.default.post(name: deviceStyleChanged, object: nil) }

    func sceneDidBecomeActive(_ scene: UIScene) {
        NotificationCenter.default.post(name: deviceStyleChanged, object: nil)
        m.resumed()
        pulse?.cancel()
        pulse = Task { [m] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 30_000_000_000)
                if Task.isCancelled { return }
                _ = await m.pulse()
                if !m.locked { m.refresh() }
            }
        }
    }

    func sceneWillResignActive(_ scene: UIScene) {
        pulse?.cancel()
    }

    func sceneWillEnterForeground(_ scene: UIScene) { m.lockIfIdle() }

    func sceneDidEnterBackground(_ scene: UIScene) {
        m.background()
        m.sync.cancel()
    }
}

struct KeyCommands: View {
    @ObservedObject var m: Mobile

    var body: some View {
        ZStack {
            ForEach(defaultKeys, id: \.0) { row in
                if let key = m.keyText(row.0).first {
                    Button(row.0) { m.shortcut(row.0) }.keyboardShortcut(KeyEquivalent(key), modifiers: .command)
                }
            }
            Button("閉じる") { m.layers.back() }.keyboardShortcut(.escape, modifiers: [])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }
}

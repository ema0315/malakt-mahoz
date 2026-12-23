import SwiftUI
import UIKit

@main
final class Launch: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        BackgroundWork.register()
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
    private let m = Mobile()
    private let shield = UIView()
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
        #endif
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        BackgroundWork.cancel()
        shield.removeFromSuperview()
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
        guard let window else { return }
        shield.backgroundColor = Look.ready ? UIColor(C.background) : .systemBackground
        shield.frame = window.bounds
        shield.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        window.addSubview(shield)
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        m.background()
        m.sync.cancel()
        BackgroundWork.schedule()
    }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        for context in contexts { m.shortcutSession.receive(context.url, profile: m.profile, locked: m.locked) }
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

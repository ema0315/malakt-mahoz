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
    override var preferredStatusBarStyle: UIStatusBarStyle { Look.ready ? (Look.overhead ?? C.deep ? .lightContent : .darkContent) : .default }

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
        let first = super.hitTest(point, with: event)
        let found = first?.accessibilityIdentifier == "scrim" ? drawn(self, point) ?? first : first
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

    private func drawn(_ view: UIView, _ point: CGPoint) -> UIView? {
        guard !view.isHidden, view.alpha > 0.01, view.isUserInteractionEnabled else { return nil }
        let inside = view.bounds.contains(view.convert(point, from: self))
        if view.clipsToBounds && !inside { return nil }
        for part in view.subviews.reversed() {
            if let found = drawn(part, point) { return found }
        }
        guard inside, view is TouchView || view is UIScrollView || view is UIControl || view is FocusArea || view is FocusField else { return nil }
        #if NAVIGATION_TEST
        if view.accessibilityIdentifier != "scrim" { print("Drawn over the scrim: \(type(of: view)) \(view.accessibilityIdentifier ?? "")") }
        #endif
        return view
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
        if event.type == .touches {
            for touch in event.allTouches ?? [] {
                TouchView.follow(touch)
                #if NAVIGATION_TEST
                Touches.note(touch)
                #endif
            }
        }
        if event.type == .presses || event.allTouches?.contains(where: { $0.phase == .began }) == true { m?.resetTimer() }
        Keyboard.touch()
        Footing.shared.touch(event)
    }

    override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        guard motion == .motionShake, Report.shakes, let m, !Report.writing(self) else { return super.motionEnded(motion, with: event) }
        Report.open(self, m)
    }

    override func accessibilityPerformEscape() -> Bool {
        m?.back()
        return m != nil
    }
}

#if NAVIGATION_TEST
@MainActor private enum Touches {
    static let file = FileManager.default.temporaryDirectory.appendingPathComponent("touches.txt")

    static func note(_ touch: UITouch) {
        guard ProcessInfo.processInfo.environment["MALAKT_FINGER_TERMINAL"] != nil else { return }
        let phase: String
        switch touch.phase {
        case .began: phase = "began"
        case .ended: phase = "ended"
        case .cancelled: phase = "cancelled"
        default: return
        }
        let now = ProcessInfo.processInfo.systemUptime
        let view = touch.view.map { "\(type(of: $0)) \($0.accessibilityIdentifier ?? "")" } ?? "no view"
        let gestures = (touch.gestureRecognizers ?? []).map { "\(type(of: $0)):\($0.state.rawValue)" }.joined(separator: " ")
        let line = String(format: "TOUCH %.2f %@ late %.2f %@ | %@\n", now, phase, now - touch.timestamp, view, gestures)
        if !FileManager.default.fileExists(atPath: file.path) { FileManager.default.createFile(atPath: file.path, contents: nil) }
        guard let out = try? FileHandle(forWritingTo: file) else { return }
        _ = try? out.seekToEnd()
        try? out.write(contentsOf: Data(line.utf8))
        try? out.close()
    }
}
#endif

@objc(MalaktSceneDelegate)
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let m = Mobile.shared
    private var pulse: Task<Void, Never>?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = WorkScreen(windowScene: scene)
        window.m = m
        let stage = Stage(rootView: App(m: m))
        Footing.shared.stage = stage
        window.rootViewController = stage
        self.window = window
        m.stage = window
        window.makeKeyAndVisible()
        #if NAVIGATION_TEST
        Task { await NavigationTest.run(window: window, m: m) }
        #else
        if m.untouched { m.offerLook() }
        m.offerAi()
        m.tutorialOffered = true
        #endif
    }

    func windowScene(
        _ scene: UIWindowScene, didUpdate space: UICoordinateSpace, interfaceOrientation side: UIInterfaceOrientation, traitCollection before: UITraitCollection
    ) { NotificationCenter.default.post(name: deviceStyleChanged, object: nil) }

    func sceneDidBecomeActive(_ scene: UIScene) {
        NotificationCenter.default.post(name: deviceStyleChanged, object: nil)
        m.resumed()
        if #available(iOS 17.0, *) { Live.shared.tidy() }
        if let window { Keyboard.warm(window) { [m] in !m.locked } }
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
        m.remember()
        if #available(iOS 17.0, *) { Live.shared.renew() }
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
                    Button(tr(row.0)) { m.shortcut(row.0) }.keyboardShortcut(KeyEquivalent(key), modifiers: .command)
                }
            }
            Button(tr("閉じる")) { m.layers.back() }.keyboardShortcut(.escape, modifiers: [])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }
}

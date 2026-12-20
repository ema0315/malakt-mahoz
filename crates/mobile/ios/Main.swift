import UIKit
import WebKit

@main
final class App: UIResponder, UIApplicationDelegate, WKScriptMessageHandlerWithReply, WKNavigationDelegate {
    var window: UIWindow?
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("data.sqlite3").path
    let page = Bundle.main.url(forResource: "index", withExtension: "html", subdirectory: "ui")!

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let config = WKWebViewConfiguration()
        config.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: "malakt")
        let web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        web.scrollView.contentInsetAdjustmentBehavior = .never
        let root = UIViewController()
        web.frame = root.view.bounds
        web.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        root.view.addSubview(web)
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) {
            let navigation = GlassNavigation(web: web, page: page, view: root.view)
            web.configuration.userContentController.add(navigation, name: "navigation")
        }
        #endif
        web.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        #if NAVIGATION_TEST
        Task { await NavigationTest.run(window: window, web: web) }
        #endif
        return true
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        decisionHandler(navigationAction.request.url == page && navigationAction.targetFrame?.isMainFrame == true ? .allow : .cancel)
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage, replyHandler: @escaping (Any?, String?) -> Void) {
        guard message.frameInfo.isMainFrame, message.webView?.url == page, let input = message.body as? String,
              let value = malakt_call(path, input) else {
            replyHandler(nil, "データを開けません")
            return
        }
        defer { malakt_free(value) }
        replyHandler(String(cString: value), nil)
    }

    func applicationDidEnterBackground(_ application: UIApplication) {
        if let value = malakt_call(path, #"{"op":"cancel"}"#) {
            malakt_free(value)
        }
    }
}

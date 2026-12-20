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
        web.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
        let root = UIViewController()
        root.view = web
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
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

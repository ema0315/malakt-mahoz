import SwiftUI
import WebKit

private final class LocalFiles: NSObject, WKURLSchemeHandler, WKNavigationDelegate {
    var files: [String:Record]

    init(_ document: Record) {
        let head = """
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src malakt-document: data: blob:; media-src malakt-document: data: blob:; script-src malakt-document: 'unsafe-inline'; style-src malakt-document: 'unsafe-inline'; font-src malakt-document: data:; frame-src malakt-document:; base-uri 'none'; form-action 'none'; worker-src 'none'">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        """
        files = Dictionary(document.rows("assets").map { ($0.text("name"),$0) },uniquingKeysWith:{ first,_ in first })
        let page = Data((head + document.text("html")).utf8)
        files["index.html"] = ["data":page.base64EncodedString(),"mime":"text/html"]
    }

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url, url.host == "local",
              let file = files[String(url.path.dropFirst())],
              let data = Data(base64Encoded:file.text("data")) else {
            urlSchemeTask.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        let mime = file.text("mime").components(separatedBy:";")[0]
        let response = URLResponse(url:url,mimeType:mime,expectedContentLength:data.count,textEncodingName:"utf-8")
        urlSchemeTask.didReceive(response)
        urlSchemeTask.didReceive(data)
        urlSchemeTask.didFinish()
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {}

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let scheme = navigationAction.request.url?.scheme
        let local = scheme == "about" || scheme == "malakt-document"
        decisionHandler(local && navigationAction.navigationType == .other ? .allow : .cancel)
    }
}

private struct DocumentView: UIViewRepresentable {
    let document: Record
    let scripts: Bool

    func makeCoordinator() -> LocalFiles { LocalFiles(document) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = scripts
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.setURLSchemeHandler(context.coordinator, forURLScheme:"malakt-document")
        let view = WKWebView(frame:.zero,configuration:config)
        view.navigationDelegate = context.coordinator
        view.allowsLinkPreview = false
        let rules = #"[{"trigger":{"url-filter":"^https?:"},"action":{"type":"block"}},{"trigger":{"url-filter":"^wss?:"},"action":{"type":"block"}},{"trigger":{"url-filter":"^ftp:"},"action":{"type":"block"}},{"trigger":{"url-filter":"^file:"},"action":{"type":"block"}}]"#
        WKContentRuleListStore.default().compileContentRuleList(forIdentifier:"OfflineDocument",encodedContentRuleList:rules) { [weak view] list, _ in
            guard let view else { return }
            guard let list else {
                view.loadHTMLString("<p>外部通信を制限できないため表示を中止しました。</p>",baseURL:nil)
                return
            }
            view.configuration.userContentController.add(list)
            if let url = URL(string:"malakt-document://local/index.html") {
                view.load(URLRequest(url:url))
            }
        }
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}
    static func dismantleUIView(_ view: WKWebView, coordinator: LocalFiles) { view.stopLoading() }
}

struct DocumentPreview: View {
    let document: Record
    @Environment(\.dismiss) private var dismiss
    @State private var scripts = false

    var body: some View {
        NavigationStack {
            VStack {
                Toggle("信頼できる文書のスクリプトを実行",isOn:$scripts).font(.footnote).padding(.horizontal)
                DocumentView(document:document,scripts:scripts).id(scripts)
            }
            .navigationTitle("プレビュー")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("閉じる") { dismiss() } }
        }
    }
}

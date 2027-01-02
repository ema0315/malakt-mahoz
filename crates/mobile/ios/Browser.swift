import NaturalLanguage
import SwiftUI
// https://developer.apple.com/documentation/translation/translationsession
// https://developer.apple.com/documentation/swiftui/view/translationtask(_:action:)
import Translation
import UIKit
import WebKit

struct PageWords: Equatable {
    let id: Int
    let texts: [String]
    let from: String?
    let to: String
    let script: String
}

// https://support.google.com/websearch/answer/3284611
private let search = "https://www.google.com/search?q="

func webURL(_ text: String) -> URL? {
    guard let url = URL(string: text), url.scheme?.lowercased() == "https", url.host?.isEmpty == false, url.user == nil, url.password == nil else { return nil }
    return url
}

private func typedURL(_ text: String) -> URL? {
    let raw = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if raw.isEmpty { return nil }
    if raw.contains("://") { return webURL(raw) }
    if !raw.contains(where: \.isWhitespace), raw.contains("."), let url = webURL("https://" + raw) { return url }
    return raw.addingPercentEncoding(withAllowedCharacters: .alphanumerics).flatMap { webURL(search + $0) }
}

private func sameSite(_ page: URL?, _ url: URL?) -> Bool {
    guard let page = page.flatMap({ webURL($0.absoluteString) }), let url = url.flatMap({ webURL($0.absoluteString) }) else { return false }
    return page.host?.lowercased() == url.host?.lowercased() && (page.port ?? 443) == (url.port ?? 443)
}

private final class NoRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) { completionHandler(nil) }
}

let deviceStyleChanged = Notification.Name("malakt.deviceStyle")

@MainActor var deviceStyle: UIUserInterfaceStyle { UIScreen.main.traitCollection.userInterfaceStyle }

enum Passkeys {
    static let allowed = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision").flatMap { try? Data(contentsOf: $0) }.map(granted) ?? false

    static func granted(_ profile: Data) -> Bool {
        profile.range(of: Data("<key>com.apple.developer.web-browser.public-key-credential</key>".utf8)) != nil
    }
}

@MainActor final class Browsing: NSObject, ObservableObject, WKNavigationDelegate {
    @Published private(set) var page: URL?
    @Published private(set) var title = ""
    @Published private(set) var loading = false
    @Published private(set) var progress: CGFloat = 0
    @Published private(set) var back = false
    @Published private(set) var forward = false
    @Published private(set) var missing = false
    @Published private(set) var busy = false
    @Published private(set) var deep: Bool?
    @Published var fault = ""
    @Published var offer: URL?
    @Published var signed = false
    @Published var finding = false
    @Published private(set) var away = ""
    @Published private(set) var words: PageWords?
    private var wordsAsked = 0
    var translator: (([String]) -> [String])?
    private var asked: URL?
    private var told = ""
    private var built = false
    private var later: URL?
    var moved: ((String) -> Void)?
    private var seen: [NSKeyValueObservation] = []

    lazy var web: WKWebView = {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = Cookies.store(Mobile.shared.profile)
        let made = WKWebView(frame: .zero, configuration: configuration)
        built = true
        hidePasskeys(made.configuration.userContentController)
        made.navigationDelegate = self
        made.allowsBackForwardNavigationGestures = true
        made.accessibilityIdentifier = "browser-view"
        made.overrideUserInterfaceStyle = deviceStyle
        NotificationCenter.default.addObserver(self, selector: #selector(followDevice), name: deviceStyleChanged, object: nil)
        let change = { [weak self] in
            Task { @MainActor in self?.read() }
            return
        }
        seen = [
            made.observe(\.estimatedProgress) { _, _ in change() }, made.observe(\.title) { _, _ in change() }, made.observe(\.url) { _, _ in change() },
            made.observe(\.isLoading) { _, _ in change() }, made.observe(\.canGoBack) { _, _ in change() }, made.observe(\.canGoForward) { _, _ in change() },
            made.observe(\.underPageBackgroundColor) { _, _ in change() },
            made.scrollView.observe(\.contentOffset, options: .initial) { scroll, _ in MainActor.assumeIsolated { scroll.clearAtTop() } },
        ]
        return made
    }()

    private func hidePasskeys(_ scripts: WKUserContentController) {
        guard !Passkeys.allowed else { return }
        scripts.addUserScript(WKUserScript(source: "delete window.PublicKeyCredential", injectionTime: .atDocumentStart, forMainFrameOnly: false))
    }

    @objc private func followDevice() { web.overrideUserInterfaceStyle = deviceStyle }

    var host: String { page?.host?.lowercased() ?? "" }

    private func read() {
        page = web.url.flatMap { webURL($0.absoluteString) }
        title = web.title ?? ""
        loading = web.isLoading
        progress = web.estimatedProgress
        back = web.canGoBack
        forward = web.canGoForward
        deep = page == nil ? nil : dim(web.underPageBackgroundColor.resolvedColor(with: web.traitCollection))
    }

    private func dim(_ color: UIColor) -> Bool? {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        guard color.getRed(&red, green: &green, blue: &blue, alpha: &alpha), alpha > 0.5 else { return nil }
        return 0.299 * red + 0.587 * green + 0.114 * blue < 0.5
    }

    private func wording(_ script: String, _ call: String) async throws -> Any? {
        try await web.evaluateJavaScript(script + ";window.__malaktTranslation." + call, contentWorld: .defaultClient)
    }

    func translateChoice(_ m: Mobile) async throws -> Choice? {
        guard #available(iOS 18.0, *) else { return nil }
        let kit = try await m.send(native("page_script"))
        let script = kit.text("script")
        let translated = try await wording(script, "translated()") as? Bool ?? false
        return Choice(kit.text(translated ? "original" : "translate"), "languages") { [self] in
            m.run { [self] in
                guard let texts = try await wording(script, "toggle()") as? [String], !texts.isEmpty else { return }
                let recognizer = NLLanguageRecognizer()
                recognizer.processString(texts.joined(separator: "\n"))
                wordsAsked += 1
                let asking = PageWords(id: wordsAsked, texts: texts, from: recognizer.dominantLanguage?.rawValue, to: kit.text("to"), script: script)
                words = asking
                if let stand = translator { try await put(stand(texts), for: asking) }
            }
        }
    }

    func put(_ translated: [String], for asked: PageWords) async throws {
        guard asked == words else { return }
        let data = try JSONSerialization.data(withJSONObject: translated)
        _ = try await wording(asked.script, "put(" + String(decoding: data, as: UTF8.self) + ")")
    }

    func go(_ text: String) {
        guard let url = typedURL(text) else {
            fault = tr("HTTPS の URL を入力してください")
            return
        }
        tell(url)
        show(url)
    }

    var fresh: Bool { page == nil && asked == nil && !loading }

    private func tell(_ url: URL) {
        asked = url
        moved?(url.absoluteString)
    }

    func follow(_ url: String, _ busy: Bool) {
        guard !busy, url != told else { return }
        told = url
        guard !url.isEmpty else { return }
        guard let to = webURL(url) else {
            away = url
            later = nil
            return
        }
        guard url != asked?.absoluteString, url != page?.absoluteString else {
            away = ""
            return
        }
        if built { show(to) } else {
            away = ""
            later = to
        }
    }

    func wake() {
        guard let url = later else { return }
        later = nil
        show(url)
    }

    private func show(_ url: URL) {
        later = nil
        away = ""
        fault = ""
        offer = nil
        asked = url
        web.load(URLRequest(url: url))
    }

    func again() {
        fault = ""
        if let url = page ?? asked { show(url) }
    }

    func print() {
        let printer = UIPrintInteractionController.shared
        let info = UIPrintInfo(dictionary: nil)
        info.jobName = title.isEmpty ? host : title
        printer.printInfo = info
        printer.printFormatter = web.viewPrintFormatter()
        printer.present(animated: true)
    }

    func hold(_ url: URL?) {
        signed = false
        offer = url
    }

    func find(_ text: String, backwards: Bool = false) {
        guard !text.isEmpty else {
            missing = false
            return
        }
        let how = WKFindConfiguration()
        how.backwards = backwards
        how.wraps = true
        web.__find(text, with: how) { [weak self] result in self?.missing = !result.matchFound }
    }

    func save(_ m: Mobile) {
        guard let url = offer, !busy else { return }
        let site = signed && sameSite(page, url)
        busy = true
        m.run { [self] in
            defer { busy = false }
            let target = m.profile
            let id = m.fetched.run(target, ["fetched": "start", "url": url.absoluteString, "name": safeName(url.lastPathComponent)])
            var failed = tr("ダウンロードできませんでした")
            var kept = false
            defer { if !kept { m.fetched.run(target, ["fetched": "failed", "id": id, "why": failed]) } }
            let config = URLSessionConfiguration.ephemeral
            if site { for cookie in await cookies(url) { config.httpCookieStorage?.setCookie(cookie) } }
            let session = URLSession(configuration: config, delegate: site ? NoRedirect() : nil, delegateQueue: nil)
            defer { session.finishTasksAndInvalidate() }
            let file: URL, response: URLResponse
            do { (file, response) = try await session.download(from: url) } catch {
                failed = error.localizedDescription
                throw error
            }
            guard (response as? HTTPURLResponse)?.statusCode == 200, response.url?.scheme == "https" else { throw Failure(tr("ダウンロードできませんでした")) }
            guard m.profile == target, !m.locked else { return }
            do {
                let size = (try? FileManager.default.attributesOfItem(atPath: file.path)[.size] as? Int) ?? 0
                try keep(m, file, safeName(response.suggestedFilename ?? url.lastPathComponent)) { name, place in
                    m.fetched.run(target, name.isEmpty ? ["fetched": "failed", "id": id, "why": tr("キャンセルしました")] : ["fetched": "done", "id": id, "name": name, "size": size, "place": place])
                }
                kept = true
            } catch {
                failed = error.localizedDescription
                throw error
            }
            offer = nil
        }
    }

    private func cookies(_ url: URL) async -> [HTTPCookie] {
        let host = url.host?.lowercased() ?? ""
        let kept: [HTTPCookie] = await withCheckedContinuation { done in web.configuration.websiteDataStore.httpCookieStore.getAllCookies { done.resume(returning: $0) } }
        return kept.filter { cookie in
            let domain = cookie.domain.lowercased()
            return host == domain || domain.hasPrefix(".") && (host.hasSuffix(domain) || host == String(domain.dropFirst()))
        }
    }

    private func keep(_ m: Mobile, _ file: URL, _ name: String, _ done: @escaping (String, String) -> Void) throws {
        let files = FileManager.default
        let jobs = m.base.obj("jobs")
        let key = "downloads.\(m.profile)"
        guard !jobs.flag("ask"), let data = m.prefs.data(forKey: key) else {
            let folder = try Folder.fresh()
            let copy = folder.appendingPathComponent(name)
            try files.moveItem(at: file, to: copy)
            Share.open(m, copy) { kept in
                Folder.remove(folder)
                done(kept ? name : "", "")
            }
            return
        }
        var stale = false
        let root = try URL(resolvingBookmarkData: data, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)
        let open = root.startAccessingSecurityScopedResource()
        defer { if open { root.stopAccessingSecurityScopedResource() } }
        if stale { m.prefs.set(try root.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil), forKey: key) }
        let sub = jobs.text("folder")
        let folder = sub.isEmpty ? root : root.appendingPathComponent(sub, isDirectory: true)
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        let whole = name as NSString
        var place = folder.appendingPathComponent(name)
        var count = 2
        while files.fileExists(atPath: place.path) {
            let next = "\(whole.deletingPathExtension) \(count)"
            place = folder.appendingPathComponent(whole.pathExtension.isEmpty ? next : "\(next).\(whole.pathExtension)")
            count += 1
        }
        try files.copyItem(at: file, to: place)
        done(place.lastPathComponent, Fetched.place(place))
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { return decisionHandler(.cancel) }
        if let frame = action.targetFrame, !frame.isMainFrame { return decisionHandler(url.scheme == "about" || webURL(url.absoluteString) != nil ? .allow : .cancel) }
        guard webURL(url.absoluteString) != nil else { return decisionHandler(.cancel) }
        if action.shouldPerformDownload {
            hold(url)
            return decisionHandler(.cancel)
        }
        let read = action.request.httpMethod.map { $0.uppercased() == "GET" } ?? true
        if read && (action.targetFrame == nil || [.linkActivated, .formSubmitted, .backForward].contains(action.navigationType)) { tell(url) }
        if action.targetFrame == nil {
            webView.load(action.request)
            return decisionHandler(.cancel)
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        if response.canShowMIMEType { return decisionHandler(.allow) }
        hold(response.response.url.flatMap { webURL($0.absoluteString) })
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { webView.reload() }

    private func failed(_ error: Error) {
        let code = (error as NSError).code
        if code != NSURLErrorCancelled && code != 102 { fault = error.localizedDescription }
    }
}

struct Browser: View {
    @ObservedObject var m: Mobile
    let window: Window
    @ObservedObject var browsing: Browsing
    let solo: Terminal?
    @State private var typing: String?
    @State private var focus = Focus()
    @Environment(\.look) private var look

    init(m: Mobile, window: Window, browsing: Browsing, solo: Terminal? = nil) {
        self.m = m
        self.window = window
        self.browsing = browsing
        self.solo = solo
    }

    var body: some View {
        let _ = look
        page
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .translating(browsing)
            .bar(.top) {
                VStack(spacing: 6) {
                    if let solo {
                        TopRow(m: m, window: window, terminal: solo, page: browsing) {
                            HStack(spacing: 0) {
                                field
                                if browsing.loading { stop } else { reload }
                            }
                            .padding(.horizontal, Capped.cells)
                            .overlay(alignment: .bottom) { reading }
                        }
                        .padding(.horizontal, -6)
                    } else {
                        bar.overlay(alignment: .bottom) { reading }.background(Touch { _ in }).pane(BAR / 2, thick: .menu, inset: false)
                    }
                    if let url = browsing.offer { strip(url).background(Touch { _ in }).pane(BAR / 2, thick: .menu, inset: false) }
                    if browsing.finding { FindBar(browsing: browsing).background(Touch { _ in }).pane(BAR / 2, thick: .menu, inset: false) }
                }
                .padding(.horizontal, 6).padding(.bottom, 6)
            }
            .environment(\.floor, Ground.busy)
            .preference(key: Ground.self, value: Ground.busy)
            .preference(key: Overhead.self, value: overhead)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("browser-page")
        .onAppear {
            browsing.wake()
            window.entitle(Place("browser"), browsing.title)
        }
        .onChange(of: browsing.title) { window.entitle(Place("browser"), $0) }
    }

    private var overhead: Bool? {
        guard #available(iOS 26.0, *), solo != nil, browsing.away.isEmpty, browsing.fault.isEmpty else { return nil }
        return browsing.deep
    }

    private var reading: some View {
        GeometryReader { place in
            Rectangle().fill(C.primary).frame(width: place.size.width * browsing.progress)
                .opacity(browsing.loading ? 1 : 0)
                .animation(quint(0.2), value: browsing.progress)
        }
        .frame(height: 2)
        .accessibilityHidden(true)
    }

    private var bar: some View {
        HStack(spacing: 0) {
            if typing == nil { travel }
            field
            Btn(icon: "external-link", fill: .ghost, size: .s, tip: tr("ブラウザで開く"), tag: "browser-external", enabled: browsing.page != nil) {
                if let url = browsing.page { m.browse(url.absoluteString) }
            }
            FetchedButton(m: m, fetched: m.fetched)
            Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: tr("操作"), tag: "browser-menu", enabled: browsing.page != nil, place: { browsing.pageMenu(m, $0) })
        }
        .padding(.horizontal, Capped.cells)
        .frame(height: BAR)
        .snug()
    }

    private var field: some View {
        Entry(
            typing ?? (browsing.away.isEmpty ? browsing.page?.absoluteString ?? "" : browsing.away), hint: tr("URL を入力、または検索"), tip: "URL", tag: "browser-url", small: true, focus: focus, all: true,
            kind: .webSearch, action: .go, framed: false, leave: { typing = nil },
            done: {
                if let text = typing, !text.isEmpty { browsing.go(text) }
                focus.leave()
            }
        ) { typing = $0 }
        .padding(.horizontal, s(1))
    }

    private var stop: some View {
        Btn(icon: "x", fill: .ghost, size: .s, tip: tr("読み込みを止める"), tag: "browser-stop") { browsing.web.stopLoading() }
    }

    private var reload: some View {
        Btn(icon: "rotate-cw", fill: .ghost, size: .s, tip: tr("読み込み直す"), tag: "browser-reload", enabled: browsing.page != nil || !browsing.fault.isEmpty) { browsing.again() }
    }

    @ViewBuilder private var travel: some View {
        Btn(icon: "arrow-left", fill: .ghost, size: .s, tip: tr("戻る"), tag: "browser-back", enabled: browsing.back) { browsing.web.goBack() }
        Btn(icon: "arrow-right", fill: .ghost, size: .s, tip: tr("進む"), tag: "browser-forward", enabled: browsing.forward) { browsing.web.goForward() }
        if browsing.loading { stop } else { reload }
    }

    private func strip(_ url: URL) -> some View {
        HStack(spacing: s(2)) {
            Icon("file-down", size: rem(0.875), tint: C.mutedText)
            Txt(url.lastPathComponent.isEmpty || url.lastPathComponent == "/" ? url.host ?? "" : url.lastPathComponent, size: Size.XS, lines: 1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if sameSite(browsing.page, url) { Chip(tr("ログインを使う"), browsing.signed, tag: "download-signed") { browsing.signed.toggle() } }
            Btn(tr("保存"), fill: .primary, size: .s, tag: "download-save", busy: browsing.busy) { browsing.save(m) }
            RemoveX(tr("閉じる"), tag: "download-close") { browsing.offer = nil }
        }
        .padding(.leading, Capped.words(BAR)).padding(.trailing, Capped.cells)
        .frame(minHeight: BAR)
    }

    private func surface(_ inset: UIEdgeInsets) -> some View {
        Surface(web: browsing.web, inset: inset).frame(maxWidth: .infinity, maxHeight: .infinity).clipped()
    }

    private var page: some View {
        let away = !browsing.away.isEmpty
        let failed = !away && !browsing.fault.isEmpty
        let blank = browsing.page == nil && !browsing.loading
        return ZStack {
            GeometryReader { room in
                if #available(iOS 26.0, *) {
                    surface(spare(room.safeAreaInsets)).ignoresSafeArea(.container, edges: .vertical)
                } else { surface(.zero) }
            }
            .opacity(away || failed || blank ? 0 : 1)
            if away {
                VStack(spacing: s(2)) {
                    Icon("monitor", size: s(8), tint: C.mutedText)
                    if browsing.away.hasPrefix("artifact:") {
                        Btn(tr("アーティファクトを開く"), "panels-top-left", fill: .ghost, size: .s, tag: "browser-artifact") {
                            m.run { [m] in m.go(try await m.send(native("page_link", ["url": browsing.away]))) }
                        }
                    } else { Txt(tr("PC で開くページです"), align: .center) }
                }
                .padding(s(4))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if failed {
                VStack(spacing: s(2)) {
                    Txt(browsing.fault, color: C.danger, align: .center)
                    Btn(tr("もう一度開く"), "rotate-cw", fill: .ghost, size: .s, tag: "browser-retry") { browsing.again() }
                }
                .padding(s(4))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if blank {
                Icon("globe", size: s(8), tint: C.mutedText).frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
                    .onTapGesture { focus.request() }
            }
        }
    }
}

@available(iOS 18.0, *)
private struct Translating: ViewModifier {
    @ObservedObject var browsing: Browsing
    @State private var configuration: TranslationSession.Configuration?

    func body(content: Content) -> some View {
        content
            .onChange(of: browsing.words) { _, words in
                guard let words, browsing.translator == nil else { return }
                let next = TranslationSession.Configuration(source: words.from.map { Locale.Language(identifier: $0) }, target: Locale.Language(identifier: words.to))
                if configuration?.source == next.source && configuration?.target == next.target {
                    configuration?.invalidate()
                } else {
                    configuration = next
                }
            }
            .translationTask(configuration) { session in
                guard let words = await browsing.words else { return }
                do {
                    let done = try await session.translations(from: words.texts.map { TranslationSession.Request(sourceText: $0) })
                    try await browsing.put(done.map(\.targetText), for: words)
                } catch {
                    await Mobile.shared.fail(error)
                }
            }
    }
}

private extension View {
    @ViewBuilder func translating(_ browsing: Browsing) -> some View {
        if #available(iOS 18.0, *) { modifier(Translating(browsing: browsing)) } else { self }
    }
}

private struct FindBar: View {
    @ObservedObject var browsing: Browsing
    @State private var text = ""
    @State private var focus = Focus()

    var body: some View {
        HStack(spacing: 0) {
            Entry(text, hint: tr("ページ内を検索"), tag: "browser-find", icon: "search", small: true, focus: focus, action: .search, done: { browsing.find(text) }) {
                text = $0
                browsing.find($0)
            }
            .padding(.horizontal, s(1))
            if browsing.missing { Txt(tr("見つかりません"), size: Size.XS, color: C.danger) }
            Btn(icon: "chevron-up", fill: .ghost, size: .s, tip: tr("前を検索"), tag: "browser-find-previous") { browsing.find(text, backwards: true) }
            Btn(icon: "chevron-down", fill: .ghost, size: .s, tip: tr("次を検索"), tag: "browser-find-next") { browsing.find(text) }
            Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "browser-find-close") {
                browsing.find("")
                browsing.finding = false
            }
        }
        .padding(.horizontal, Capped.cells)
        .frame(height: BAR)
        .snug()
        .onAppear { focus.request() }
    }
}

@MainActor extension Browsing {
    func pageMenu(_ m: Mobile, _ rect: CGRect) {
        guard let page = page?.absoluteString else { return }
        m.run { [self, m] in
            let translate = try await translateChoice(m)
            let menu = try await m.send(native("page_menu", ["url": page]))
            let ask = Choice(tr("botで翻訳"), "bot") { m.askBot(menu.text("ask")) }
            m.layers.menu(rect, pageChoices(m, [translate, ask].compactMap { $0 }), .topRight)
        }
    }

    private func pageChoices(_ m: Mobile, _ translations: [Choice]) -> [Choice] {
        [Choice(tr("ページ内を検索"), "search") { self.finding = true }] + translations + [
            Choice(tr("印刷"), "printer") { self.print() },
            Choice(tr("URL をコピー"), "copy") { m.copy(self.page?.absoluteString ?? "") },
            Choice(tr("保存"), "file-down") { self.hold(self.page) },
        ]
    }
}

func spare(_ room: EdgeInsets) -> UIEdgeInsets {
    UIEdgeInsets(top: room.top, left: 0, bottom: room.bottom > Look.foot + Dock.height + 40 ? 0 : room.bottom, right: 0)
}

extension UIScrollView {
    func clearAtTop() {
        guard #available(iOS 26.0, *) else { return }
        topEdgeEffect.isHidden = contentOffset.y <= 1 - contentInset.top
    }
}

extension WKWebView {
    func keepClear(_ inset: UIEdgeInsets) {
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.automaticallyAdjustsScrollIndicatorInsets = false
        let old = scrollView.contentInset
        guard old != inset else { return }
        let top = scrollView.contentOffset.y <= 1 - old.top
        scrollView.contentInset = inset
        scrollView.verticalScrollIndicatorInsets = inset
        if #available(iOS 26.0, *) { obscuredContentInsets = inset }
        if top { scrollView.contentOffset.y = -inset.top }
    }
}

private struct Surface: UIViewRepresentable {
    let web: WKWebView
    let inset: UIEdgeInsets

    func makeUIView(context: Context) -> UIView {
        let holder = UIView()
        updateUIView(holder, context: context)
        return holder
    }

    func updateUIView(_ holder: UIView, context: Context) {
        web.keepClear(inset)
        guard web.superview !== holder else { return }
        web.removeFromSuperview()
        web.frame = holder.bounds
        web.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        holder.addSubview(web)
    }
}

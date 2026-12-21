import SwiftUI
import WebKit
import UniformTypeIdentifiers

struct FolderSetting:View {
    @ObservedObject var m:Mobile
    @State private var picking = false
    @State private var name = ""
    @State private var message = ""
    private var key:String { "downloads."+m.profile }
    var body:some View {
        VStack(alignment:.leading,spacing:8) {
            Button("ダウンロードの保存先を選択") { picking = true }
            Text(name.isEmpty ? "毎回選択" : name)
            Text("日付のフォルダには YYYY-MM-DD などを入力します。空欄ではフォルダを作りません。").font(.caption)
            if !message.isEmpty { Text(message) }
        }
        .onAppear { name = m.prefs.string(forKey:key+".name") ?? "" }
        .fileImporter(isPresented:$picking,allowedContentTypes:[.folder]) { result in
            do {
                let url = try result.get()
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                m.prefs.set(try url.bookmarkData(options:.minimalBookmark,includingResourceValuesForKeys:nil,relativeTo:nil),forKey:key)
                m.prefs.set(url.lastPathComponent,forKey:key+".name")
                name = url.lastPathComponent
                message = ""
            } catch { message = error.localizedDescription }
        }
    }
}

@MainActor
private final class Reader:NSObject,ObservableObject,WKNavigationDelegate {
    let web = WKWebView()
    @Published var address = ""
    @Published var status = ""
    @Published var loading = false
    @Published var host = ""
    override init() {
        super.init()
        web.navigationDelegate = self
        web.allowsBackForwardNavigationGestures = true
    }
    func open() {
        let raw = address.trimmingCharacters(in:.whitespacesAndNewlines)
        guard let url = URL(string:raw.contains("://") ? raw : "https://"+raw), url.scheme=="https",
              url.host?.isEmpty == false, url.user == nil,url.password == nil else {
            status = "認証情報を含まない HTTPS URL を指定してください"
            return
        }
        status = ""
        web.load(URLRequest(url:url))
    }
    func webView(_ webView:WKWebView,decidePolicyFor action:WKNavigationAction,decisionHandler:@escaping(WKNavigationActionPolicy)->Void) {
        guard let url=action.request.url,url.scheme=="https",url.user==nil,url.password==nil else { decisionHandler(.cancel); return }
        if action.targetFrame == nil { webView.load(action.request); decisionHandler(.cancel); return }
        decisionHandler(.allow)
    }
    func webView(_ webView:WKWebView,didStartProvisionalNavigation navigation:WKNavigation!) { loading = true;host = "" }
    func webView(_ webView:WKWebView,didFinish navigation:WKNavigation!) {
        loading = false
        address = webView.url?.absoluteString ?? ""
        host = webView.url?.host?.lowercased() ?? ""
    }
    func webView(_ webView:WKWebView,didFail navigation:WKNavigation!,withError error:Error) { loading=false;status=error.localizedDescription }
    func webView(_ webView:WKWebView,didFailProvisionalNavigation navigation:WKNavigation!,withError error:Error) { loading=false;status=error.localizedDescription }
}

private struct WebSurface:UIViewRepresentable {
    let web:WKWebView
    func makeUIView(context:Context)->WKWebView { web }
    func updateUIView(_ view:WKWebView,context:Context) {}
}

func sameDownloadOrigin(_ page:URL?,_ url:URL?) -> Bool {
    guard let page,let url,page.scheme=="https",url.scheme=="https",page.user==nil,url.user==nil,
          page.password==nil,url.password==nil,let host=page.host,!host.isEmpty else { return false }
    return host.lowercased()==url.host?.lowercased() && (page.port ?? 443)==(url.port ?? 443)
}

private final class DirectDownload:NSObject,URLSessionTaskDelegate {
    func urlSession(_ session:URLSession, task:URLSessionTask, willPerformHTTPRedirection response:HTTPURLResponse,
                    newRequest request:URLRequest, completionHandler:@escaping @Sendable (URLRequest?)->Void) {
        completionHandler(nil)
    }
}

struct BrowserPane:View {
    @State private var useLogin = false
    @ObservedObject var m:Mobile
    var initial = ""
    var insert:((String)->Void)?
    @StateObject private var reader = Reader()
    @State private var busy = false
    private var prefs:Record { m.home.record("jobs") }
    private var canQuote:Bool {
        let host = reader.host
        if host.isEmpty { return false }
        return prefs.flag(host == "slack.com" || host.hasSuffix(".slack.com") ? "slack" : "links")
    }

    private func quote() async {
        guard !busy,!m.locked,!reader.host.isEmpty, let url=reader.web.url, url.host?.lowercased()==reader.host else {return}
        let target = m.profile
        busy = true
        defer {busy=false}
        do {
            let body = try await reader.web.evaluateJavaScript("(window.getSelection().toString() || document.body.innerText).slice(0,4000)") as? String ?? ""
            guard target == m.profile, !m.locked, url==reader.web.url, !body.isEmpty else { return }
            if let insert,canQuote {
                insert("引用（"+reader.host+"）\n"+body)
            } else if insert == nil && prefs.flag("browser") {
                let values = ["source":"browser","app":reader.host,"title":reader.web.title ?? "","body":body]
                let result = try await m.send("native",["action":"incoming","command":"capture","values":values],target:target)
                reader.status = result.flag("changed") ? "最近の外部通知に追加しました" : "新しく一致するルールがありません"
                if result.flag("changed") { m.refresh() }
            }
        } catch { reader.status = error.localizedDescription }
    }

    private func save() async {
        let target = m.profile
        let raw = reader.address
        guard !busy, !m.locked, let url = URL(string:raw),url.scheme=="https",url.user==nil,url.password==nil else {
            reader.status = "保存するファイルの HTTPS URL を指定してください"
            return
        }
        busy=true
        defer { busy=false }
        do {
            let config = URLSessionConfiguration.ephemeral
            let authenticated = useLogin
            useLogin = false
            if authenticated {
                guard sameDownloadOrigin(reader.web.url,url) else {throw Failure(message:"同じサイトのファイルを選んでください")}
                let store = reader.web.configuration.websiteDataStore.httpCookieStore
                let cookies:[HTTPCookie] = await withCheckedContinuation { result in
                    store.getAllCookies { list in result.resume(returning:list) }
                }
                guard !m.locked,target == m.profile,sameDownloadOrigin(reader.web.url,url) else {return}
                let host = url.host?.lowercased() ?? ""
                for cookie in cookies {
                    let domain = cookie.domain.lowercased()
                    if host == domain || (domain.hasPrefix(".") && (host.hasSuffix(domain) || host == String(domain.dropFirst()))) {
                        config.httpCookieStorage?.setCookie(cookie)
                    }
                }
            }
            let session = URLSession(configuration:config,delegate:authenticated ? DirectDownload() : nil,delegateQueue:nil)
            defer {session.finishTasksAndInvalidate()}
            let (file,response) = try await session.download(from:url)
            guard (response as? HTTPURLResponse)?.statusCode == 200, response.url?.scheme == "https",
                  !m.locked, target == m.profile else {throw Failure(message:"ダウンロードできません")}
            let name = (response.suggestedFilename ?? url.lastPathComponent) as NSString
            let safe = name.lastPathComponent
            guard !safe.hasPrefix("."), !safe.isEmpty, !safe.contains("/") else { throw Failure(message:"ファイル名を確認してください") }
            let data = m.prefs.data(forKey:"downloads."+target)
            if prefs.flag("ask") || data == nil {
                let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                try FileManager.default.createDirectory(at:folder,withIntermediateDirectories:true)
                let copy = folder.appendingPathComponent(safe)
                try FileManager.default.moveItem(at:file,to:copy)
                m.transfer = Transfer(file:copy)
            } else if let data {
                var stale = false
                let base = try URL(resolvingBookmarkData:data,options:[],relativeTo:nil,bookmarkDataIsStale:&stale)
                let scoped = base.startAccessingSecurityScopedResource()
                defer {if scoped {base.stopAccessingSecurityScopedResource() }}
                let format = DateFormatter()
                format.locale = Locale(identifier:"en_US_POSIX")
                format.dateFormat = "yyyy-MM-dd"
                let parts = format.string(from:Date()).components(separatedBy:"-")
                var sub = prefs.text("pattern").replacingOccurrences(of:"YYYY",with:parts[0]).replacingOccurrences(of:"MM",with:parts[1]).replacingOccurrences(of:"DD",with:parts[2])
                sub = String(sub.filter { $0.isLetter || $0.isNumber || "-_".contains($0) }.prefix(60))
                let dest = sub.isEmpty ? base : base.appendingPathComponent(sub)
                try FileManager.default.createDirectory(at:dest,withIntermediateDirectories:true)
                try FileManager.default.copyItem(at:file,to:dest.appendingPathComponent(safe))
                reader.status = "保存しました　"+safe
            }
        } catch {reader.status=error.localizedDescription}
    }

    var body:some View {
        VStack(spacing:8) {
            if reader.loading { ProgressView().progressViewStyle(.linear) }
            if reader.host.isEmpty && !reader.loading {
                Text("HTTPS の URL を入力して開きます。ファイルの URL を入力して保存することもできます。").font(.footnote).padding()
            }
            WebSurface(web:reader.web)
            if insert == nil && !reader.loading && sameDownloadOrigin(reader.web.url,URL(string:reader.address)) {
                Toggle("今回の保存にこのサイトのログインを使う",isOn:$useLogin).font(.footnote).padding(.horizontal)
            }
            if !reader.status.isEmpty {Text(reader.status).font(.footnote)}
            HStack {
                Button("戻る") {reader.web.goBack()}.disabled(!reader.web.canGoBack)
                Button("進む") {reader.web.goForward()}.disabled(!reader.web.canGoForward)
                Spacer()
                if insert != nil {
                    Button("選択範囲か本文を引用") { Task {await quote()} }.disabled(!canQuote || busy)
                } else {
                    if prefs.flag("browser") {Button("通知に取込") {Task {await quote()}}.disabled(busy || reader.host.isEmpty)}
                    Button("保存") {Task {await save()}}.disabled(busy)
                }
            }.padding(.horizontal)
            HStack {
                TextField("HTTPS URL",text:$reader.address).keyboardType(.URL).autocorrectionDisabled().textInputAutocapitalization(.never)
                    .textFieldStyle(.roundedBorder).onSubmit {reader.open()}
                Button("開く") {reader.open()}.buttonStyle(.borderedProminent)
            }.padding(.horizontal).padding(.bottom,10)
        }.onAppear {
            if reader.address.isEmpty { reader.address = initial.split(whereSeparator:{$0.isWhitespace}).first(where:{$0.hasPrefix("https://")}).map(String.init) ?? "" }
        }.onChange(of:reader.address) { _ in useLogin = false }
        .onChange(of:reader.loading) { _ in useLogin = false }
        .onDisappear { reader.web.stopLoading() }
    }
}

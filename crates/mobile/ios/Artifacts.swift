import SwiftUI
import UIKit
import WebKit

private func version(_ id: String) -> Any? { id.isEmpty ? nil : Int(id).map { $0 as Any } ?? id }

extension Mobile {
    func artifacts() {
        layers.dialog(tr("アーティファクト", of: "page"), width: u(560)) { [self] layer in Shelf(m: self, layer: layer) }
    }

    func editArtifact(_ id: String, fresh: Bool = false, listed: Bool = false) {
        let back = { [self] in if listed { artifacts() } }
        layers.dialog(tr("アーティファクトを編集"), width: u(820), leave: { back(); return true }) { [self] layer in
            Editor(self, id, fresh: fresh) { [self] place in
                layers.close(layer)
                if let place { window.go(place) } else { back() }
            }
        }
    }
}

private struct Shelf: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @State private var find = ""
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("artifacts", ["q": find])) { list in
            VStack(alignment: .leading, spacing: s(3)) {
                HStack(spacing: s(2)) {
                    Entry(find, hint: tr("題名・タスクで絞り込み"), tip: tr("検索"), tag: "artifact-search", icon: "search", clear: true) { find = $0 }
                        .wide()
                    Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("アーティファクトを作る"), tag: "add-artifact", place: { create($0, list.rows("kinds")) })
                }
                if !list.text("empty").isEmpty && list.rows("rows").isEmpty { Quiet(list.text("empty"), size: Size.SM) }
                Limit(high: u(460)) {
                    Scroll {
                        VStack(alignment: .leading, spacing: s(1)) {
                            ForEach(list.rows("rows"), id: \.selfID) { row in
                                ArtifactRow(m: m, row: row, edit: { edit(row.selfID) }) {
                                    m.layers.close(layer)
                                    m.window.go(Place("artifact", row.selfID))
                                }
                            }
                        }
                        .wide()
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifacts")
    }

    private func edit(_ id: String, _ fresh: Bool = false) {
        m.layers.close(layer)
        m.editArtifact(id, fresh: fresh, listed: true)
    }

    private func create(_ at: CGRect, _ kinds: [Record]) {
        m.layers.menu(at, kinds.map { kind in
            Choice(kind.text("name"), kind.text("icon")) { m.act("new_artifact", ["task": nil, "kind": kind.selfID]) { edit($0.selfID, true) } }
        })
    }
}

private struct ArtifactRow: View {
    @ObservedObject var m: Mobile
    let row: Record
    let edit: () -> Void
    let open: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let id = row.selfID
        HStack(spacing: s(2)) {
            Icon(row.text("icon"), size: rem(0.875), tint: C.mutedText)
            VStack(alignment: .leading, spacing: s(0.5)) {
                Txt(row.text("title"), lines: 1)
                Quiet(row.text("meta"), lines: 1)
            }
            .wide()
            HStack(spacing: s(0.5)) {
                Btn(icon: "pencil", fill: .ghost, size: .xs, tip: tr("編集"), tag: "edit:\(id)", run: edit)
                Btn(icon: "file-down", fill: .ghost, size: .xs, tip: tr("ダウンロード", of: "action"), tag: "download:\(id)") { m.downloadArtifact(id) }
                Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("削除"), tag: "delete:\(id)") { m.deleteArtifact(id, row.text("title")) }
            }
        }
        .padding(s(2))
        .press("artifact:\(id)", label: row.text("title"), active: C.secondaryHover, corner: Round.md, hold: { menu($0, id) }, run: open)
    }

    private func menu(_ at: CGRect, _ id: String) {
        m.layers.menu(at, [
            Choice(tr("開く"), "external-link", run: open),
            Choice(tr("編集"), "pencil", run: edit),
            Choice(tr("ダウンロード", of: "action"), "file-down") { m.downloadArtifact(id) },
            .line,
            Choice(tr("削除"), "trash", danger: true) { m.deleteArtifact(id, row.text("title")) },
        ])
    }
}

extension Mobile {
    func downloadArtifact(_ id: String) {
        run { [self] in
            let values = try await send(native("edit", ["kind": "artifact", "id": id])).obj("values")
            export(values.text("title") + ".zip", native("bundle", ["id": id, "stamp": values.text("stamp")]))
        }
    }

    func deleteArtifact(_ id: String, _ title: String, then: @escaping () -> Void = {}) {
        layers.confirm(tr("アーティファクトを削除"), tr("「{title}」を削除します。元に戻せません。", ["title": title]), tr("削除する")) { [self] in
            act("delete_artifact", ["id": id]) { _ in then() }
        }
    }
}

private func encoded(_ url: URL) -> String { URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath ?? "/" }

@MainActor final class Document: ObservableObject {
    @Published var form: Record?
    @Published var values: [String: String] = [:]
    @Published var shown: Record?
    @Published var fault = ""
    @Published var turn = 0
    private let m: Mobile
    private let id: String
    @Published var editing = false
    var toggle = 0
    var direct = false
    weak var web: WKWebView?
    private var quiet = false
    private var directKey: String { "direct:\(id)" }
    private var left = false
    private var key: String { "artifact:\(id)" }

    init(_ m: Mobile, _ id: String) {
        self.m = m
        self.id = id
    }

    func choices(_ key: String) -> [Record] { form?.rows("fields").first { $0.selfID == key }?.rows("choices") ?? [] }
    func name(_ key: String) -> String { choices(key).first { $0.selfID == values[key] ?? "" }?.text("name") ?? "" }

    func set(_ name: String, _ value: String) { values[name] = value }

    func write(_ name: String, _ value: String) {
        set(name, value)
        m.drafts[key] = line(values)
    }

    func forget() { m.drafts[key] = "" }

    func read() async throws {
        let next = try await m.send(native("edit", ["kind": "artifact", "id": id]))
        form = next
        values = next.map("values")
    }

    func resume() async throws {
        try await read()
        let kept = m.drafts[key]
        if !kept.isEmpty { for (name, value) in try parsed(kept) { values[name] = plain(value) } }
    }

    func save() async throws {
        guard let form else { return }
        set("version", "")
        try await m.save(form, values)
        forget()
    }

    func draw() async throws {
        let next = try await m.send(native("page_open", ["id": id, "n": values["version"].flatMap { version($0) }]))
        if shown?.text("mark") != next.text("mark") {
            if !quiet, !(editing && shown?.text("host") == next.text("host")) { turn += 1 }
            shown = next
        }
        quiet = false
        fault = ""
    }

    func body(_ path: String) async throws -> (Record, Data) {
        let file = Folder.cache.appendingPathComponent(UUID().uuidString)
        defer { Folder.remove(file) }
        let said = try await m.send(native("page_body", ["host": shown?.text("host"), "at": path, "path": file.path]))
        return (said, try Data(contentsOf: file))
    }

    func moved(_ edits: Bool) {
        if edits { left = false } else if editing {
            left = true
            m.drafts[directKey] = ""
        }
        if editing != edits { editing = edits }
    }

    func say(_ path: String, _ text: String) async throws -> String {
        let home = m.profile
        let kept = m.drafts[directKey]
        let said = try await m.send(native("page_say", ["host": shown?.text("host"), "at": path, "text": text, "draft": kept.isEmpty ? nil : try parsed(kept)]), home)
        if said["draft"] != nil, !left { try m.keepDraft(home, directKey, (said["draft"] as? Record).map(line) ?? "") }
        if said["copy"] != nil { m.copy(said.text("copy")) }
        if said.flag("wrote") {
            quiet = said.flag("quiet")
            m.run { [m] in try await m.load() }
        }
        return said.text("script")
    }

    func answer(_ web: WKWebView, _ text: String) {
        let path = web.url.map(encoded) ?? "/"
        let play: (String) -> Void = { web.evaluateJavaScript($0) }
        m.run { [self] in
            if sends(text) {
                try await m.traffic(id).hear(text, play)
            } else {
                play(try await say(path, text))
            }
        }
    }

    func open(_ url: URL) {
        m.run { [m] in m.go(try await m.send(native("page_link", ["url": url.absoluteString]))) }
    }
}

struct ArtifactPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let id: String
    @StateObject private var page: Document
    @State private var fault = ""
    @Environment(\.look) private var look

    init(m: Mobile, window: Window, id: String) {
        self.m = m
        self.window = window
        self.id = id
        _page = StateObject(wrappedValue: Document(m, id))
    }

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            tools
            if !(page.values["version"] ?? "").isEmpty { old }
            AskBar(m: m, traffic: m.traffic(id))
            paper
        }
        .task(id: "\(m.stamp)|\(m.profile)|\(id)") { await load() }
        .onChange(of: window.place) { _ in tell() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifact-page")
    }

    private func load() async {
        do {
            try await page.read()
            try await page.draw()
            try await m.traffic(id).look()
            window.entitle(Place("artifact", id), page.values["title"] ?? "")
            m.nameStop(Place("artifact", id), page.values["title"] ?? "")
        } catch {
            guard !Task.isCancelled, !(error is CancellationError) else { return }
            fault = error.localizedDescription
            tell()
        }
    }

    private func tell() {
        guard !fault.isEmpty, window.place == Place("artifact", id) else { return }
        m.fail(fault)
        fault = ""
        if page.form == nil { leave() }
    }

    private func edit() {
        if (page.values["version"] ?? "").isEmpty {
            page.toggle += 1
            page.objectWillChange.send()
        } else {
            page.direct = true
            choose("")
        }
    }

    private func leave() { if !window.move(true) { window.go(Place()) } }

    private var tools: some View {
        HStack(spacing: s(1)) {
            if !(page.values["task"] ?? "").isEmpty {
                Cluster {
                    Btn(page.name("task"), "list-todo", fill: .ghost, size: .s, tag: "artifact-task") { m.go(["go": "task", "id": page.values["task"] ?? ""]) }
                }
            }
            Spacer(minLength: 0)
            Cluster {
                Btn(icon: "pencil", fill: .ghost, size: .s, tip: tr("編集"), tag: "edit-artifact", enabled: m.writes, on: page.editing) { edit() }
                TrafficButton(m: m, traffic: m.traffic(id))
                Btn(icon: "history", fill: .ghost, size: .s, tip: tr("バージョン履歴"), enabled: !page.choices("version").isEmpty, place: versions)
                Btn(icon: "file-down", fill: .ghost, size: .s, tip: tr("ダウンロード", of: "action")) { m.downloadArtifact(id) }
                Btn(icon: "code-xml", fill: .ghost, size: .s, tip: tr("HTML で保存"), tag: "snapshot-artifact", enabled: page.shown != nil) { snapshot() }
                Btn(icon: "trash", fill: .ghost, size: .s, tip: tr("削除")) { m.deleteArtifact(id, page.values["title"] ?? "", then: leave) }
            }
        }
        .padding(.horizontal, 6).padding(.vertical, 6)
    }

    private func snapshot() {
        let title = page.values["title"] ?? ""
        m.run { [m, page] in
            let script = try await m.send(["snapshot": "script"])
            guard let web = page.web else { return }
            web.evaluateJavaScript(script.text("start"), completionHandler: nil)
            for _ in 0..<100 {
                try await Task.sleep(nanoseconds: 300_000_000)
                let answer = try await web.evaluateJavaScript(script.text("poll"), contentWorld: .page) as? String ?? "null"
                if try await m.send(["snapshot": "look", "answer": answer, "title": title]).flag("ready") {
                    m.export(title + ".html", ["snapshot": "write", "answer": answer, "title": title])
                    return
                }
            }
            throw Failure(tr("ページの読み取りが終わりませんでした"))
        }
    }

    private var old: some View {
        HStack(spacing: s(1)) {
            Quiet(page.name("version"), lines: 1).wide()
            Btn(tr("このバージョンに戻す"), "rotate-ccw", fill: .ghost, size: .s, tag: "restore-version") { restore() }
            RemoveX(tr("今のバージョンを表示")) { choose("") }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .bottomLine()
    }

    private func leaf(_ shown: Record, _ clear: Bool, _ inset: UIEdgeInsets) -> some View {
        Paper(page: page, shown: shown, clear: clear, inset: inset)
            .id("\(shown.text("host")).\(clear)")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(clear ? C.veil.opacity(Ground.busy) : .clear)
    }

    @ViewBuilder private var paper: some View {
        if let shown = page.shown {
            let clear = !Look.solid && !shown.text("ground").isEmpty
            GeometryReader { room in
                if #available(iOS 26.0, *) {
                    leaf(shown, clear, spare(EdgeInsets(top: 0, leading: 0, bottom: room.safeAreaInsets.bottom, trailing: 0)))
                        .ignoresSafeArea(.container, edges: .bottom)
                } else { leaf(shown, clear, .zero) }
            }
            .overlay { if !page.fault.isEmpty { Txt(page.fault, color: C.danger, align: .center).padding(s(4)) } }
        } else {
            Spacer(minLength: 0)
        }
    }

    private func versions(_ at: CGRect) {
        m.layers.menu(at, page.choices("version").map { row in
            Choice(row.selfID.isEmpty ? tr("今のバージョン") : row.text("name"), "", row.selfID == page.values["version"]) { choose(row.selfID) }
        })
    }

    private func choose(_ version: String) {
        page.set("version", version)
        m.run { try await page.draw() }
    }

    private func restore() {
        m.run {
            _ = try await m.send(native("restore", ["id": id, "n": page.values["version"].flatMap { version($0) }, "stamp": page.values["stamp"]]))
            try await m.load()
        }
    }

}

private struct Editor: View {
    @ObservedObject private var m: Mobile
    private let id: String
    private let fresh: Bool
    private let close: (Place?) -> Void
    @StateObject private var page: Document
    @State private var focus = Focus()
    @State private var busy = false
    @Environment(\.look) private var look

    init(_ m: Mobile, _ id: String, fresh: Bool, close: @escaping (Place?) -> Void) {
        self.m = m
        self.id = id
        self.fresh = fresh
        self.close = close
        _page = StateObject(wrappedValue: Document(m, id))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(2)) {
                Entry(page.values["title"] ?? "", tip: tr("題名"), tag: "artifact-title", focus: focus, all: true) { page.write("title", $0) }
                Wrap(gap: s(1)) {
                    ForEach(page.choices("format"), id: \.selfID) { kind in
                        Chip(kind.text("name"), page.values["format"] == kind.selfID, tag: "format:\(kind.selfID)") { page.write("format", kind.selfID) }
                    }
                }
            }
            Entry(page.values["body"] ?? "", tip: tr("本文"), tag: "artifact-body", mono: true, lines: 2, high: u(440), size: Size.XS) { page.write("body", $0) }
                .frame(height: u(440))
            Wrap(gap: s(2)) {
                ForEach(page.form?.rows("files") ?? [], id: \.selfID) { file in
                    HStack(spacing: s(1)) {
                        Icon("file", size: rem(0.875), tint: C.mutedText)
                        Quiet(file.text("name"), lines: 1)
                    }
                }
            }
            if !page.fault.isEmpty { Txt(page.fault, color: C.danger).accessibilityIdentifier("fault") }
            HStack(spacing: s(2)) {
                Btn(icon: "external-link", fill: .ghost, tip: tr("保存して開く"), tag: "open-artifact", enabled: !busy) { save(Place("artifact", id)) }
                Btn(icon: "file-down", fill: .ghost, tip: tr("ダウンロード", of: "action"), tag: "download-artifact") { m.downloadArtifact(id) }
                Spacer(minLength: 0)
                Btn(tr("キャンセル"), fill: .ghost, tag: "cancel-artifact") {
                    page.forget()
                    close(nil)
                }
                Btn(tr("保存"), fill: .primary, tag: "save-artifact", busy: busy) { save(nil) }
            }
        }
        .task {
            do {
                try await page.resume()
                if fresh { focus.request() }
            } catch { if !Task.isCancelled { page.fault = error.localizedDescription } }
        }
    }

    private func save(_ place: Place?) {
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do {
                try await page.save()
                close(place)
            } catch { page.fault = error.localizedDescription }
        }
    }
}

private let scheme = "artifact"
private let libraries = ["cdnjs.cloudflare.com", "cdn.jsdelivr.net", "unpkg.com"]
private let port = "window.ipc = { postMessage: (text) => window.webkit.messageHandlers.ipc.postMessage(text) };\n"

@MainActor private final class Leaf: NSObject, WKURLSchemeHandler, WKNavigationDelegate, WKScriptMessageHandler {
    private let page: Document
    private let shown: Record
    private let ground: String
    private var live: Set<ObjectIdentifier> = []
    private var seen: NSKeyValueObservation?
    var turn: Int
    var toggle: Int

    init(_ page: Document, _ shown: Record, _ clear: Bool) {
        self.page = page
        self.shown = shown
        ground = clear ? shown.text("ground") : ""
        turn = page.turn
        toggle = page.toggle
    }

    var start: URL? {
        defer { page.direct = false }
        return URL(string: "\(scheme)://\(shown.text("host"))\(page.direct ? shown.text("edit") : "/")")
    }

    func watch(_ web: WKWebView) {
        seen = web.observe(\.url) { [weak self] web, _ in
            let path = web.url.map(encoded)
            Task { @MainActor in
                guard let self else { return }
                if let path { self.page.moved(path == self.shown.text("edit")) }
            }
        }
    }

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url, url.host == shown.text("host") else {
            urlSchemeTask.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        let key = ObjectIdentifier(urlSchemeTask)
        live.insert(key)
        Task { @MainActor in
            do {
                var (said, data) = try await page.body(encoded(url))
                guard live.remove(key) != nil else { return }
                if !ground.isEmpty, said.text("mime") == "text/html" {
                    data = Data(String(decoding: data, as: UTF8.self).replacingOccurrences(of: ground, with: "body{margin:0;--malakt-ground:1;").utf8)
                }
                let heads = ["Content-Type": said.text("mime") + "; charset=utf-8", "Content-Security-Policy": said.text("policy"), "Cache-Control": "no-store"]
                guard let reply = HTTPURLResponse(url: url, statusCode: said.int("status"), httpVersion: "HTTP/1.1", headerFields: heads) else { return }
                urlSchemeTask.didReceive(reply)
                urlSchemeTask.didReceive(data)
                urlSchemeTask.didFinish()
            } catch {
                guard live.remove(key) != nil else { return }
                urlSchemeTask.didFailWithError(error)
            }
        }
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) { live.remove(ObjectIdentifier(urlSchemeTask)) }

    func userContentController(_ scripts: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let web = message.webView, let said = message.body as? String, said.hasPrefix("data:") else { return }
        page.answer(web, String(said.dropFirst("data:".count)))
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { page.fault = "" }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        let stopped = [(NSURLErrorDomain, NSURLErrorCancelled), ("WebKitErrorDomain", 102)].contains { $0 == ((error as NSError).domain, (error as NSError).code) }
        if !stopped { page.fault = error.localizedDescription }
    }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { webView.reload() }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let url = navigationAction.request.url
        let main = navigationAction.targetFrame?.isMainFrame ?? true
        if url?.scheme == scheme, url?.host == shown.text("host") { return decisionHandler(.allow) }
        if !main { return decisionHandler(["about", "data", "blob"].contains(url?.scheme) ? .allow : .cancel) }
        decisionHandler(.cancel)
        if let url { page.open(url) }
    }
}

private struct Paper: UIViewRepresentable {
    @ObservedObject var page: Document
    let shown: Record
    let clear: Bool
    let inset: UIEdgeInsets

    func makeCoordinator() -> Leaf { Leaf(page, shown, clear) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.defaultWebpagePreferences.allowsContentJavaScript = true
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.setURLSchemeHandler(context.coordinator, forURLScheme: scheme)
        config.userContentController.add(context.coordinator, name: "ipc")
        config.userContentController.addUserScript(WKUserScript(source: port + shown.text("script"), injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        page.web = view
        view.allowsLinkPreview = false
        view.accessibilityIdentifier = "artifact-view"
        if clear {
            view.isOpaque = false
            view.backgroundColor = .clear
            view.scrollView.backgroundColor = .clear
        }
        let stops = ["^http", "^ws", "^ftp", "^file"].map { ["trigger": ["url-filter": $0], "action": ["type": "block"]] }
        let passes = libraries.map { host in
            ["trigger": ["url-filter": "^https://" + host.replacingOccurrences(of: ".", with: "\\.") + "/"], "action": ["type": "ignore-previous-rules"]]
        }
        let rules = String(decoding: (try? JSONSerialization.data(withJSONObject: stops + passes)) ?? Data(), as: UTF8.self)
        let start = context.coordinator.start
        context.coordinator.watch(view)
        WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "ArtifactPage", encodedContentRuleList: rules) { [weak view, page] list, _ in
            guard let view else { return }
            guard let list else {
                page.fault = tr("外部通信を制限できないため表示を中止しました。")
                return
            }
            view.configuration.userContentController.add(list)
            if let start { view.load(URLRequest(url: start)) }
        }
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        if clear { view.overrideUserInterfaceStyle = C.deep ? .dark : .light }
        view.keepClear(inset)
        let leaf = context.coordinator
        if leaf.toggle != page.toggle {
            view.evaluateJavaScript(shown.text("toggle"))
        } else if leaf.turn != page.turn { view.reload() }
        (leaf.toggle, leaf.turn) = (page.toggle, page.turn)
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: Leaf) {
        view.navigationDelegate = nil
        view.stopLoading()
        view.configuration.userContentController.removeScriptMessageHandler(forName: "ipc")
    }
}

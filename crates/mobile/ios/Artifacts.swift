import SwiftUI
import UIKit
import WebKit

extension Mobile {
    func artifacts() {
        layers.dialog("アーティファクト", width: u(560)) { [self] layer in Shelf(m: self, layer: layer) }
    }

    func editArtifact(_ id: String, fresh: Bool = false, listed: Bool = false) {
        let back = { [self] in if listed { artifacts() } }
        layers.dialog("アーティファクトを編集", width: u(820), leave: { back(); return true }) { [self] layer in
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
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("artifacts")) { list in
            VStack(alignment: .leading, spacing: s(3)) {
                Foot { Btn(icon: "plus", fill: .ghost, size: .s, tip: "アーティファクトを作る", tag: "add-artifact", place: { create($0, list.rows("kinds")) }) }
                if list.rows("rows").isEmpty { Quiet(list.text("empty"), size: Size.SM) }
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
                Btn(icon: "pencil", fill: .ghost, size: .xs, tip: "編集", tag: "edit:\(id)", run: edit)
                Btn(icon: "file-down", fill: .ghost, size: .xs, tip: "ダウンロード", tag: "download:\(id)") { m.downloadArtifact(id) }
                Btn(icon: "trash", fill: .ghost, size: .xs, tip: "削除", tag: "delete:\(id)") { m.deleteArtifact(id, row.text("title")) }
            }
        }
        .padding(s(2))
        .press("artifact:\(id)", label: row.text("title"), active: C.secondaryHover, corner: Round.md, hold: { menu($0, id) }, run: open)
    }

    private func menu(_ at: CGRect, _ id: String) {
        m.layers.menu(at, [
            Choice("開く", "external-link", run: open),
            Choice("編集", "pencil", run: edit),
            Choice("ダウンロード", "file-down") { m.downloadArtifact(id) },
            .line,
            Choice("削除", "trash", danger: true) { m.deleteArtifact(id, row.text("title")) },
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
        layers.confirm("アーティファクトを削除", "「\(title)」を削除します。元に戻せません。", "削除する") { [self] in
            act("delete_artifact", ["id": id]) { _ in then() }
        }
    }
}

@MainActor final class Document: ObservableObject {
    @Published var form: Record?
    @Published var values: [String: String] = [:]
    @Published var shown: Record?
    @Published var scripts = false
    @Published var fault = ""
    @Published var turn = 0
    private let m: Mobile
    private let id: String
    private var folder: URL?
    private var key: String { "artifact:\(id)" }

    init(_ m: Mobile, _ id: String) {
        self.m = m
        self.id = id
    }

    func choices(_ key: String) -> [Record] { form?.rows("fields").first { $0.selfID == key }?.rows("choices") ?? [] }
    func name(_ key: String) -> String { choices(key).first { $0.selfID == values[key] ?? "" }?.text("name") ?? "" }
    var parts: [String] { (values["parts"] ?? "").split(separator: ",").map(String.init) }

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
        let made = try Folder.fresh()
        let files = made.appendingPathComponent("files").path
        do {
            let page = try await m.send(native("preview", ["id": id, "values": values, "cache": files]))
            if let folder { Folder.remove(folder) }
            folder = made
            shown = page.with(["cache": files])
            fault = ""
            turn += 1
        } catch {
            Folder.remove(made)
            throw error
        }
    }

    func leave() {
        if let folder { Folder.remove(folder) }
        folder = nil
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
            paper
        }
        .task(id: "\(m.stamp)|\(m.profile)|\(id)") { await load() }
        .onChange(of: window.place) { _ in tell() }
        .onDisappear { page.leave() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifact-page")
    }

    private func load() async {
        do {
            try await page.read()
            try await page.draw()
            window.entitle(Place("artifact", id), page.values["title"] ?? "")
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

    private func leave() { if !window.move(true) { window.go(Place()) } }

    private var tools: some View {
        HStack(spacing: s(0.5)) {
            if !(page.values["task"] ?? "").isEmpty {
                Btn(page.name("task"), "list-todo", fill: .ghost, size: .s, tag: "artifact-task") { m.go(["go": "task", "id": page.values["task"] ?? ""]) }
            }
            Spacer(minLength: 0)
            Btn(icon: "pencil", fill: .ghost, size: .s, tip: "編集", tag: "edit-artifact") { m.editArtifact(id) }
            Btn(icon: "history", fill: .ghost, size: .s, tip: "版の履歴", place: versions)
            Btn(icon: "paperclip", fill: .ghost, size: .s, tip: "ファイルを追加", run: add)
            Btn(icon: "play", fill: .ghost, size: .s, tip: "スクリプトを実行", on: page.scripts) { page.scripts.toggle() }
            Btn(icon: "file-down", fill: .ghost, size: .s, tip: "ダウンロード") { m.downloadArtifact(id) }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "削除") { m.deleteArtifact(id, page.values["title"] ?? "", then: leave) }
        }
        .padding(.horizontal, s(1))
        .frame(minHeight: u(30))
        .bottomLine()
    }

    private var old: some View {
        HStack(spacing: s(1)) {
            Quiet(page.name("version"), lines: 1).wide()
            Btn("この版に戻す", "rotate-ccw", fill: .ghost, size: .s, tag: "restore-version") { restore() }
            RemoveX("今の版を表示") { choose("") }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .bottomLine()
    }

    private func leaf(_ shown: Record, _ clear: Bool, _ inset: UIEdgeInsets) -> some View {
        Paper(document: shown, scripts: page.scripts, clear: clear, inset: inset, fault: { page.fault = $0 })
            .id("\(page.turn).\(page.scripts).\(clear)")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(clear ? C.veil.opacity(Ground.busy) : .clear)
    }

    @ViewBuilder private var paper: some View {
        if let shown = page.shown {
            let clear = !Look.solid && shown.text("html").contains(artifactBodyStyle)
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
            Choice(row.selfID.isEmpty ? "今の版" : row.text("name"), "", row.selfID == page.values["version"]) { choose(row.selfID) }
        })
    }

    private func choose(_ version: String) {
        page.set("version", version)
        m.run { try await page.draw() }
    }

    private func restore() {
        m.run {
            _ = try await m.send(native("restore", ["id": id, "n": Int(page.values["version"] ?? "") ?? 0, "stamp": page.values["stamp"]]))
            try await m.load()
        }
    }

    private func add() {
        Picker.files(m, many: true) { urls in
            m.run {
                for url in urls {
                    let stamp = try await m.send(native("edit", ["kind": "artifact", "id": id])).obj("values").text("stamp")
                    _ = try await m.staged(url) { try await m.send(native("add_asset", ["id": id, "path": $0.path, "stamp": stamp])) }
                }
                try await m.load()
            }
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
                Entry(page.values["title"] ?? "", tip: "題名", tag: "artifact-title", focus: focus, all: true) { page.write("title", $0) }
                Wrap(gap: s(1)) {
                    ForEach(page.choices("format"), id: \.selfID) { kind in
                        Chip(kind.text("name"), page.values["format"] == kind.selfID, tag: "format:\(kind.selfID)") { page.write("format", kind.selfID) }
                    }
                }
            }
            Entry(page.values["body"] ?? "", tip: "本文", tag: "artifact-body", mono: true, lines: 2, high: u(440), size: Size.XS) { page.write("body", $0) }
                .frame(height: u(440))
            if page.values["format"] == "composed" { parts }
            Wrap(gap: s(2)) {
                Select(
                    page.name("task").isEmpty || page.values["task"] == "" ? "タスクなし" : page.name("task"), tag: "artifact-task", tip: "関連タスク",
                    icon: "list-todo", small: true, open: { pick($0, "task") }
                )
                ForEach(page.form?.rows("files") ?? [], id: \.selfID) { file in
                    HStack(spacing: s(1)) {
                        Icon("file", size: rem(0.875), tint: C.mutedText)
                        Quiet(file.text("name"), lines: 1)
                    }
                }
            }
            if !page.fault.isEmpty { Txt(page.fault, color: C.danger).accessibilityIdentifier("fault") }
            HStack(spacing: s(2)) {
                Btn(icon: "external-link", fill: .ghost, tip: "保存して開く", tag: "open-artifact", enabled: !busy) { save(Place("artifact", id)) }
                Btn(icon: "file-down", fill: .ghost, tip: "ダウンロード", tag: "download-artifact") { m.downloadArtifact(id) }
                Spacer(minLength: 0)
                Btn("キャンセル", fill: .ghost, tag: "cancel-artifact") {
                    page.forget()
                    close(nil)
                }
                Btn("保存", fill: .primary, tag: "save-artifact", busy: busy) { save(nil) }
            }
        }
        .task {
            do {
                try await page.resume()
                if fresh { focus.request() }
            } catch { if !Task.isCancelled { page.fault = error.localizedDescription } }
        }
    }

    private var parts: some View {
        Wrap(gap: s(1)) {
            ForEach(page.parts, id: \.self) { part in
                HStack(spacing: s(1)) {
                    Txt(page.choices("parts").first { $0.selfID == part }?.text("name") ?? part, size: Size.XS, lines: 1)
                    RemoveX("部品を外す", tag: "part:\(part)") { page.write("parts", page.parts.filter { $0 != part }.joined(separator: ",")) }
                }
                .padding(.leading, s(2)).panel(C.raised, C.border, Round.md)
            }
            Btn("部品", "plus", fill: .ghost, size: .s, tag: "add-part", place: { at in
                m.layers.menu(at, page.choices("parts").filter { !page.parts.contains($0.selfID) }.map { part in
                    Choice(part.text("name")) { page.write("parts", (page.parts + [part.selfID]).joined(separator: ",")) }
                })
            })
        }
    }

    private func pick(_ at: CGRect, _ key: String) {
        m.layers.menu(at, page.choices(key).map { row in
            Choice(row.text("name"), "", row.selfID == page.values[key]) { page.write(key, row.selfID) }
        })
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

private final class LocalFiles: NSObject, WKURLSchemeHandler, WKNavigationDelegate {
    private let files: [String: Record]
    private let cache: String
    private let fault: (String) -> Void

    init(_ document: Record, _ fault: @escaping (String) -> Void) {
        self.fault = fault
        cache = document.text("cache")
        let policy = [
            "default-src 'none'", "img-src malakt-document: data: blob:", "media-src malakt-document: data: blob:",
            "script-src malakt-document: 'unsafe-inline'", "style-src malakt-document: 'unsafe-inline'", "font-src malakt-document: data:",
            "frame-src malakt-document:", "base-uri 'none'", "form-action 'none'", "worker-src 'none'",
        ].joined(separator: "; ")
        let head = "<meta http-equiv=\"Content-Security-Policy\" content=\"\(policy)\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
        var assets = Dictionary(document.rows("assets").map { ($0.text("name"), $0) }, uniquingKeysWith: { first, _ in first })
        assets["index.html"] = ["data": Data((head + document.text("html")).utf8).base64EncodedString(), "mime": "text/html"]
        files = assets
    }

    private func content(_ file: Record) -> Data? {
        if let slot = Int(file.text("slot")), slot >= 0 {
            return try? Data(contentsOf: URL(fileURLWithPath: cache).appendingPathComponent(String(slot)), options: .mappedIfSafe)
        }
        return Data(base64Encoded: file.text("data"))
    }

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url, url.host == "local", let file = files[String(url.path.dropFirst())], let data = content(file) else {
            urlSchemeTask.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        let mime = file.text("mime").components(separatedBy: ";")[0]
        urlSchemeTask.didReceive(URLResponse(url: url, mimeType: mime, expectedContentLength: data.count, textEncodingName: "utf-8"))
        urlSchemeTask.didReceive(data)
        urlSchemeTask.didFinish()
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {}
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { fault("") }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { fault(error.localizedDescription) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { fault(error.localizedDescription) }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { webView.reload() }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let scheme = navigationAction.request.url?.scheme
        let local = scheme == "about" || scheme == "malakt-document"
        decisionHandler(local && navigationAction.navigationType == .other ? .allow : .cancel)
    }
}

private let artifactBodyStyle = "body{margin:0;background:var(--bg);"

private struct Paper: UIViewRepresentable {
    let document: Record
    let scripts: Bool
    let clear: Bool
    let inset: UIEdgeInsets
    let fault: (String) -> Void

    private var shown: Record {
        clear ? document.with(["html": document.text("html").replacingOccurrences(of: artifactBodyStyle, with: "body{margin:0;")]) : document
    }

    func makeCoordinator() -> LocalFiles { LocalFiles(shown) { text in DispatchQueue.main.async { fault(text) } } }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = scripts
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.setURLSchemeHandler(context.coordinator, forURLScheme: "malakt-document")
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.allowsLinkPreview = false
        view.accessibilityIdentifier = "artifact-view"
        if clear {
            view.isOpaque = false
            view.backgroundColor = .clear
            view.scrollView.backgroundColor = .clear
        }
        let blocks = ["^http", "^ws", "^ftp", "^file"].map { ["trigger": ["url-filter": $0], "action": ["type": "block"]] }
        let rules = String(decoding: (try? JSONSerialization.data(withJSONObject: blocks)) ?? Data(), as: UTF8.self)
        let fault = fault
        WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "OfflineDocument", encodedContentRuleList: rules) { [weak view] list, _ in
            guard let view else { return }
            guard let list else {
                fault("外部通信を制限できないため表示を中止しました。")
                return
            }
            view.configuration.userContentController.add(list)
            if let url = URL(string: "malakt-document://local/index.html") { view.load(URLRequest(url: url)) }
        }
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        if clear { view.overrideUserInterfaceStyle = C.deep ? .dark : .light }
        view.keepClear(inset)
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: LocalFiles) {
        view.navigationDelegate = nil
        view.stopLoading()
    }
}

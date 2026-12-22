import SwiftUI
import UIKit
import WebKit

struct ArtifactsPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("artifacts")) { list in
            VStack(alignment: .leading, spacing: s(2)) {
                HStack(spacing: 0) {
                    Spacer(minLength: 0)
                    Btn("アーティファクトを作る", "plus", fill: .ghost, size: .s, tag: "add-artifact", place: { create($0, list.rows("kinds")) })
                }
                Scroll(fill: true) {
                    VStack(alignment: .leading, spacing: s(1)) {
                        if list.rows("rows").isEmpty { Quiet(list.text("empty"), size: Size.SM) }
                        ForEach(list.rows("rows"), id: \.selfID) { ArtifactRow(m: m, window: window, row: $0) }
                    }
                    .wide()
                }
            }
            .padding(s(3))
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifacts-page")
    }

    private func create(_ at: CGRect, _ kinds: [Record]) {
        m.layers.menu(at, kinds.map { kind in
            Choice(kind.text("name"), kind.text("icon")) {
                m.act("new_artifact", ["task": nil, "kind": kind.selfID]) { done in
                    m.naming = done.selfID
                    window.go(Place("artifact", done.selfID))
                }
            }
        })
    }
}

private struct ArtifactRow: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    let row: Record

    var body: some View {
        let id = row.selfID
        HStack(spacing: s(2)) {
            Icon(row.text("icon"), size: rem(0.875), tint: C.mutedText)
            VStack(alignment: .leading, spacing: s(0.5)) {
                Txt(row.text("title"), lines: 1)
                Quiet(row.text("meta"), lines: 1)
            }
            .wide()
            HStack(spacing: 0) {
                Btn(icon: "pencil", fill: .ghost, size: .s, tip: "編集", tag: "edit:\(id)") { change(id) }
                Btn(icon: "file-down", fill: .ghost, size: .s, tip: "ダウンロード", tag: "download:\(id)") { m.downloadArtifact(id) }
                Btn(icon: "trash", fill: .ghost, size: .s, tip: "削除", tag: "delete:\(id)") { m.deleteArtifact(id, row.text("title")) }
            }
        }
        .padding(s(2))
        .press("artifact:\(id)", label: row.text("title"), active: C.accent, corner: Round.md, hold: { menu($0, id) }) { window.go(Place("artifact", id)) }
    }

    private func change(_ id: String) {
        m.naming = id
        window.go(Place("artifact", id))
    }

    private func menu(_ at: CGRect, _ id: String) {
        m.layers.menu(at, [
            Choice("開く", "external-link") { window.go(Place("artifact", id)) },
            Choice("編集", "pencil") { change(id) },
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
    @Published var editing = false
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

    func set(_ name: String, _ value: String) {
        values[name] = value
        if editing { m.drafts[key] = line(values) }
    }

    func done() {
        m.drafts[key] = ""
        editing = false
        fault = ""
    }

    func open() async throws {
        let next = try await m.send(native("edit", ["kind": "artifact", "id": id]))
        let kept = m.drafts[key]
        form = next
        values = next.map("values")
        if !kept.isEmpty {
            for (name, value) in try parsed(kept) { values[name] = plain(value) }
            editing = true
        }
        try await draw()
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
    @State private var focus = Focus()
    @State private var busy = false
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
            if page.editing {
                editor
            } else {
                tools
                if !(page.values["version"] ?? "").isEmpty { old }
                paper
            }
        }
        .task(id: "\(m.stamp)|\(m.profile)|\(id)") { await load() }
        .onDisappear { page.leave() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("artifact-page")
    }

    private func load() async {
        guard !page.editing else { return }
        do {
            try await page.open()
            window.title = page.values["title"] ?? ""
            if m.naming == id {
                m.naming = ""
                page.editing = true
                focus.request()
            }
        } catch {
            guard !Task.isCancelled, !(error is CancellationError) else { return }
            m.fail(error.localizedDescription)
            if page.form == nil { window.go(Place("artifacts")) }
        }
    }

    private var tools: some View {
        HStack(spacing: s(0.5)) {
            if !(page.values["task"] ?? "").isEmpty {
                Btn(page.name("task"), "list-todo", fill: .ghost, size: .s, tag: "artifact-task") { m.go(["go": "task", "id": page.values["task"] ?? ""]) }
            }
            Spacer(minLength: 0)
            Btn(icon: "pencil", fill: .ghost, size: .s, tip: "編集", tag: "edit-artifact") { page.editing = true }
            Btn(icon: "history", fill: .ghost, size: .s, tip: "版の履歴", place: versions)
            Btn(icon: "paperclip", fill: .ghost, size: .s, tip: "ファイルを追加", run: add)
            Btn(icon: "play", fill: .ghost, size: .s, tip: "スクリプトを実行", on: page.scripts) { page.scripts.toggle() }
            Btn(icon: "file-down", fill: .ghost, size: .s, tip: "ダウンロード") { m.downloadArtifact(id) }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "削除") {
                m.deleteArtifact(id, page.values["title"] ?? "") { window.go(Place("artifacts")) }
            }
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

    @ViewBuilder private var paper: some View {
        if let shown = page.shown {
            Paper(document: shown, scripts: page.scripts, fault: { page.fault = $0 })
                .id("\(page.turn).\(page.scripts)")
                .overlay { if !page.fault.isEmpty { Txt(page.fault, color: C.danger, align: .center).padding(s(4)) } }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            Spacer(minLength: 0)
        }
    }

    private var editor: some View {
        VStack(spacing: 0) {
            Scroll(fill: true) {
                VStack(alignment: .leading, spacing: s(2)) {
                    Entry(page.values["title"] ?? "", tip: "タイトル", tag: "artifact-title", focus: focus, all: true) { page.set("title", $0) }
                    Wrap(gap: s(1)) {
                        ForEach(page.choices("format"), id: \.selfID) { kind in
                            Chip(kind.text("name"), page.values["format"] == kind.selfID, tag: "format:\(kind.selfID)") { page.set("format", kind.selfID) }
                        }
                    }
                    Select(
                        page.name("task").isEmpty || page.values["task"] == "" ? "タスクなし" : page.name("task"), tag: "artifact-task", tip: "関連タスク",
                        icon: "list-todo", small: true, open: { pick($0, "task") }
                    )
                    if page.values["format"] == "composed" { parts }
                    Entry(page.values["body"] ?? "", tip: "本文", tag: "artifact-body", mono: true, lines: 14, size: Size.XS) { page.set("body", $0) }
                    ForEach(page.form?.rows("files") ?? [], id: \.selfID) { file in
                        HStack(spacing: s(2)) {
                            Icon("file", size: rem(0.875), tint: C.mutedText)
                            Quiet(file.text("name"), lines: 1)
                        }
                    }
                    if !page.fault.isEmpty { Txt(page.fault, size: Size.SM, color: C.danger) }
                }
                .wide()
                .padding(s(3))
            }
            HStack(spacing: s(2)) {
                Spacer(minLength: 0)
                Btn("キャンセル", fill: .ghost, tag: "cancel-artifact") { cancel() }
                Btn("保存", fill: .primary, tag: "save-artifact", busy: busy) { save() }
            }
            .padding(s(3))
            .topLine()
        }
    }

    private var parts: some View {
        Wrap(gap: s(1)) {
            ForEach(page.parts, id: \.self) { part in
                HStack(spacing: s(1)) {
                    Txt(page.choices("parts").first { $0.selfID == part }?.text("name") ?? part, size: Size.XS, lines: 1)
                    RemoveX("部品を外す", tag: "part:\(part)") { page.set("parts", page.parts.filter { $0 != part }.joined(separator: ",")) }
                }
                .padding(.leading, s(2)).panel(C.background, C.border, Round.md)
            }
            Btn("部品", "plus", fill: .ghost, size: .s, tag: "add-part", place: { at in
                m.layers.menu(at, page.choices("parts").filter { !page.parts.contains($0.selfID) }.map { part in
                    Choice(part.text("name")) { page.set("parts", (page.parts + [part.selfID]).joined(separator: ",")) }
                })
            })
        }
    }

    private func pick(_ at: CGRect, _ key: String) {
        m.layers.menu(at, page.choices(key).map { row in
            Choice(row.text("name"), "", row.selfID == page.values[key]) { page.set(key, row.selfID) }
        })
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

    private func save() {
        guard let form = page.form else { return }
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do {
                page.set("version", "")
                try await m.save(form, page.values)
                page.done()
                await load()
            } catch { page.fault = error.localizedDescription }
        }
    }

    private func cancel() {
        page.editing = false
        page.fault = ""
        Task { @MainActor in await load() }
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

private struct Paper: UIViewRepresentable {
    let document: Record
    let scripts: Bool
    let fault: (String) -> Void

    func makeCoordinator() -> LocalFiles { LocalFiles(document) { text in DispatchQueue.main.async { fault(text) } } }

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

    func updateUIView(_ view: WKWebView, context: Context) {}

    static func dismantleUIView(_ view: WKWebView, coordinator: LocalFiles) {
        view.navigationDelegate = nil
        view.stopLoading()
    }
}

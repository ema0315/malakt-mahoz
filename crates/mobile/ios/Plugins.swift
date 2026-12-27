import SwiftUI
import UniformTypeIdentifiers

private func encoded(_ value: Record) throws -> String { String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self) }

extension Mobile {
    fileprivate func approvePlugin(_ row: Record, enable: @escaping () -> Void) {
        layers.dialog("\(row.text("name")) \(row.text("version"))") { [self] layer in
            VStack(alignment: .leading, spacing: s(4)) {
                PluginAbout(row: row)
                Foot {
                    Btn(tr("キャンセル"), fill: .ghost, tag: "plugin-approve-cancel") { self.layers.close(layer) }
                    Btn(tr("有効にする"), "puzzle", fill: .primary, tag: "plugin-approve") {
                        self.layers.close(layer)
                        enable()
                    }
                }
            }
        }
    }

    func askPlugin(_ id: String) {
        run { [self] in
            let shown = try await send(native("plugin", ["command": "list", "values": Record()]))
            guard let row = shown.rows("packages").first(where: { $0.selfID == id }) else { throw Failure(tr("プラグインが見つかりません")) }
            approvePlugin(row) { [self] in
                run { [self] in
                    _ = try await send(native("plugin", ["command": "enable", "values": ["id": id]]))
                    Words.load()
                    try await load()
                }
            }
        }
    }
}

struct Plugins: View {
    @ObservedObject var m: Mobile
    @State private var catalog: Record?
    @State private var busy = false
    @State private var fault = ""
    @State private var renewing = ""
    @Environment(\.answers) private var answers

    private var listed: Record? { catalog ?? answers.flatMap { $0.kept[$0.key(m.profile, Answers.plugins)] } }

    private func keep(_ reply: Record) {
        catalog = reply
        if let answers { answers.kept[answers.key(m.profile, Answers.plugins)] = reply }
    }

    var body: some View {
        let catalog = listed
        return VStack(alignment: .leading, spacing: s(3)) {
            if let catalog {
                VStack(alignment: .leading, spacing: s(1)) {
                    ForEach(catalog.rows("packages"), id: \.selfID) { row in line(row) }
                    if catalog.rows("packages").isEmpty { Quiet(tr("プラグインはありません。"), size: Size.SM).padding(.horizontal, s(2)) }
                }
            }
            ForEach(catalog?.strings("problems") ?? [], id: \.self) { Txt($0, color: C.danger) }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
            Wrap {
                Btn(tr("読み直す"), "refresh-cw", tag: "plugins-reload", busy: busy) { work("list", then: { m.say(tr("プラグインを読み直しました")) }) }
                Btn(tr("追加"), "plus", tag: "plugin-add", enabled: !busy, more: true, place: { rect in
                    m.layers.menu(rect, [
                        Choice("URL", "link", run: askURL), Choice(tr("フォルダー"), "folder-open") { pick(folder: true) }, Choice("ZIP", "file-archive") { pick(folder: false) },
                    ])
                })
            }
            let folders = catalog?.rows("folders") ?? []
            if !folders.isEmpty { PluginFolders(folders: folders, busy: busy) { work($0, $1) }.id(folders.count) }
        }
        .task(id: m.profile) { work("list") }
    }

    private func line(_ row: Record) -> some View {
        let name = row.text("name")
        return Tucked {
            Icon("puzzle", size: rem(1), tint: C.mutedText)
            HStack(spacing: s(2)) {
                Txt(name, lines: 1)
                Quiet(row.text("version"), size: Size.SM, lines: 1).fixedSize()
                if !row.text("changed").isEmpty {
                    Txt(tr("変更あり"), size: Size.SM, color: C.danger, lines: 1).fixedSize()
                        .tap("plugin-changed:\(row.selfID)", more: "", hold: { m.layers.tip(row.text("changed"), $0) }, at: { m.layers.tip(row.text("changed"), $0) })
                }
            }
            .wide()
        } tail: {
            HStack(spacing: s(2)) {
                if !row.rows("fields").isEmpty {
                    Btn(icon: "sliders-horizontal", fill: .ghost, size: .xs, tip: tr("{name} の設定", ["name": name]), tag: "plugin-settings:\(row.selfID)") { settings(row) }
                }
                if row.flag("online") {
                    Btn(icon: "refresh-cw", fill: .ghost, size: .xs, tip: tr("更新"), tag: "plugin-update:\(row.selfID)", enabled: !busy || renewing == row.selfID, busy: renewing == row.selfID) { renew(row) }
                }
                Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: tr("{name} の操作", ["name": name]), tag: "plugin-menu:\(row.selfID)", place: { m.layers.menu($0, choices(row)) })
            }
            OnOff(row.flag("enabled"), tip: name, tag: "plugin-switch:\(row.selfID)", enabled: !busy) { on in
                if on { m.approvePlugin(row) { work("enable", ["id": row.selfID]) } } else { work("disable", ["id": row.selfID]) }
            }
        }
        .padding(.horizontal, s(2))
    }

    private func choices(_ row: Record) -> [Choice] {
        var made = row.rows("commands").filter { $0.text("export") == "command" && $0.text("on") == "workspace" }.map { command in
            Choice(command.text("name"), PluginLine.icon(command)) {
                guard let catalog = listed else { return }
                m.layers.dialog(command.text("name")) { layer in PluginRun(m: m, layer: layer, catalog: catalog, plugin: row, command: command) }
            }
        }
        made.append(Choice(tr("詳細"), "info") {
            m.layers.dialog("\(row.text("name")) \(row.text("version"))") { _ in
                VStack(alignment: .leading, spacing: s(4)) { PluginAbout(row: row) }.wide().accessibilityElement(children: .contain).accessibilityIdentifier("plugin-about")
            }
        })
        if row.selfID != "bundled" {
            made.append(Choice.line)
            made.append(Choice(tr("削除"), "trash", danger: true) {
                m.layers.confirm(tr("プラグインを削除"), tr("「{name}」と設定を削除します。元に戻せません。", ["name": row.text("name")]), tr("削除する")) { work("remove", ["id": row.selfID]) }
            })
        }
        return made
    }

    private func settings(_ row: Record) {
        m.layers.dialog(tr("{name} の設定", ["name": row.text("name")])) { _ in
            PluginSettings(m: m, plugin: row) { values, old in
                let reply = try await m.send(native("plugin", ["command": "save", "values": ["id": row.selfID, "settings": try encoded(values), "original": try encoded(old)] as Record]))
                keep(reply)
                try await m.load()
            }
        }
    }

    private func pick(folder: Bool) {
        Picker.files(m, folder ? [.folder] : [.zip], folder: folder) { urls in
            guard let url = urls.first else { return }
            if folder {
                let open = url.startAccessingSecurityScopedResource()
                work("install", ["path": url.path], end: { if open { url.stopAccessingSecurityScopedResource() } })
            } else {
                run { try await m.staged(url) { file in try await change("install", ["path": file.path]) } }
            }
        }
    }

    private func askURL() {
        m.layers.dialog(tr("URL から追加")) { layer in
            PluginURL(layer: layer) { url, version in
                guard let reply = try await change("fetch", ["url": url, "version": version]), !layer.leaving else { return }
                m.layers.close(layer)
                offer(reply)
            }
        }
    }

    private func renew(_ row: Record) {
        guard !busy else { return }
        renewing = row.selfID
        run {
            defer { renewing = "" }
            if let reply = try await change("fetch", ["id": row.selfID]) { offer(reply) }
        }
    }

    private func offer(_ reply: Record) {
        let offer = reply.obj("offer")
        guard !offer.isEmpty else { return m.say(reply.text("notice")) }
        let before = offer.text("before")
        let title = before.isEmpty ? "\(offer.text("name")) \(offer.text("version"))" : "\(offer.text("name")) \(before) → \(offer.text("version"))"
        m.layers.dialog(title) { layer in
            PluginOffer(m: m, layer: layer, offer: offer) {
                guard let reply = try await change("keep", ["id": offer.selfID]) else { return }
                m.layers.close(layer)
                m.say(reply.text("notice"))
            }
        }
    }

    @discardableResult
    private func change(_ command: String, _ values: Record) async throws -> Record? {
        let target = m.profile
        let reply = try await m.send(native("plugin", ["command": command, "values": values]), target)
        guard m.profile == target, !m.locked else { return nil }
        keep(reply)
        if command == "list" || command == "fetch" { return reply }
        Words.load()
        try await m.load()
        return reply
    }

    private func work(_ command: String, _ values: Record = [:], end: @escaping () -> Void = {}, then: @escaping () -> Void = {}) {
        run {
            defer { end() }
            try await change(command, values)
            then()
        }
    }

    private func run(_ block: @escaping @MainActor () async throws -> Void) {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        Task {
            defer { busy = false }
            do { try await block() } catch is CancellationError {} catch { fault = error.localizedDescription }
        }
    }
}

private struct PluginFolders: View {
    let folders: [Record]
    let busy: Bool
    let change: (String, Record) -> Void
    @State private var path = ""

    private var typed: String { path.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            FieldLabel(tr("PC のフォルダー"))
            ForEach(folders, id: \.pluginPath) { folder in line(folder) }
            HStack(spacing: s(1)) {
                Entry(path, hint: "~/", tip: tr("フォルダーを追加"), tag: "plugin-folder-path", small: true, mono: true, done: add) { path = $0 }
                Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("フォルダーを追加"), tag: "plugin-folder-add", enabled: !typed.isEmpty && !busy, run: add)
            }
        }
    }

    private func line(_ folder: Record) -> some View {
        let at = folder.pluginPath
        let standard = folder.text("from") == "default"
        let on = folder.flag("on")
        return HStack(spacing: s(2)) {
            Txt(at, color: on ? C.foreground : C.mutedText, mono: true, lines: 1).wide()
            if standard { Quiet(tr("標準"), size: Size.XS, lines: 1).fixedSize() }
            if standard && !on {
                Btn(icon: "plus", fill: .ghost, size: .xs, tip: tr("追加"), tag: "plugin-default-add", enabled: !busy) { change("default_folder", ["on": "true"]) }
            } else if folder.text("from") != "env" {
                Btn(icon: "x", fill: .ghost, size: .xs, tip: tr("外す"), tag: "plugin-folder-remove:\(at)", enabled: !busy) {
                    if standard { change("default_folder", ["on": "false"]) } else { change("remove_folder", ["path": at]) }
                }
            }
        }
        .frame(minHeight: s(8))
    }

    private func add() {
        if !typed.isEmpty { change("add_folder", ["path": typed]) }
    }
}

private struct PluginURL: View {
    let layer: DialogLayer
    let fetch: (String, String) async throws -> Void
    @Environment(\.layers) private var layers
    @State private var url = ""
    @State private var version = ""
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(1)) {
                FieldLabel("URL")
                Entry(url, hint: "https://", tip: "URL", tag: "plugin-url", kind: .URL, done: run) { url = $0 }
            }
            VStack(alignment: .leading, spacing: s(1)) {
                FieldLabel(tr("バージョン"))
                Entry(version, hint: tr("最新"), tip: tr("バージョン"), tag: "plugin-version", kind: .URL, done: run) { version = $0 }
            }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                Btn(tr("キャンセル"), fill: .ghost, tag: "plugin-url-cancel") { layers?.close(layer) }
                Btn(tr("取得"), "download", fill: .primary, tag: "plugin-url-fetch", enabled: !url.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, busy: busy, run: run)
            }
        }
        .holds(layer, !url.isEmpty || !version.isEmpty)
    }

    private func run() {
        let typed = url.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !busy, !typed.isEmpty else { return }
        busy = true
        fault = ""
        Task {
            defer { busy = false }
            do { try await fetch(typed, version.trimmingCharacters(in: .whitespacesAndNewlines)) } catch is CancellationError {} catch { fault = error.localizedDescription }
        }
    }
}

private struct PluginOffer: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let offer: Record
    let keep: () async throws -> Void
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(4)) {
            HStack(alignment: .top, spacing: s(2)) {
                Icon("triangle-exclamation-point", size: rem(1), tint: C.warning)
                Txt(tr("ネット上のプラグインです。入手元を信頼できるときだけ追加してください")).frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(s(3))
            .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.warning.opacity(0.16)))
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("plugin-warning")
            VStack(alignment: .leading, spacing: s(2)) {
                PluginLine(icon: "link", text: offer.text("url"), mono: true)
                if !offer.text("landed").isEmpty { PluginLine(icon: "corner-down-right", text: offer.text("landed"), mono: true) }
                PluginLine(icon: "tag", text: offer.text("revision"), mono: true)
            }
            if !offer.text("description").isEmpty { Txt(offer.text("description")) }
            PluginLines(plugin: offer)
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                Btn(tr("キャンセル"), fill: .ghost, tag: "plugin-keep-cancel") { m.layers.close(layer) }
                Btn(offer.text("before").isEmpty ? tr("追加する") : tr("更新する"), "puzzle", fill: .primary, tag: "plugin-keep", busy: busy, run: run)
            }
        }
    }

    private func run() {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        Task {
            defer { busy = false }
            do { try await keep() } catch is CancellationError {} catch { fault = error.localizedDescription }
        }
    }
}

private struct PluginLine: View {
    let icon: String
    let text: String
    var mono = false
    var added = false

    static func icon(_ command: Record) -> String {
        ["command": "mouse-pointer-click", "field": "file-text", "column": "columns-3", "tool": "wrench"][command.text("export")] ?? "puzzle"
    }

    static func told(_ command: Record) -> String {
        switch command.text("export") {
        case "field": return tr("タスクの詳細に欄「{name}」", ["name": command.text("name")])
        case "column": return tr("タスクの一覧に列「{name}」", ["name": command.text("name")])
        case "tool": return tr("AI と MCP にツール「{name}」", ["name": command.selfID])
        default: return tr("{place}のメニューに「{name}」", ["place": command.text("on") == "workspace" ? tr("ワークスペース") : tr("タスク"), "name": command.text("name")])
        }
    }

    var body: some View {
        HStack(spacing: s(2)) {
            Icon(icon, size: rem(1), tint: C.mutedText)
            Txt(text, color: added ? C.danger : nil, mono: mono).frame(maxWidth: .infinity, alignment: .leading)
            if added { Txt(tr("追加", of: "permission"), color: C.danger, lines: 1).fixedSize() }
        }
    }
}

private struct PluginLines: View {
    let plugin: Record
    var commands = true

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            if commands {
                ForEach(plugin.rows("extras"), id: \.pluginName) { row in PluginLine(icon: row.text("icon"), text: row.text("name")) }
            }
            ForEach(plugin.rows("permissions"), id: \.selfID) { row in PluginLine(icon: row.selfID.hasPrefix("net:") ? "globe" : row.selfID == "write" ? "pencil" : "eye", text: row.text("name"), added: row.flag("added")) }
            if commands {
                ForEach(plugin.rows("commands").map { $0.with(["key": $0.text("export") + "." + $0.selfID]) }, id: \.pluginKey) { command in
                    PluginLine(icon: PluginLine.icon(command), text: PluginLine.told(command))
                }
            }
        }
    }
}

private extension Dictionary where Key == String, Value == Any {
    var pluginKey: String { text("key") }
    var pluginPath: String { text("path") }
    var pluginName: String { text("name") }
}

private struct PluginSettings: View {
    @ObservedObject var m: Mobile
    let plugin: Record
    let save: (Record, Record) async throws -> Void
    @State private var values: Record
    @State private var kept: Record
    @State private var last: Task<Void, Never>?
    @State private var fault = ""

    init(m: Mobile, plugin: Record, save: @escaping (Record, Record) async throws -> Void) {
        self.m = m
        self.plugin = plugin
        self.save = save
        _values = State(initialValue: plugin.obj("settings"))
        _kept = State(initialValue: plugin.obj("settings"))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(spacing: s(2)) {
                ForEach(plugin.rows("fields"), id: \.selfID) { field in
                    HStack(spacing: s(3)) {
                        Txt(field.text("name")).wide()
                        control(field)
                    }
                    .frame(minHeight: 32)
                }
            }
            if !fault.isEmpty { Txt(fault, color: C.danger) }
        }
    }

    @ViewBuilder private func control(_ field: Record) -> some View {
        let id = field.selfID
        let name = field.text("name")
        if field.flag("toggle") {
            OnOff(values.flag(id), tip: name, tag: "plugin-field:\(id)") { put(id, $0) }
        } else if !field.strings("options").isEmpty {
            Plain(values.text(id), "chevron-down", tag: "plugin-field:\(id)", tip: name) { rect in
                m.layers.menu(rect, field.strings("options").map { option in Choice(option, "", option == values.text(id)) { put(id, option) } })
            }
        } else {
            Typed(values.text(id), tip: name, tag: "plugin-field:\(id)") { put(id, $0) }.frame(width: 240)
        }
    }

    private func put(_ id: String, _ value: Any) {
        let next = values.with([id: value])
        let before = last
        values = next
        last = Task {
            await before?.value
            do {
                try await save(next, kept)
                kept = next
                fault = ""
            } catch {
                values = kept
                fault = error.localizedDescription
            }
        }
    }
}

private struct PluginRun: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let catalog: Record
    let plugin: Record
    let command: Record
    @State private var target = ""
    @State private var output = ""
    @State private var fault = ""
    @State private var busy = false

    private var rows: [Record] { catalog.rows("workspace") }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            PluginLines(plugin: plugin, commands: false)
            Select(
                rows.first { $0.selfID == target }?.text("name") ?? tr("未選択"), tag: "plugin-target", tip: tr("ワークスペース"),
                icon: "folder", wide: true
            ) { rect in
                m.layers.menu(rect, rows.map { row in Choice(row.text("name"), "", row.selfID == target) { target = row.selfID } })
            }
            if !output.isEmpty { Output(output) }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                if !output.isEmpty { Btn(tr("コピー"), "copy", fill: .ghost, tag: "plugin-copy") { m.copy(output, tr("コピーしました")) } }
                Btn(tr("実行"), "play", fill: .primary, tag: "plugin-run", enabled: !target.isEmpty, busy: busy, run: run)
            }
        }
    }

    private func run() {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        output = ""
        Task {
            defer { busy = false }
            do {
                let values: Record = ["id": plugin.selfID, "command": command.selfID, "export": command.text("export"), "target": target]
                let reply = try await m.send(native("plugin", ["command": "run", "values": values]))
                output = reply.text("output")
                if output.isEmpty { m.say(tr("実行しました")) }
                try await m.load()
            } catch { fault = error.localizedDescription }
        }
    }
}

struct PluginFields: View {
    @ObservedObject var m: Mobile
    let id: String
    let plugin: Record
    @State private var busy = ""

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            ForEach(plugin.rows("fields"), id: \.selfID) { field in
                VStack(alignment: .leading, spacing: s(1)) {
                    FieldLabel(field.text("name"))
                    if !field.text("fault").isEmpty { Txt(field.text("fault"), color: C.danger) }
                    else { Reading(m, screen("prose", ["text": field.text("markdown")])) { shown in Prose(m, shown.rows("blocks")) } }
                }
            }
            if !plugin.rows("actions").isEmpty {
                Wrap {
                    ForEach(plugin.rows("actions"), id: \.selfID) { action in
                        Btn(action.text("name"), "puzzle", size: .s, tag: "plugin-action:\(action.selfID)", enabled: busy.isEmpty, busy: busy == action.selfID) { run(action) }
                    }
                }
            }
        }
    }

    private func run(_ action: Record) {
        guard busy.isEmpty else { return }
        busy = action.selfID
        m.run {
            defer { busy = "" }
            let values: Record = ["id": plugin.selfID, "command": action.selfID, "export": "command", "target": id]
            let reply = try await m.send(native("plugin", ["command": "run", "values": values]))
            let notice = reply.text("notice")
            if reply.text("copy").isEmpty { m.say(notice.isEmpty ? tr("実行しました") : notice) } else { m.copy(reply.text("copy"), notice.isEmpty ? tr("コピーしました") : notice) }
            try await m.load()
        }
    }
}

struct Tucked<Head: View, Tail: View>: View {
    @ViewBuilder let head: () -> Head
    @ViewBuilder let tail: () -> Tail

    var body: some View {
        Shared(gap: s(2), least: roomy(u(96))) {
            HStack(spacing: s(2)) { head() }
            HStack(spacing: s(2)) { tail() }
        }
        .frame(minHeight: u(36))
    }
}

private struct PluginAbout: View {
    let row: Record

    var body: some View {
        if !row.text("description").isEmpty { Txt(row.text("description")) }
        PluginLines(plugin: row)
        if !row.text("folder").isEmpty { Txt(row.text("folder"), size: Size.XS, color: C.mutedText, mono: true) }
    }
}

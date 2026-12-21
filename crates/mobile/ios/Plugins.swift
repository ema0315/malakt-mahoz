import SwiftUI
import UniformTypeIdentifiers

struct PluginsScreen: View {
    @ObservedObject var m: Mobile
    let folders:Bool
    @State private var catalog:Record = [:]
    @State private var busy = false
    @State private var status = ""
    @State private var picking = false
    @State private var folderPicker = false
    @State private var selection = ""
    @State private var command = ""
    @State private var target = ""
    @State private var args = ""
    @State private var settings:Record = [:]
    @State private var confirm = false
    @State private var removing = false
    @State private var enable = false

    private var package:Record { catalog.rows("packages").first(where:{ $0.selfID == selection }) ?? [:] }
    private var commands:[Record] { package.rows("commands") }
    private func key(_ c:Record) -> String { c.text("export")+"."+c.selfID }
    private var operation:Record { commands.first(where:{key($0)==command}) ?? [:] }
    private var options:[Record] { catalog.rows(operation.text("on")) }

    private func select(_ id:String) {
        selection = id
        settings = package.record("settings")
        command = commands.first.map(key) ?? ""
        target = options.first?.selfID ?? ""
        args = ""
    }

    private func perform(_ action:String,url:URL? = nil) {
        guard !busy, !m.locked else { return }
        let targetProfile = m.profile
        busy = true
        Task {
            let scoped = url?.startAccessingSecurityScopedResource() == true
            defer {
                if scoped { url?.stopAccessingSecurityScopedResource() }
                busy = false
            }
            do {
                var v = ["id":selection,"target":target,"command":operation.selfID,"export":operation.text("export"),"args":args]
                if action == "save" { v["original"] = String(decoding:try JSONSerialization.data(withJSONObject:package.record("settings")),as:UTF8.self); v["settings"] = String(decoding:try JSONSerialization.data(withJSONObject:settings),as:UTF8.self) }
                if let url { v["path"] = url.path }
                let next = try await m.send("native",["action":"plugin","command":action,"values":v],target:targetProfile)
                guard !m.locked,targetProfile == m.profile else {return}
                catalog = next
                status = ["save":"保存しました","install":"追加しました","remove":"削除しました","run":"実行しました"][action] ?? ""
                if action == "install" { select(catalog.rows("packages").last?.selfID ?? "") }
                if action == "list" || action == "remove" { select(catalog.rows("packages").first?.selfID ?? "") }
                if action != "list" { m.refresh() }
            } catch { status = error.localizedDescription }
        }
    }

    @ViewBuilder private func setting(_ field:Record) -> some View {
        let id = field.selfID
        let name = field.text("name")
        let value = Binding<String>(get:{settings.text(id)},set:{settings[id]=$0})
        if field.flag("toggle") {
            Toggle(name,isOn:Binding(get:{settings.flag(id)},set:{settings[id]=$0}))
        } else if !field.strings("options").isEmpty {
            Picker(name,selection:value) {
                ForEach(field.strings("options"),id:\.self) { Text($0).tag($0) }
            }
        } else { TextField(name,text:value) }
    }

    private var actions:some View {
        Section("手動で実行") {
            Picker("操作",selection:$command) {
                ForEach(commands.indices,id:\.self) { i in Text(commands[i].text("name")).tag(key(commands[i])) }
            }.onChange(of:command) { _ in target = options.first?.selfID ?? ""; args = "" }
            Picker(operation.text("on") == "workspace" ? "ワークスペース" : "タスク",selection:$target) {
                ForEach(options,id:\.selfID) { row in Text(row.text("name")).tag(row.selfID) }
            }
            if operation.text("export") == "tool" {
                Text(operation.text("input")).font(.caption)
                TextField("引数の JSON（空欄で選択タスク）",text:$args).textInputAutocapitalization(.never).autocorrectionDisabled()
            }
            Button("権限を確認して実行") { confirm = true }.disabled((target.isEmpty && (operation.text("export") != "tool" || args.isEmpty)) || command.isEmpty)
        }
    }

    var body:some View {
        Form {
            Section("端末内のプラグイン") {
                Picker("プラグイン",selection:Binding(get:{selection},set:{select($0)})) {
                    ForEach(catalog.rows("packages"),id:\.selfID) { row in Text(row.text("name")).tag(row.selfID) }
                }
                Text(package.text("folder")+"　"+package.text("version"))
                Text(package.text("description"))
                Text(package.strings("permissions").joined(separator:"\n")).font(.caption)
            }
            if folders {
                Section("フォルダーを取り込む") {
                    Text("フォルダーまたは ZIP を選ぶと、plugin.toml と指定された Wasm をこのプロファイルに取り込みます。有効にする前に権限を確認してください。")
                    Button("フォルダーを選択") { folderPicker = true;picking = true }
                    Button("ZIP を選択") { folderPicker = false;picking = true }
                    if selection != "bundled" && !selection.isEmpty { Button("削除",role:.destructive) { removing = true } }
                }
            } else {
                Section("タスクと連携") {
                    Toggle("一覧の列・詳細・ツールを有効にする",isOn:Binding(get:{package.flag("enabled")},set:{value in
                        if value {enable = true} else {perform("disable")}
                    })).disabled(selection.isEmpty)
                    Text("表示用の列とフィールドは読み取り専用です。タスクとワークスペースの詳細からコマンドを実行できます。").font(.footnote)
                }
                if !package.rows("fields").isEmpty {
                    Section("プラグインの設定") {
                        ForEach(package.rows("fields"),id:\.selfID) { setting($0) }
                        Button("設定を保存") { perform("save") }
                    }
                }
                actions
            }
            if !status.isEmpty { Text(status) }
            if !catalog.text("output").isEmpty {
                Section("実行結果") {
                    Text(catalog.text("output")).textSelection(.enabled)
                    Button("コピー") { UIPasteboard.general.string = catalog.text("output"); status = "コピーしました" }
                }
            }
        }
        .disabled(busy).overlay { if busy { ProgressView() } }
        .navigationTitle(folders ? "プラグインフォルダー" : "プラグイン")
        .onAppear { perform("list") }
        .fileImporter(isPresented:$picking,allowedContentTypes:folderPicker ? [.folder] : [.zip]) { result in
            switch result {
            case .success(let url): perform("install",url:url)
            case .failure(let error): status = error.localizedDescription
            }
        }
        .confirmationDialog("この端末で連携を許可しますか？",isPresented:$enable,titleVisibility:.visible) {
            Button("有効にする"){perform("enable")}
        } message: { Text(package.text("name")+"\n"+package.strings("permissions").joined(separator:"\n")) }
        .confirmationDialog("この操作に権限を許可しますか？",isPresented:$confirm,titleVisibility:.visible) {
            Button("今回だけ許可") { perform("run") }
        } message: { Text(package.text("name")+"\n"+package.strings("permissions").joined(separator:"\n")) }
        .confirmationDialog("このプラグインと設定を削除しますか？",isPresented:$removing,titleVisibility:.visible) {
            Button("削除",role:.destructive) { perform("remove") }
        }
    }
}

struct PluginDetails:View {
    @ObservedObject var m:Mobile
    let source:Record
    @State private var action:Record = [:]
    @State private var package:Record = [:]
    @State private var confirm = false
    @State private var busy = false
    @State private var output = ""
    @State private var note = ""

    private func run() {
        guard !busy,!m.locked else {return}
        let target = m.profile
        let values = ["id":package.selfID,"command":action.selfID,"target":source.selfID,"export":"command"]
        busy = true
        Task {
            defer { busy = false }
            do {
                let result = try await m.send("native",["action":"plugin","command":"run","values":values],target:target)
                guard !m.locked,target == m.profile else {return}
                note = result.text("notice").isEmpty ? "実行しました" : result.text("notice")
                output = result.text("copy")
                m.refresh()
            } catch { note = error.localizedDescription }
        }
    }

    var body:some View {
        if !source.text("pluginError").isEmpty { Text(source.text("pluginError")).foregroundStyle(.secondary) }
        ForEach(source.rows("plugins"),id:\.selfID) { pkg in
            Section(pkg.text("name")) {
                ForEach(pkg.rows("fields"),id:\.selfID) { field in
                    VStack(alignment:.leading) {
                        Text(field.text("name")).font(.caption)
                        Text(LocalizedStringKey(field.text("markdown"))).textSelection(.enabled)
                    }
                }
                ForEach(pkg.rows("actions"),id:\.selfID) { cmd in
                    Button(cmd.text("name")) { action = cmd; package = pkg; confirm = true }
                        .disabled(busy || m.busy)
                }
                if pkg.selfID == package.selfID {
                    if !note.isEmpty { Text(note) }
                    if !output.isEmpty {
                        Text(output).textSelection(.enabled)
                        Button("コピー") { UIPasteboard.general.string = output; note = "コピーしました" }
                    }
                }
            }
        }.confirmationDialog("保存済みの内容で実行しますか？",isPresented:$confirm,titleVisibility:.visible) {
            Button(action.text("name")) { run() }
        } message: { Text(package.strings("permissions").joined(separator:"\n")) }
    }
}

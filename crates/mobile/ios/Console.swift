import SwiftUI
import UniformTypeIdentifiers

private let bindings = [
    ("新しいウィンドウ","n"),("設定",","),("戻る","["),("進む","]"),
    ("タスク","1"),("bot","2"),("同期","3"),("その他","4"),("ターミナル","t"),
    ("前のウィンドウ","u"),("次のウィンドウ","i"),("ウィンドウを複製","y"),("ウィンドウを閉じる","k"),
    ("前のペイン","h"),("分割を切り替え","g"),("ペインを追加","d"),("次のペイン","j"),("ペインを閉じる","w")
]

extension Mobile {
    func keyText(_ name:String) -> String {
        shortcuts[name] ?? bindings.first(where:{$0.0==name})?.1 ?? ""
    }
    func key(_ name:String) -> KeyEquivalent { KeyEquivalent(keyText(name).first ?? " ") }
}

struct BindingSettings:View {
    @ObservedObject var m:Mobile
    let panes:Bool
    var body:some View {
        Form {
            Section("外付けキーボードの ⌘ と組み合わせるキー") {
                ForEach(bindings.indices.filter { ($0 >= 13) == panes },id:\.self) { i in
                    let name = bindings[i].0
                    Picker(name,selection:Binding(get:{m.keyText(name)},set:{m.shortcuts[name]=$0})) {
                        ForEach(Array("abcdefghijklmnopqrstuvwxyz0123456789,./[];-="),id:\.self) { char in
                            let key = String(char)
                            if !bindings.contains(where:{$0.0 != name && m.keyText($0.0) == key}) {
                                Text("⌘ "+key.uppercased()).tag(key)
                            }
                        }
                    }
                }
                Button("すべて標準に戻す") { m.shortcuts = [:] }
            }
        }
    }
}

struct Pane:Identifiable {
    let id = UUID()
    var history = [String]()
    var input = ""
    var output = "help でコマンドを表示します。"
}

final class TerminalSession:ObservableObject {
    @Published var panes = [Pane()]
    @Published var index = 0
    @Published var busy = false
    @Published var split = false
}

@MainActor
extension Mobile {
    func terminal() -> TerminalSession {
        let id = windows[active].id
        if let session = terminals[id] {return session}
        let session = TerminalSession()
        terminals[id] = session
        return session
    }
}

struct ConsoleScreen:View {
    @ObservedObject var m:Mobile
    @ObservedObject private var session:TerminalSession
    init(m:Mobile) {
        self.m = m
        self.session = m.terminal()
    }
    private var panes:[Pane] {get {session.panes} nonmutating set {session.panes=newValue}}
    private var index:Int {get {session.index} nonmutating set {session.index=newValue}}
    private var busy:Bool {get {session.busy} nonmutating set {session.busy=newValue}}
    private var split:Bool {get {session.split} nonmutating set {session.split=newValue}}
    @State private var programs = false
    @State private var ticket = false
    @State private var shortcut = ""
    @State private var confirmShortcut = false
    private var fixed:Font {
        let name = m.home.record("appearance").text("font.mono")
        if UIFont(name:name,size:14) != nil { return .custom(name,size:14) }
        return .system(.footnote,design:.monospaced)
    }

    private func run(_ command:String,confirmed:Bool = false) {
        let line = command.trimmingCharacters(in:.whitespacesAndNewlines)
        guard !busy,!m.locked,!line.isEmpty else {return}
        if line.hasPrefix("shortcut ") && !confirmed {
            shortcut = line
            confirmShortcut = true
            return
        }
        panes[index].input = ""
        if line == "clear" { panes[index].output = ""; return }
        let profile = m.profile
        busy = true
        let i = index
        panes[i].history = panes[i].history.filter{$0 != line}+[line]
        Task {
            defer { busy = false }
            let result:String
            do {
                if let command = ShortcutCommand.parse(line,profile:profile) {
                    result = try await m.shortcutSession.run(command)
                } else {
                    let reply = try await m.send("native",["action":"console","line":line],target:profile)
                    guard !m.locked, profile == m.profile else {return}
                    result = reply.text("output")
                    if reply.flag("changed") { m.refresh() }
                    if !reply.text("created").isEmpty && m.home.flag("arrange") {
                        await m.organize(reply.text("created"),comment:false,target:profile)
                    }
                }
            } catch { result = error.localizedDescription }
            guard !m.locked,m.profile == profile,panes.indices.contains(i) else {return}
            panes[i].output += "\n$ "+line+"\n"+result
        }
    }

    @ViewBuilder private func output(_ i:Int) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                Text(panes[i].output).font(fixed).frame(maxWidth:.infinity,alignment:.leading).textSelection(.enabled)
                Color.clear.frame(height:1).id("end")
            }.onChange(of:panes[i].output){ _ in proxy.scrollTo("end",anchor:.bottom) }
        }.padding(10).background(.thinMaterial,in:RoundedRectangle(cornerRadius:14))
    }

    var body:some View {
        VStack(spacing:10) {
            Text("端末内で実行します。tasks | run 名前 で一覧を外部コマンドへ渡せます。").font(.caption)
            if split && panes.count > 1 { output((index+1)%panes.count) }
            output(index)
            HStack {
                Button("＋") { panes.append(Pane());index=panes.count-1 }.keyboardShortcut(m.key("ペインを追加")).disabled(panes.count>=6)
                Button("ペイン \(index+1) / \(panes.count)") { index=(index+1)%panes.count }.keyboardShortcut(m.key("次のペイン"))
                Button(split ? "単一" : "分割") { split.toggle() }.keyboardShortcut(m.key("分割を切り替え")).disabled(panes.count<2)
                Button("閉じる") { panes.remove(at:index);index=0 }.keyboardShortcut(m.key("ペインを閉じる")).disabled(panes.count<2)
            }.buttonStyle(.bordered)
            HStack {
                let jobs = m.home.record("jobs")
                Menu("コマンド") {
                    Button("前のペイン") {index=(index+panes.count-1)%panes.count}.keyboardShortcut(m.key("前のペイン"))
                    Button("外部コマンドを管理") { programs = true }
                    Button("完了チケット") { ticket = true }
                    Button("ショートカットの名前を入力") { panes[index].input = "shortcut " }
                    ForEach(["help","tasks","spaces","people","files","usage","tools","clear"],id:\.self) { line in
                        Button(line) { run(line) }
                    }
                    ForEach(["shell","usage"],id:\.self) { key in
                        if !jobs.text(key).isEmpty {
                            Button(key == "shell" ? "AI のコマンドを入力" : "使用量のコマンドを入力") { panes[index].input = jobs.text(key) }
                        }
                    }
                    Section("履歴") {
                        ForEach(panes[index].history.reversed().map{$0},id:\.self) { line in Button(line) { panes[index].input = line } }
                    }
                }
                TextField("コマンド",text:Binding(get:{panes[index].input},set:{panes[index].input=$0}))
                    .font(fixed).autocorrectionDisabled().textInputAutocapitalization(.never)
                    .textFieldStyle(.roundedBorder).onSubmit { run(panes[index].input) }
                Button("実行") { run(panes[index].input) }.buttonStyle(.borderedProminent)
            }
        }.padding(12).disabled(busy)
        .confirmationDialog("ショートカットを開きますか？",isPresented:$confirmShortcut,titleVisibility:.visible) {
            Button("今回だけ実行") { run(shortcut,confirmed:true) }
        } message: {
            Text(shortcut+"\n実行結果は URL で返されます。機密情報を扱う場合は実行しないでください。")
        }
        .sheet(isPresented:$ticket) {
            TicketReport(m:m,profile:m.profile).presentationDetents([.medium,.large])
        }
        .sheet(isPresented:$programs) {
            Programs(m:m,input:Binding(get:{panes[index].input},set:{panes[index].input=$0}))
        }
    }
}

private struct TicketReport:View {
    @ObservedObject var m:Mobile
    let profile:String
    @Environment(\.dismiss) private var dismiss
    @State private var secret = ""
    @State private var title = ""
    @State private var stamp = ""
    @State private var report = ""
    @State private var note = ""
    @State private var sending = false
    private func submit() {
        guard !sending,!m.locked,m.profile==profile else {return}
        let confirm = !stamp.isEmpty
        var fields:Record = ["action":"ticket","secret":secret]
        if confirm {
            fields["expected"] = stamp
            fields["body"] = report
        }
        sending = true
        note = ""
        Task {
            defer {sending = false}
            do {
                let response = try await m.send("native",fields,target:profile)
                guard !m.locked,m.profile==profile else {return}
                if confirm {
                    secret = ""
                    report = ""
                    m.message = "完了報告を確認しました"
                    m.refresh()
                    dismiss()
                } else {
                    title = response.text("title")+"\n"+response.text("scope")
                    stamp = response.text("stamp")
                }
            } catch {
                stamp = ""
                note = error.localizedDescription
            }
        }
    }
    var body:some View {
        NavigationStack {
            Form {
                if stamp.isEmpty {
                    Text("発行元のプロファイルで、チケットを使って完了を報告します。")
                    SecureField("チケット",text:$secret).autocorrectionDisabled().textInputAutocapitalization(.never)
                    Button("対象を確認") {submit()}.disabled(secret.isEmpty)
                } else {
                    Section("完了を報告するタスク") {
                        Text(title)
                        TextField("完了報告",text:$report,axis:.vertical).lineLimit(2...5)
                        Button("完了を報告") {submit()}.disabled(report.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty)
                        Button("チケットを変更") {stamp = "";secret = "";report = ""}
                    }
                }
                if !note.isEmpty {Text(note)}
            }
            .navigationTitle("完了チケット")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {Button("閉じる"){dismiss()}}
            .disabled(sending)
        }
        .interactiveDismissDisabled(sending)
        .onChange(of:m.locked) { if $0 {dismiss()} }
        .onChange(of:m.profile) { if $0 != profile {dismiss()} }
    }
}

struct Programs:View {
    @ObservedObject var m:Mobile
    @Binding var input:String
    var selectAgent: ((Record) -> Void)? = nil
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var picking = false
    @State private var rows:[Record] = []
    @State private var removal:Record = [:]
    @State private var note = ""
    @State private var busy = false

    private func perform(_ action:String,url:URL? = nil) {
        guard !busy,!m.locked else { return }
        let target = m.profile
        let id = action == "remove" ? removal.selfID : name
        let path = url?.path ?? removal.text("hash")
        busy = true
        Task {
            let scoped = url?.startAccessingSecurityScopedResource() == true
            defer {
                if scoped { url?.stopAccessingSecurityScopedResource() }
                busy = false
            }
            do {
                let reply = try await m.send("native",["action":"program","command":action,"name":id,"path":path],target:target)
                guard target == m.profile,!m.locked else {return}
                rows = reply.rows("items")
                if action == "install" { name = "" }
                note = ["install":"追加しました","remove":"削除しました"][action] ?? ""
            } catch { note = error.localizedDescription }
        }
    }

    var body:some View {
        NavigationStack {
            Form {
                Section("端末内のコマンド") {
                    Text("WASI Preview 1 の .wasm ファイルを登録できます。引数と標準入力だけを渡し、ファイルや通信へのアクセスは許可しません。")
                    if selectAgent == nil { Text("例　tasks | run 名前").font(.footnote.monospaced()) }
                    else { Text("ACP v1 の標準入出力に対応したファイルを追加し、登録名をタップして選択します。") }
                    ForEach(rows,id:\.selfID) { row in
                        HStack {
                            Button(row.selfID) {
                                if let selectAgent { selectAgent(row) }
                                else { input = "run "+row.selfID+" " }
                                dismiss()
                            }
                            Spacer()
                            Button("削除",role:.destructive) { removal = row }
                        }.buttonStyle(.borderless)
                    }
                }
                Section("追加") {
                    TextField("名前（半角英数字、-、_）",text:$name).autocorrectionDisabled().textInputAutocapitalization(.never)
                    Button("Wasm ファイルを選択") { picking = true }.disabled(name.isEmpty)
                    if !note.isEmpty { Text(note) }
                }
            }.disabled(busy)
            .navigationTitle(selectAgent == nil ? "外部コマンド" : "ACP エージェント")
            .toolbar { Button("閉じる"){ dismiss() } }
            .onAppear { perform("list") }
            .fileImporter(isPresented:$picking,allowedContentTypes:[.data]) { result in
                switch result {
                case .success(let url):perform("install",url:url)
                case .failure(let e):note = e.localizedDescription
                }
            }
            .confirmationDialog(removal.selfID+" を削除しますか？",isPresented:Binding(get:{!removal.isEmpty},set:{if !$0 {removal = [:]}}),titleVisibility:.visible) {
                Button("削除",role:.destructive){perform("remove")}
            }
        }
    }
}

struct ChatCommands:View {
    @ObservedObject var m:Mobile
    @Binding var values:[String:String]
    @State private var line = ""
    @State private var confirm = false
    @State private var output = ""
    @State private var busy = false

    private func run() {
        guard !m.locked,!busy else {return}
        let command = line
        let target = m.profile
        let input = command.hasPrefix("run ") ? values["message"] ?? "" : ""
        busy = true
        Task {
            defer { busy = false }
            do {
                if let action = ShortcutCommand.parse(command,input:values["message"] ?? "",profile:target) {
                    let text = try await m.shortcutSession.run(action)
                    if !m.locked,m.profile == target { output = text }
                    return
                }
                let reply = try await m.send("native",["action":"console","line":command,"input":input],target:target)
                guard !m.locked,m.profile == target else {return}
                output = reply.text("output")
                if reply.flag("changed") { m.refresh() }
                if !reply.text("created").isEmpty && m.home.flag("arrange") {
                    await m.organize(reply.text("created"),comment:false,target:target)
                }
            } catch { output = error.localizedDescription }
        }
    }
    var body:some View {
        let jobs = m.home.record("jobs")
        let keys = ["shell","usage"].filter{!jobs.text($0).isEmpty}
        if !keys.isEmpty {
            DisclosureGroup("端末のコマンド") {
                ForEach(keys,id:\.self) { key in
                    Button(key == "shell" ? "AI のコマンドを実行" : "使用量を確認") {
                        line = jobs.text(key)
                        confirm = true
                    }.disabled(busy || m.busy)
                }
                if busy { ProgressView() }
                if !output.isEmpty {
                    Text(output).font(.footnote.monospaced()).textSelection(.enabled)
                    Button("メッセージに引用") { values["message",default:""] += "\n"+output }
                }
            }.confirmationDialog("端末で実行しますか？",isPresented:$confirm,titleVisibility:.visible) {
                Button("今回だけ実行"){ run() }
            } message: {
                Text(line+"\n"+(line.hasPrefix("shortcut ") ? "入力中のメッセージをショートカットに渡します。入力と結果は URL を通るため、機密情報を含めないでください。" : line.hasPrefix("run ") ? "入力中のメッセージを標準入力に渡します。" : "このプロファイルのデータが変更される場合があります。"))
            }
        }
    }
}

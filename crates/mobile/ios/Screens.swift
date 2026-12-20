import SwiftUI
import UniformTypeIdentifiers

private let titles = ["tasks":"タスク", "bots":"bot", "sync":"端末間同期", "more":"その他"]
private let statuses = ["needs_action":"未着手", "in_process":"進行中", "completed":"完了", "cancelled":"中止"]
private let scopes = ["tasks":"ワークスペースとタスク", "bots":"bot のみ", "profile":"両方（このプロファイル）"]
private let labels = ["name":"名前", "instructions":"指示", "title":"タイトル", "description":"説明",
                      "workspace":"ワークスペース", "status":"状態", "due":"期限", "parent":"親"]

private struct ShareFile: UIViewControllerRepresentable {
    let transfer: Transfer

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let controller = UIActivityViewController(activityItems:[transfer.file], applicationActivities:nil)
        controller.completionWithItemsHandler = { _, _, _, _ in
            try? FileManager.default.removeItem(at: transfer.file.deletingLastPathComponent())
        }
        return controller
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

private struct Feedback: ViewModifier {
    @ObservedObject var m: Mobile
    let editing: Bool

    func body(content: Content) -> some View {
        content.alert("確認してください",isPresented: Binding(
            get: { !m.error.isEmpty && (m.form != nil) == editing },
            set: { if !$0 { m.error = "" } }
        )) { Button("閉じる",role:.cancel) {} } message: { Text(m.error) }
        .sheet(item:Binding(
            get: { (m.form != nil) == editing ? m.transfer : nil },
            set: { m.transfer = $0 }
        )) { ShareFile(transfer:$0) }
    }
}

struct MobileRoot: View {
    @ObservedObject var m: Mobile
    var body: some View {
        NavigationStack {
            Group {
                switch m.tab {
                case "tasks", "bots": Library(m:m)
                case "sync": SyncPanel(m:m)
                default:
                    if m.page == "ターミナル" { Terminal(m:m) }
                    else { Tools(m:m) }
                }
            }
            .id(m.tab + m.page + m.profile)
            .navigationTitle(m.page.isEmpty ? titles[m.tab] ?? "" : m.page)
            .toolbar {
                if !m.page.isEmpty {
                    ToolbarItem(placement:.navigationBarLeading) {
                        Button { m.back() } label: { Label("戻る",systemImage:"chevron.backward") }
                    }
                }
                ToolbarItem(placement:.navigationBarTrailing) {
                    Text(m.profiles[m.profile] ?? "").lineLimit(1).foregroundStyle(.secondary)
                }
            }
        }
        .safeAreaInset(edge:.bottom) { Color.clear.frame(height:78).allowsHitTesting(false) }
        .sheet(item:$m.form) { edit in Editor(m:m, edit:edit) }
        .modifier(Feedback(m:m,editing:false))
    }
}

private struct Library: View {
    @ObservedObject var m: Mobile
    @State private var search = ""
    private var tasks: Bool { m.tab == "tasks" }
    private var spaces: [Record] { m.home.rows("workspaces") }

    private func chip(_ key: String, _ name: String) -> some View {
        Button(name) {
            m.workspace = key
            m.refresh()
        }.buttonStyle(.bordered).tint(m.workspace == key ? .orange : .secondary)
    }

    @ViewBuilder private var summary: some View {
        let done = m.home["completed"] as? Int ?? 0
        let total = m.home["total"] as? Int ?? 0
        Section {
            VStack(alignment:.leading,spacing:12) {
                Text("\(done) / \(total) 件完了").font(.title3.bold())
                ProgressView(value:Double(done),total:Double(max(total,1))).tint(.green)
            }.padding(.vertical,8)
            HStack {
                Image(systemName:"magnifyingglass").foregroundStyle(.secondary)
                TextField("タスク・コメントを検索",text:$search).submitLabel(.search)
                    .onSubmit { m.query = search; m.refresh() }
                if !search.isEmpty {
                    Button { search = ""; m.query = ""; m.refresh() } label: {
                        Image(systemName:"xmark.circle.fill").foregroundStyle(.secondary)
                    }.buttonStyle(.borderless).accessibilityLabel("検索を解除")
                }
            }
            ScrollView(.horizontal,showsIndicators:false) {
                HStack {
                    chip("","すべて")
                    chip("unfiled","未分類")
                    ForEach(spaces,id:\.selfID) { chip($0.text("id"),$0.text("name")) }
                    Button { m.edit("workspace") } label: { Label("ワークスペース",systemImage:"plus") }
                        .buttonStyle(.bordered)
                }
            }
            HStack {
                Picker("状態",selection:$m.filter) {
                    Text("全状態").tag("")
                    Text("期限 30 日以内").tag("home")
                    Text("未完了").tag("open")
                    Text("完了・中止").tag("finished")
                }.onChange(of:m.filter) { _ in m.refresh() }
                Spacer()
                Picker("順序",selection:$m.order) {
                    Text("標準順").tag("")
                    Text("期限順").tag("due")
                    Text("優先度順").tag("priority")
                    Text("更新順").tag("new")
                }.onChange(of:m.order) { _ in m.refresh() }
            }.pickerStyle(.menu).labelsHidden().buttonStyle(.borderless)
        }
    }

    private func row(_ item: Record) -> some View {
        let complete = item.text("status") == "completed"
        let name = spaces.first { $0.text("id") == item.text("workspace") }?.text("name") ?? "未分類"
        let percent = item.text("percent")
        let meta = [statuses[item.text("status")] ?? "",name,item.text("due"),percent == "0" ? "" : percent + "%"]
        return HStack(spacing:12) {
            if tasks {
                Button { m.toggle(item) } label: {
                    Image(systemName:complete ? "checkmark.circle.fill" : "circle")
                        .font(.title2).foregroundStyle(complete ? Color.green : Color.secondary)
                }.accessibilityLabel(complete ? "再開" : "完了")
            } else {
                Image(systemName:"bubble.left.and.bubble.right").foregroundStyle(.orange)
            }
            Button { m.edit(tasks ? "task" : "bot",item.text("id")) } label: {
                VStack(alignment:.leading,spacing:5) {
                    Text(item.text(tasks ? "title" : "name")).font(.headline).foregroundStyle(.primary)
                    Text(tasks ? meta.filter { !$0.isEmpty }.joined(separator:"  ·  ") : item.text("instructions"))
                        .font(.subheadline).foregroundStyle(item.flag("overdue") ? Color.red : Color.secondary).lineLimit(2)
                    if !item.strings("labels").isEmpty {
                        Text(item.strings("labels").joined(separator:" · ")).font(.caption).foregroundStyle(.secondary)
                    }
                }.frame(maxWidth:.infinity,alignment:.leading).contentShape(Rectangle())
            }
        }.buttonStyle(.plain).padding(.vertical,["roomy":14.0,"compact":0.0][m.home.text("density")] ?? 6)
    }

    var body: some View {
        List {
            if tasks { summary }
            else { Text("名前と指示は同期できます。記憶はこの端末に残ります。").font(.subheadline) }
            Section {
                if m.home.rows(m.tab).isEmpty {
                    Text("該当する項目がありません").foregroundStyle(.secondary)
                }
                ForEach(m.home.rows(m.tab),id:\.selfID) { item in
                    row(item)
                    if !tasks {
                        let id = item.text("id")
                        Button { m.conversation(id) } label: { Label("新しい会話",systemImage:"square.and.pencil") }
                        ForEach(m.home.rows("chats").filter { $0.text("bot") == id },id:\.selfID) { chat in
                            Button { m.conversation(id,id:chat.text("id")) } label: {
                                Label(chat.text("title"),systemImage:"bubble.left").lineLimit(1)
                            }
                        }
                    }
                }
            }
        }.onAppear { search = m.query }.scrollDismissesKeyboard(.interactively)
    }
}

private extension Dictionary where Key == String, Value == Any {
    var selfID: String { text("id") }
}

private struct Editor: View {
    @ObservedObject var m: Mobile
    let edit: EditForm
    @State private var values: [String:String]
    @State private var picking = false

    init(m: Mobile, edit: EditForm) {
        self.m = m
        self.edit = edit
        _values = State(initialValue:edit.values)
    }

    private func value(_ id: String) -> Binding<String> {
        Binding(get:{ values[id] ?? "" },set:{ values[id] = $0 })
    }

    @ViewBuilder private func input(_ field: Record) -> some View {
        let key = field.text("id")
        let title = field.text("name")
        let options = field.rows("choices")
        let data = value(key)
        switch field.text("input") {
        case "choice":
            Picker(title,selection:data) {
                ForEach(options,id:\.selfID) { Text($0.text("name")).tag($0.text("id")) }
            }
        case "toggle":
            Toggle(title,isOn:Binding(get:{data.wrappedValue == "true"},set:{data.wrappedValue = String($0)}))
        case "secret":
            SecureField(title,text:data).autocorrectionDisabled().textInputAutocapitalization(.never)
        case "multi":
            DisclosureGroup(title) {
                ForEach(options,id:\.selfID) { option in
                    let id = option.text("id")
                    Toggle(option.text("name"),isOn:Binding(get:{
                        data.wrappedValue.split(separator:",").map(String.init).contains(id)
                    },set:{ on in
                        var keys = data.wrappedValue.split(separator:",").map(String.init).filter { $0 != id }
                        if on { keys.append(id) }
                        data.wrappedValue = keys.joined(separator:",")
                    }))
                }
            }
        default:
            VStack(alignment:.leading,spacing:6) {
                Text(title).font(.caption).foregroundStyle(.secondary)
                if field.text("input") == "area" {
                    TextField(title,text:data,axis:.vertical).lineLimit(3...12)
                } else {
                    TextField(field.text("input") == "date" ? "明日、または YYYY-MM-DD HH:mm" : title,text:data)
                        .keyboardType(field.text("input") == "number" ? .numberPad : .default)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(key == "endpoint" || key == "model")
                }
            }
        }
    }

    var body: some View {
        let current = m.form ?? edit
        let source = current.source
        let chat = source.text("kind") == "chat"
        let notes = source.strings("notes")
        NavigationStack {
            Form {
                if chat {
                    Text("指定した接続先に入力とこの会話の全文を送ります。bot の記憶は送りません。").font(.footnote)
                    if m.busy { ProgressView() }
                    ForEach(notes.indices.reversed(),id:\.self) { Text(notes[$0]).textSelection(.enabled) }
                }
                ForEach(source.rows("fields"),id:\.selfID) { field in
                    let key = field.text("id")
                    if key == "weekdays" {
                        if values["repeat"] == "week" { input(field) }
                    } else if !["every","from","at","repeat_ai"].contains(key) || values["repeat"] != "" {
                        input(field)
                    }
                    if chat && key == "include" && values["include"] == "true" {
                        Text(source.text("instructions")).font(.footnote)
                    }
                }
                if source.text("kind") == "task" && !source.text("id").isEmpty {
                    Section("添付") {
                        Button("ファイルを添付（すぐに保存）") { picking = true }
                        ForEach(m.form?.source.rows("files") ?? [],id:\.selfID) { file in
                            Button { m.export(file) } label: { Label(file.text("name"),systemImage:"square.and.arrow.up") }
                        }
                    }
                }
                if !chat && !notes.isEmpty {
                    Section(source.text("kind") == "task" ? "コメントと履歴" : "") {
                        ForEach(notes.indices,id:\.self) { Text(notes[$0]).font(.subheadline).textSelection(.enabled) }
                    }
                }
            }.scrollDismissesKeyboard(.interactively)
            .disabled(m.busy)
            .onChange(of:notes.count) { _ in if chat { values["message"] = "" } }
            .navigationTitle(source.text("title")).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement:.cancellationAction) { Button("閉じる") { m.form = nil }.disabled(m.busy) }
                if source.text("kind") != "stats" {
                    ToolbarItem(placement:.confirmationAction) { Button(chat ? "送信" : "保存") { m.save(current,values) }.disabled(m.busy) }
                }
            }
        }.interactiveDismissDisabled(m.busy)
        .fileImporter(isPresented:$picking,allowedContentTypes:[.item]) { m.receive($0,task:source.text("id")) }
        .modifier(Feedback(m:m,editing:true))
    }
}

private struct Tools: View {
    @ObservedObject var m: Mobile
    @State private var name = ""
    @State private var importing = false
    private let pages = ["プロファイル","ワークスペース","担当者","ターミナル","タイマー","通知","定時タスク","bot ルーティン","AI ルール","インポートとエクスポート"]
    private let icons = ["person.crop.circle","folder","person.2","terminal","timer","bell","calendar.badge.clock","clock.arrow.circlepath","list.bullet.rectangle","archivebox"]

    var body: some View {
        List {
            switch m.page {
            case "プロファイル":
                ForEach(m.profiles.keys.sorted(),id:\.self) { key in
                    Button { m.choose(key,m.profiles[key] ?? "") } label: {
                        HStack {
                            Text(m.profiles[key] ?? "")
                            Spacer()
                            if key == m.profile { Image(systemName:"checkmark") }
                        }
                    }
                }
                Section {
                    TextField("新しいプロファイル名",text:$name)
                    Button("作成して切り替え") { m.choose(nil,name) }
                        .disabled(name.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty || m.busy)
                }
            case "担当者", "ワークスペース":
                let person = m.page == "担当者"
                let kind = person ? "person" : "workspace"
                Button(m.page + "を追加") { m.edit(kind) }
                ForEach(m.home.rows(person ? "people" : "workspaces"),id:\.selfID) { row in
                    Button(row.text("name")) { m.edit(kind,row.text("id")) }
                }
            case "タイマー": Clocks(m:m)
            case "定時タスク", "bot ルーティン", "AI ルール":
                let kind = m.page == "定時タスク" ? "schedule" : m.page == "bot ルーティン" ? "routine" : "rule"
                Text("ZIP を PC に取り込むと、有効な設定がタスクの作成や AI の実行に使われます。").font(.footnote)
                Button(m.page + "を追加") { m.edit(kind) }
                ForEach(m.home.rows(kind),id:\.selfID) { row in
                    Button { m.edit(kind,row.text("id")) } label: {
                        VStack(alignment:.leading,spacing:6) {
                            Text(row.text("name"))
                            Text(row.text("detail")).font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                }
            case "通知":
                if m.home.rows("notices").isEmpty { Text("通知はありません") }
                else { Button("すべて既読にする") { m.markRead() } }
                ForEach(m.home.rows("notices"),id:\.selfID) { row in
                    Text(row.text("text")).fontWeight(row.flag("unread") ? .bold : .regular)
                }
            case "インポートとエクスポート":
                Section {
                    Text("PC 版の ZIP を新しいプロファイルで開きます。元のプロファイルはそのまま残ります。")
                    Button("ZIP から読み込む") { importing = true }
                }
                Section {
                    Text("書き出す ZIP は暗号化されません。添付や bot の記憶など機密情報を含む場合があります。安全な場所に保管してください。")
                    Button("このプロファイルを書き出す") { m.export() }
                }
            default:
                Button { m.edit("settings") } label: { Label("設定",systemImage:"gearshape") }
                Button { m.edit("stats") } label: { Label("統計",systemImage:"chart.bar") }
                ForEach(pages.indices,id:\.self) { i in
                    Button { m.page = pages[i] } label: { Label(pages[i],systemImage:icons[i]) }
                }
            }
        }.task {
            guard m.page == "タイマー" else { return }
            while !Task.isCancelled {
                if m.form == nil && m.error.isEmpty && !m.busy { m.tick() }
                try? await Task.sleep(nanoseconds:1_000_000_000)
            }
        }.fileImporter(isPresented:$importing,allowedContentTypes:[.zip]) { m.receive($0) }
    }
}

private struct Clocks: View {
    @ObservedObject var m: Mobile
    @State private var minutes = ""
    var body: some View {
        let state = m.clock
        Section("ポモドーロ  " + state.text("phase")) {
            Text(state.text("focus")).font(.largeTitle.monospacedDigit())
            Picker("作業",selection:Binding(get:{state.text("task")},set:{m.tick("select",task:$0)})) {
                Text("指定なし").tag("")
                ForEach(m.home.rows("tasks"),id:\.selfID) { Text($0.text("title")).tag($0.text("id")) }
            }
            HStack {
                Button(state.flag("active") ? "一時停止" : "開始") { m.tick(state.flag("active") ? "pause" : "work") }
                Spacer()
                Button("スキップ") { m.tick("skip") }
                Spacer()
                Button("終了") { m.tick("stop") }
            }.buttonStyle(.borderless)
            Button("作業と休憩の設定") { m.edit("focus") }
        }
        Section {
            Picker("モード",selection:Binding(get:{state.text("mode")},set:{m.tick($0)})) {
                Text("カウントダウン").tag("countdown")
                Text("ストップウォッチ").tag("stopwatch")
            }.pickerStyle(.segmented)
            Text(state.text("timer")).font(.largeTitle.monospacedDigit())
            if state.text("mode") == "countdown" {
                HStack {
                    TextField("分",text:$minutes).keyboardType(.numberPad)
                    Button("時間を設定") { m.tick("length",length:(Int(minutes) ?? 0) * 60) }
                        .disabled(!(1...1440).contains(Int(minutes) ?? 0))
                }
            }
            HStack {
                Button(state.flag("running") ? "一時停止" : "開始") { m.tick(state.flag("running") ? "hold" : "start") }
                Spacer()
                Button("リセット") { m.tick("reset") }
            }.buttonStyle(.borderless)
        }
    }
}

private struct SyncPanel: View {
    @ObservedObject var m: Mobile

    @ViewBuilder private var connect: some View {
        Section {
            Text("同じネットワークで両端末の同期範囲をそろえ、片方で接続を待ちます。")
            Picker("同期範囲",selection:$m.scope) {
                ForEach(["tasks","bots","profile"],id:\.self) { Text(scopes[$0] ?? "").tag($0) }
            }
            Text("タスクはタイトル・説明・状態・期限・主所属を共有します。bot は名前と指示だけが対象です。指示に秘密情報がないか確認してください。").font(.footnote)
            Button("接続を待つ") { m.listen() }.disabled(m.busy)
        }
        Section {
            TextField("相手の IP アドレスとポート",text:$m.endpoint).keyboardType(.numbersAndPunctuation)
            Button("接続する") { m.start(m.endpoint.trimmingCharacters(in:.whitespaces),listen:false) }
                .disabled(m.busy || m.endpoint.isEmpty)
        }
    }

    private func difference(_ i: Int) -> some View {
        let change = m.changes[i]
        let field = change.text("field")
        func value(_ key: String) -> String {
            let v = change.text(key)
            if v.isEmpty { return "（なし）" }
            return field == "status" ? statuses[v] ?? v : v
        }
        return VStack(alignment:.leading,spacing:10) {
            Text(change.text("name") + " · " + (labels[field] ?? field)).font(.headline)
            Text("手元　" + value("before"))
            Text("相手　" + value("after"))
            if change.flag("conflict") {
                Picker("競合",selection:Binding(get:{m.choices[i]},set:{m.choices[i] = $0})) {
                    Text("選んでください").tag(nil as Bool?)
                    Text("手元を残す").tag(Optional(false))
                    Text("相手を採用").tag(Optional(true))
                }
            }
        }
    }

    var body: some View {
        Form {
            if m.phase.isEmpty && m.addresses.isEmpty { connect }
            else {
                Section(scopes[m.scope] ?? "") {
                    Text(m.phase.isEmpty ? "待ち受けるアドレスを選択" : m.phase).font(.headline)
                    if !m.address.isEmpty { Text(m.address).monospaced().textSelection(.enabled) }
                    Button("中止",role:.destructive) { m.cancel() }
                }
                ForEach(m.addresses,id:\.self) { host in
                    Button(host) { m.start(host + ":0",listen:true) }
                }
                if m.phase == "照合コードの確認" {
                    Section {
                        Text(m.code).font(.title2.monospaced())
                        Text("相手の画面と同期範囲、コードの全桁を照合してください。一つでも違えば中止してください。")
                        Button("一致したので承認") { m.approve() }.disabled(m.busy)
                    }
                }
                if m.phase == "受信内容の確認" {
                    if m.changes.isEmpty { Text("受信した変更はありません") }
                    ForEach(m.changes.indices,id:\.self) { difference($0) }
                    Button("この端末に反映") { m.apply() }
                        .disabled(m.busy || m.conflicts.contains { m.choices[$0] == nil })
                }
            }
        }
    }
}

private struct Terminal: View {
    @ObservedObject var m: Mobile
    @State private var host = ""
    @State private var user = ""
    @State private var key = ""
    @State private var password = ""
    @State private var input = ""
    @State private var hidden = false
    private let keys = [("Ctrl-C","\u{3}"),("Tab","\t"),("Esc","\u{1b}"),("↑","\u{1b}[A"),("↓","\u{1b}[B"),
                        ("←","\u{1b}[D"),("→","\u{1b}[C"),("⌫","\u{7f}"),("Ctrl-D","\u{4}")]

    private func enter() {
        m.type(input + "\r")
        input = ""
    }

    private var login: some View {
        Form {
            Section("PC の SSH に接続") {
                Text("同じ LAN の PC で確認した Ed25519 ホスト鍵の SHA256 指紋を入力します。パスワードは保存しません。画面を離れると切断します。")
                    .font(.subheadline)
                TextField("IPv4 アドレスとポート",text:$host).keyboardType(.numbersAndPunctuation)
                TextField("SHA256 指紋",text:$key,axis:.vertical)
                TextField("ユーザー名",text:$user)
                SecureField("パスワード",text:$password)
                Button("SSH で接続") {
                    m.ssh(host,user,password,key)
                    password = ""
                    input = ""
                }.disabled(m.busy || host.isEmpty || user.isEmpty || password.isEmpty || key.isEmpty)
            }
        }
    }

    private var session: some View {
        let ready = m.screen.flag("ready")
        let position = m.screen["offset"] as? Int ?? 0
        return VStack(spacing:12) {
            HStack {
                Text(ready ? host : "接続中").lineLimit(1)
                Spacer()
                Button("前へ") { m.scroll(20) }.disabled(position >= (m.screen["history"] as? Int ?? 0))
                Button("次へ") { m.scroll(-20) }.disabled(position == 0)
                Button("切断",role:.destructive) { input = ""; m.cancel() }
            }
            ScrollView([.horizontal,.vertical]) {
                Text(m.screen.text("text")).font(.system(size:13,design:.monospaced))
                    .foregroundStyle(.white).fixedSize().textSelection(.enabled).padding(10)
            }.frame(maxWidth:.infinity,maxHeight:.infinity,alignment:.topLeading)
                .background(Color(red:0.06,green:0.07,blue:0.09)).clipShape(RoundedRectangle(cornerRadius:12))
            ScrollView(.horizontal,showsIndicators:false) {
                HStack {
                    ForEach(keys.indices,id:\.self) { index in
                        Button(keys[index].0) { m.type(keys[index].1) }.buttonStyle(.bordered)
                    }
                }
            }.disabled(!ready)
            HStack {
                if hidden { SecureField("入力",text:$input).onSubmit { enter() } }
                else { TextField("入力",text:$input).onSubmit { enter() } }
                Button { hidden.toggle() } label: { Image(systemName:hidden ? "eye.slash" : "eye") }
                    .accessibilityLabel("入力の表示を切り替え")
                Button("送信") { m.type(input); input = "" }.disabled(input.isEmpty)
                Button("Enter") { enter() }.buttonStyle(.borderedProminent)
            }.disabled(!ready).textFieldStyle(.roundedBorder)
        }.padding(.horizontal).navigationBarTitleDisplayMode(.inline).privacySensitive()
    }

    var body: some View {
        Group {
            if m.terminal { session }
            else { login }
        }.autocorrectionDisabled().textInputAutocapitalization(.never)
    }
}

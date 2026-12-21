import SwiftUI
import UniformTypeIdentifiers

let botColors: [String: Color] = ["red":.red,"orange":.orange,"yellow":.yellow,"green":.green,"teal":.teal,"blue":.blue,"purple":.purple,"pink":.pink]
private let titles = ["tasks":"タスク", "bots":"bot", "sync":"端末間同期", "more":"その他"]
private let statuses = ["needs_action":"未着手", "in_process":"進行中", "completed":"完了", "cancelled":"中止"]
private let scopes = ["tasks":"ワークスペースとタスク", "bots":"bot のみ", "profile":"両方（このプロファイル）","work":"仕事一式（添付を含む）","bot_details":"bot・記憶・会話の装飾"]
private let labels = ["name":"名前", "instructions":"指示","memory":"記憶","design":"会話の装飾", "title":"タイトル", "description":"説明",
                      "workspace":"ワークスペース", "status":"状態", "due":"期限", "parent":"親","start":"開始日","priority":"優先度","percent":"進捗","parent_task":"親タスク","links":"副所属","categories":"カテゴリ","urls":"リンク","estimate":"見積もり","time_basis":"時間の基準","repeat":"繰り返し","comment":"コメント","task_ref":"関連タスク","posted":"作成時刻","comment_type":"種類・返信先","pinned":"ピン留め","resolved":"解決済み","filename":"添付名","bytes":"添付内容","format":"形式","body":"本文","assets":"素材"]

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
            get: { !m.locked && !m.error.isEmpty && (m.form != nil) == editing },
            set: { if !$0 { m.error = "" } }
        )) { Button("閉じる",role:.cancel) {} } message: { Text(m.error) }
        .sheet(item:Binding(
            get: { !m.locked && (m.form != nil) == editing ? m.transfer : nil },
            set: { m.transfer = $0 }
        )) { ShareFile(transfer:$0) }
    }
}

struct MobileRoot: View {
    @ObservedObject var m: Mobile
    @State private var adding = false
    @State private var name = ""
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var look: Record { m.home.record("appearance") }

    @Environment(\.dynamicTypeSize) private var systemTypeSize
    private var textSize:DynamicTypeSize {
        let ratio = Int(look.text("text.zoom")) ?? 100
        guard ratio != 100 else {return systemTypeSize}
        let steps:[DynamicTypeSize] = [.xSmall,.small,.medium,.large,.xLarge,.xxLarge,.xxxLarge,.accessibility1,.accessibility2,.accessibility3,.accessibility4,.accessibility5]
        let offset = ratio < 80 ? -3 : ratio < 90 ? -2 : ratio < 100 ? -1 : ratio < 125 ? 1 : ratio < 150 ? 2 : ratio < 175 ? 3 : ratio < 200 ? 4 : 5
        let index = (steps.firstIndex(of:systemTypeSize) ?? 3)+offset
        return steps[min(steps.count-1,max(0,index))]
    }
    private var rowHeight:CGFloat {
        switch m.home.text("density") {
        case "roomy": return 56
        case "compact": return 36
        default: return 44
        }
    }

    private var font: Font {
        let size:CGFloat = 17
        let family = look.text("font.family")
        if !family.isEmpty && (UIFont(name:family,size:size) != nil || !UIFont.fontNames(forFamilyName:family).isEmpty) {
            return .custom(family,size:size)
        }
        return .system(.body,design:look.flag("mono") ? .monospaced : .default)
    }

    @ViewBuilder private func panel(_ route: Location, preview: Bool) -> some View {
        Group {
            switch route.tab {
            case "tasks","bots": Library(m:m,tab:route.tab)
            case "sync": SyncPanel(m:m)
            case "more" where route.page == "ブラウザ": BrowserPane(m:m)
            case "more" where route.page == "ターミナル": ConsoleScreen(m:m)
            case "more" where route.page.isEmpty: MenuList(m:m)
            default: Tools(m:m,page:route.page,preview:preview)
            }
        }.id(route.tab+route.page+m.profile+String(m.active))
        .scrollContentBackground(.hidden)
        .allowsHitTesting(!preview && m.previewTarget == nil)
        .accessibilityHidden(preview)
    }

    private var deck: some View {
        GeometryReader { geo in
            let width = geo.size.width
            let x = reduceMotion || m.previewTarget == nil ? 0 : width*m.progress
            ZStack {
                if let target = m.previewTarget {
                    panel(target,preview:true)
                        .offset(x:reduceMotion ? 0 : (m.movingBack ? -1 : 1)*(width-x))
                        .opacity(reduceMotion ? m.progress : 1)
                        .zIndex(m.movingBack ? 0 : 2)
                }
                panel(m.location,preview:false)
                    .offset(x:m.movingBack ? x : -x)
                    .opacity(reduceMotion ? 1-m.progress : 1)
                    .zIndex(1)
            }.frame(width:geo.size.width,height:geo.size.height).clipped().background(Wallpaper(look:look,custom:m.wallpaper))
        }
    }

    private var profileMenu: some View {
        Menu {
            if m.prefs.bool(forKey:"lock."+m.profile) {
                Button { m.checkLock() } label: { Label("今すぐロック",systemImage:"lock") }
            } else {
                Button { m.edit("settings",lockSettings:true) } label: { Label("画面ロックを設定",systemImage:"lock.shield") }
            }
            Section(m.profiles[m.profile] ?? "プロファイル") {
                ForEach(m.profiles.keys.sorted(),id:\.self) { key in
                    Button { if key != m.profile { m.choose(key,m.profiles[key] ?? "") } } label: {
                        Label(m.profiles[key] ?? "",systemImage:key == m.profile ? "checkmark" : "person")
                    }
                }
            }
            Button { name = ""; adding = true } label: { Label("プロファイルを追加",systemImage:"person.badge.plus") }
            Button { m.edit("settings") } label: { Label("設定",systemImage:"gearshape") }
        } label: { Image(systemName:"person.crop.circle.fill").font(.title2) }
            .accessibilityLabel("プロファイル").accessibilityValue(m.profiles[m.profile] ?? "")
            .disabled(m.busy || m.previewTarget != nil)
    }

    private var content: some View {
        NavigationStack {
            VStack(spacing:0) {
                deck
                if !m.message.isEmpty {
                    HStack {
                        Text(m.message).font(.footnote)
                        Spacer()
                        Button("閉じる") { m.message = "" }
                    }.padding(10).background(.regularMaterial)
                }
                DraftButtons(m:m)
            }
            .padding(.bottom,GlassNavigation.clearance)
            .background(Wallpaper(look:look,custom:m.wallpaper))
            .navigationTitle(m.location.title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement:.navigationBarLeading) {
                    if !m.page.isEmpty {
                        Button { m.previous() } label: { Label("戻る",systemImage:"chevron.backward") }
                    } else {
                        Button { withAnimation(.easeInOut(duration:0.23)) { m.sidebar = true } } label: { Label("ウィンドウ",systemImage:"sidebar.left") }
                    }
                }
                ToolbarItem(placement:.navigationBarTrailing) { profileMenu }
            }
        }
        .alert("プロファイルを追加",isPresented:$adding) {
            TextField("名前",text:$name)
            Button("作成して切り替え") { m.choose(nil,name.trimmingCharacters(in:.whitespacesAndNewlines)) }
                .disabled(name.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty)
            Button("キャンセル",role:.cancel) {}
        }
        .sheet(item:$m.form) { edit in Editor(m:m, edit:edit).dynamicTypeSize(textSize).environment(\.font,font).id(edit.id)
                .environment(\.defaultMinListRowHeight,rowHeight)
                .presentationDetents(m.lowerEditor && edit.source.text("kind") != "chat" ? [.medium,.large] : [.large])
                .presentationDragIndicator(m.lowerEditor ? .visible : .automatic) }
    }

    var body: some View {
        ZStack(alignment:.leading) {
            if m.locked {
                VStack(spacing:24) {
                    Spacer()
                    Image(systemName:"lock.fill").font(.system(size:40)).foregroundStyle(.secondary)
                    Text("ロックされています").font(.title2.bold())
                    if !m.error.isEmpty { Text("本人確認ができませんでした。もう一度お試しください。").font(.footnote) }
                    Spacer()
                    Button { m.unlock() } label: {
                        Label("ロックを解除",systemImage:"person.badge.key").frame(maxWidth:.infinity)
                    }.buttonStyle(.borderedProminent).controlSize(.large)
                }.padding(28).background(Color(uiColor:.systemBackground).ignoresSafeArea())
            } else {
                content
                    .background(Shortcuts(m:m))
                    .environment(\.font,font)
                    .dynamicTypeSize(textSize)
                    .environment(\.defaultMinListRowHeight,rowHeight)
                    .tint(look.color("accent"))
                if m.sidebar {
                    Color.black.opacity(0.24).ignoresSafeArea().onTapGesture { m.sidebar = false }
                    SidePanel(m:m).environment(\.font,font).dynamicTypeSize(textSize).transition(.move(edge:.leading))
                }
            }
        }.modifier(Feedback(m:m,editing:false))
        .sheet(isPresented:$m.choosingPane) { PaneChooser(m:m) }
    }
}

private struct Library: View {
    @ObservedObject var m: Mobile
    let tab: String
    @State private var search = ""
    @State private var selected = ""
    @State private var hovered = ""
    private var tasks: Bool { tab == "tasks" }
    private var look:Record { m.home.record("appearance") }
    private var split:Bool { tasks && look.text("panel.overlay") == "0" }
    private var three:Bool { look.text("mobile.columns") == "3" }
    private var current:Record? { m.home.rows("tasks").first(where:{$0.selfID==selected}) ?? m.home.rows("tasks").first }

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
                    ForEach(spaces,id:\.selfID) { chip($0.text("id"),$0.text("badge")+$0.text("name")) }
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
        let meta = [statuses[item.text("status")] ?? "",name,item.text("deadline"),percent == "0" ? "" : percent + "%"]
        return HStack(spacing:12) {
            if tasks {
                Button { m.toggle(item) } label: {
                    Image(systemName:complete ? "checkmark.circle.fill" : "circle")
                        .font(.title2).foregroundStyle(complete ? Color.green : Color.secondary)
                }.accessibilityLabel(complete ? "再開" : "完了")
            } else {
                BotBadge(item:item,tint:botColors[item.text("color")] ?? .orange,moving:m.isRunning(item.selfID))
            }
            Button {
                if split { selected = item.selfID }
                else { m.edit(tasks ? "task" : "bot",item.text("id")) }
            } label: {
                VStack(alignment:.leading,spacing:5) {
                    Text(item.text(tasks ? "title" : "name")).font(.headline).foregroundStyle(.primary)
                    Text(tasks ? meta.filter { !$0.isEmpty }.joined(separator:"  ·  ") : item.text("instructions"))
                        .font(.subheadline).foregroundStyle(item.flag("overdue") ? Color.red : Color.secondary).lineLimit(2)
                    if !item.strings("columns").isEmpty {
                        Text(item.strings("columns").joined(separator:" · ")).font(.caption).foregroundStyle(.secondary)
                    }
                    if !item.strings("labels").isEmpty {
                        Text(item.strings("labels").joined(separator:" · ")).font(.caption).foregroundStyle(.secondary)
                    }
                }.frame(maxWidth:.infinity,alignment:.leading).contentShape(Rectangle())
            }
        }.buttonStyle(.plain).padding(.vertical,["roomy":14.0,"compact":0.0][m.home.text("density")] ?? 6)
    }

    private var side:some View {
        ScrollView {
            VStack(alignment:.leading,spacing:12) {
                Text("ワークスペース").font(.headline)
                chip("","すべて")
                chip("unfiled","未分類")
                ForEach(spaces,id:\.selfID) { chip($0.selfID,$0.text("badge")+$0.text("name")) }
                Button("追加") { m.edit("workspace") }
            }
        }.padding(10).frame(width:190).background(.thinMaterial)
    }

    @ViewBuilder private var detail:some View {
        if let item = current {
            VStack(alignment:.leading,spacing:10) {
                ScrollView {
                    VStack(alignment:.leading,spacing:10) {
                        Text(item.text("title")).font(.title2.bold())
                        Text([statuses[item.text("status")] ?? "",item.text("deadline"),item.text("percent")+"%"].filter{!$0.isEmpty}.joined(separator:"　")).font(.subheadline)
                        Text(item.text("description")).textSelection(.enabled)
                        Text(item.strings("labels").joined(separator:"　")).foregroundStyle(.secondary)
                    }.frame(maxWidth:.infinity,alignment:.leading)
                }
                HStack {
                    Button(item.text("status") == "completed" ? "再開" : "完了") { m.toggle(item) }.buttonStyle(.bordered)
                    Spacer()
                    Button("詳細を編集") { m.edit("task",item.selfID) }.buttonStyle(.borderedProminent)
                }
            }.padding(16).background(.regularMaterial,in:RoundedRectangle(cornerRadius:22)).padding(8)
        }
    }

    var body:some View {
        if split {
            GeometryReader { proxy in
                if proxy.size.width >= 680 {
                    HStack(spacing:0) {
                        if three && proxy.size.width >= 900 {side}
                        results
                        detail.frame(width:proxy.size.width*0.4)
                    }
                } else {
                    VStack(spacing:0) {
                        results
                        if current != nil { detail.frame(height:proxy.size.height*0.37) }
                    }
                }
            }
        } else { results }
    }

    private var results: some View {
        List {
            if tasks { summary }
            else { Text("「bot のみ」は名前と指示を同期します。「bot・記憶・会話の装飾」を選んだ場合は、記憶と使用画像も共有します。").font(.subheadline) }
            Section {
                if m.home.rows(tab).isEmpty {
                    Text("該当する項目がありません").foregroundStyle(.secondary)
                }
                ForEach(m.home.rows(tab),id:\.selfID) { item in
                    row(item)
                        .padding(look.text("list.cards") == "1" ? 10 : 0)
                        .background {
                            if split && current?.selfID == item.selfID {
                                RoundedRectangle(cornerRadius:14).fill(Color.accentColor.opacity(0.14))
                            } else if look.text("list.cards") == "1" {
                                RoundedRectangle(cornerRadius:14).fill(.regularMaterial).shadow(color:.black.opacity(0.08),radius:3,y:2)
                            }
                        }
                        .overlay {
                            if hovered == item.selfID {
                                let feel = look.text("feel")
                                RoundedRectangle(cornerRadius:14).fill(Color.accentColor.opacity(feel=="tint" ? 0.2 : 0.06))
                                    .overlay(RoundedRectangle(cornerRadius:14).stroke(feel=="glass" ? Color.white.opacity(0.6) : Color.accentColor,lineWidth:feel=="crisp" ? 2 : 0.5)).allowsHitTesting(false)
                            }
                        }
                        .onHover { hovered = $0 ? item.selfID : "" }
                        .listRowBackground(m.home.record("appearance").text("panels.float") == "1" ? Color(uiColor:.secondarySystemGroupedBackground).opacity(0.76) : Color(uiColor:.secondarySystemGroupedBackground))
                        .listRowSeparator(m.home.record("appearance").text("list.cards") == "1" ? .hidden : .automatic)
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

extension Dictionary where Key == String, Value == Any {
    var selfID: String { text("id") }
}

struct AgentUsage: View {
    let text: String
    @State private var showing = false

    var body: some View {
        Button { showing = true } label: {
            Label("ACP 使用状況　"+String(text.prefix(55)),systemImage:"gauge").font(.caption).lineLimit(1)
        }.sheet(isPresented:$showing) {
            NavigationStack {
                ScrollView { Text(verbatim:text).textSelection(.enabled).padding() }
                    .navigationTitle("ACP 使用状況")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { Button("閉じる") { showing = false } }
            }.presentationDetents([.medium,.large])
        }
    }
}

private struct Editor: View {
    @ObservedObject var m: Mobile
    let edit: EditForm
    @State private var values: [String:String]
    @State private var discardDraft = false
    @State private var deleting = false
    @State private var browsing = false
    @State private var picking = false
    @State private var removingFile:Record?
    @State private var confirm = false

    init(m: Mobile, edit: EditForm) {
        self.m = m
        self.edit = edit
        var initial = edit.values
        if edit.source.text("kind") == "chat",let connection = try? AIConnection.read(m.profile) {
            initial["model"] = edit.source.text("botModel").isEmpty ? connection.model : edit.source.text("botModel")
            initial["endpoint"] = connection.endpoint
            initial["provider"] = connection.selection(m.home.rows("services"))
        }
        if edit.id == m.form?.id && !m.pendingValues.isEmpty { initial = m.pendingValues }
        _values = State(initialValue:initial)
    }

    private func value(_ id: String) -> Binding<String> {
        Binding(get:{ values[id] ?? "" },set:{ values[id] = $0 })
    }

    @ViewBuilder private func input(_ field: Record) -> some View {
        let key = field.text("id")
        let title = field.text("name")
        let options = field.rows("choices")
        let data = value(key)
        switch key == "botModel" ? "model" : field.text("input") {
        case "font": FontSelection(m:m,label:title,mono:key == "MonoFont",selected:data)
        case "icon": IconSetting(value:data)
        case "style": ChatStyleSetting(title:title,bubbles:key == "bubbles",styles:options,value:data)
        case "time": DailyTimeSetting(title:title,value:data)
        case "model": OptionalModel(title:title,rows:m.availableModels(),selected:data)
        case "number": NumberSetting(title:title,text:data,limits:key == "AiWatchMinutes" ? 1...1440 : 0...999999,unit:key == "AiWatchMinutes" ? "分" : "")

        case "preset":
            ThemeStrip(options:options,values:$values)
            TextField("今のテーマを保存（名前）",text:value("presetName"))
            if !value("presetName").wrappedValue.isEmpty { Text("保存すると現在の配色をテーマに追加します。").font(.caption) }
        case "range":
            let limit = Double(options.first?.text("max") ?? "") ?? 100
            VStack {
                LabeledContent(title,value:data.wrappedValue+"%")
                Slider(value:Binding(get:{Double(data.wrappedValue) ?? 0},set:{data.wrappedValue = String(Int($0))}),in:0...limit,step:1)
            }
        case "color":
            ColorSetting(title:title,key:key,scene:options.first(where:{$0.selfID == values["Scene"]})?.text("name") ?? "",value:data)
        case "choice":
            if key == "TextZoom" { NumberSetting(title:title,text:data,limits:50...200,unit:"%") }
            Picker(key == "TextZoom" ? "倍率の候補" : title,selection:data) {
                if key == "TextZoom" && !options.contains(where:{$0.selfID == data.wrappedValue}) {
                    Text(data.wrappedValue+"%").tag(data.wrappedValue)
                }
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

    @ViewBuilder private func documentActions(_ current: EditForm) -> some View {
        let saved = values.allSatisfy { $0.key == "version" || current.values[$0.key] == $0.value }
        Button { m.showPreview(current,values) } label: { Label("プレビュー",systemImage:"eye") }
        if !current.source.text("id").isEmpty {
            if !saved { Text("ファイルの追加・書き出し・復元の前に編集を保存してください。").font(.footnote) }
            Section {
                if let version = Int(values["version"] ?? "") {
                    Button("この版を復元") { confirm = true }
                        .confirmationDialog("第 \(version) 版を新しい版として保存します。現在の版も履歴に残ります。",isPresented:$confirm,titleVisibility:.visible) {
                            Button("復元") { m.restore(current,version) }
                        }
                }
                Button("保存済みの最新版を ZIP で書き出す") { m.export(artifact:current) }
                Button("素材ファイルを追加（すぐに保存）") { picking = true }
                ForEach(current.source.rows("files"),id:\.selfID) { Text($0.text("name")).textSelection(.enabled) }
            }.disabled(!saved)
        }
    }

    @ViewBuilder private func options(_ source:Record) -> some View {
        let local=values["endpoint"]?.hasPrefix("acp://local/") == true
        Section("接続先") {
            if local, let choice=source.rows("fields").first(where:{$0.selfID=="acpAgent"}) { input(choice) }
            if values["provider"] == "chatgpt" && values["endpoint"] == planEndpoint {
                LabeledContent("サービス",value:"ChatGPT・サインイン")
                Button("今回だけ別の接続先を指定") {values["provider"]=nil;values["endpoint"]="";values["token"]=""}
            } else {
                ForEach(source.rows("fields").filter{ $0.selfID=="endpoint" || ($0.selfID=="token" && !local) },id:\.selfID) { field in
                    input(field)
                }
                if values["provider"] == nil,let field=source.rows("fields").first(where:{$0.selfID=="model"}) {input(field)}
            }
            Text("入力と会話の全文を指定した接続先に送ります。bot の記憶は送りません。").font(.footnote)
        }
        Section("今回の許可") {
            ForEach(source.rows("fields").filter{$0.text("input")=="toggle"},id:\.selfID) { field in
                let key=field.selfID
                input(field)
                    if values[key] == "true" {
                        Text(key == "expanded_read" ? "予定、作業記録、通知、アーティファクト、bot・ルール・ワークスペースの設定などの読み取り結果が接続先に送られます。最大で追加3回の API 利用料がかかります。" : key == "expanded_write" ? "一括変更は最大12件。削除は単独で確認します。自動処理の設定を有効にすると通信や利用料が発生する場合があります。" : key == "propose" ? "タスクなどの変更や有効なプラグインの操作を提案します。操作の定義だけを送り、確認するまで実行しません。" : key == "tools" ? "タスク、担当者、ワークスペース、読み取り専用プラグインの結果を接続先に送信します。最大で追加3回の API 利用料がかかります。" : key == "style" ? "返信時にこの bot の会話の背景色・動きと吹き出しの色を更新します。" : source.text(key == "include" ? "instructions" : "rules")).font(.footnote)
                    }
            }
        }
        Section {
            ChatCommands(m:m,values:$values)
            if m.home.record("jobs").flag("links") || m.home.record("jobs").flag("slack") {
                Button("ブラウザで開いてメッセージに引用") {browsing=true}
            }
        }
        .sheet(isPresented:$browsing) {
            NavigationStack {
                BrowserPane(m:m,initial:values["message"] ?? "") { excerpt in
                    values["message",default:""] += "\n\n"+excerpt
                    browsing = false
                }.toolbar { Button("閉じる") { browsing = false } }
            }
        }
    }

    var body: some View {
        let current = m.form ?? edit
        let source = current.source
        let chat = source.text("kind") == "chat"
        let artifact = source.text("kind") == "artifact"
        let primary = (source.text("kind") == "task" || artifact) ? "title" : (["bot","workspace","person"].contains(source.text("kind")) ? "name" : "")
        let notes = source.strings("notes")
        Group {
        if source.text("kind") == "settings" {
            SettingsScreen(m:m,edit:current,values:$values,input:{AnyView(input($0))})
                .modifier(Feedback(m:m,editing:true))
        } else if chat {
            NativeConversation(m:m,edit:current,values:$values) { options(source) }
                .modifier(Feedback(m:m,editing:true))
            .onChange(of:source.rows("history").count) { _ in if chat { values["message"] = ""; values["policy"] = "false"; values["style"] = "false"; values["tools"] = "false"; values["propose"] = "false"; values["expanded_read"] = "false"; values["expanded_write"] = "false" } }
        } else {
        NavigationStack {
            Form {
                if m.drafts.contains(where:{ $0.edit.id == current.id }) {
                    Button("この下書きを破棄",role:.destructive) { discardDraft = true }
                        .confirmationDialog("下書きを破棄しますか？",isPresented:$discardDraft) {
                            Button("破棄する",role:.destructive) { m.removeDraft(current) }
                        }
                }
                ForEach(source.rows("fields"),id:\.selfID) { field in
                    let key = field.text("id")
                    if key == primary { EmptyView() }
                    else if key == "icon" && source.text("kind") == "bot" {
                        let icon = values[key] ?? ""
                        if !icon.hasPrefix("data:image/png;base64,") && !icon.hasPrefix("custom-") { input(field) }
                        BotImagePicker(m:m,id:source.selfID,icon:value(key))
                    }
                    else if key == "parts" {
                        if values["format"] == "composed" { input(field) }
                    } else if key == "weekdays" {
                        if values["repeat"] == "week" { input(field) }
                    } else if !["every","from","at"].contains(key) || values["repeat"] != "" {
                        input(field)
                    }
                }
                if !source.rows("plugins").isEmpty || !source.text("pluginError").isEmpty { PluginDetails(m:m,source:source) }
                if artifact { documentActions(current) }
                if ["task","schedule"].contains(source.text("kind")) && !source.selfID.isEmpty {
                    Section("添付") {
                        Button("ファイルを添付（すぐに保存）") { picking = true }
                        ForEach(m.form?.source.rows("files") ?? [],id:\.selfID) { file in
                            HStack {
                                Button { m.export(file,schedule:source.text("kind")=="schedule") } label: { Label(file.text("name"),systemImage:"square.and.arrow.up") }
                                Spacer()
                                Button(role:.destructive) { removingFile = file } label: { Image(systemName:"trash") }
                                    .accessibilityLabel("添付を削除")
                            }.buttonStyle(.borderless)
                        }
                    }
                    .confirmationDialog("添付を削除しますか？",isPresented:Binding(get:{removingFile != nil},set:{if !$0 {removingFile=nil}}),titleVisibility:.visible,presenting:removingFile) { selected in
                        Button("削除",role:.destructive) { m.detach(selected,from:current) }
                    } message: { selected in Text(selected.text("name")) }
                }
                if !source.selfID.isEmpty && ["task","workspace","person","artifact","bot","schedule","rule","routine","catch"].contains(source.text("kind")) {
                    Button("この項目を削除",role:.destructive) { deleting = true }
                    .confirmationDialog("この項目を削除しますか？",isPresented:$deleting,titleVisibility:.visible) {
                        Button("削除",role:.destructive) { m.deleteItem(current) }
                    } message: {
                        Text(source.text("kind") == "workspace" ? "子ワークスペースやここだけに所属するタスク、担当者も削除されます。" : "関連するデータと未保存の編集も失われる場合があります。")
                    }
                }
                if !notes.isEmpty {
                    Section(source.text("kind") == "task" ? "コメントと履歴" : "") {
                        ForEach(notes.indices,id:\.self) { Text(notes[$0]).font(.subheadline).textSelection(.enabled) }
                    }
                }
            }.scrollDismissesKeyboard(.interactively)
            .disabled(m.busy)
            .onChange(of:current.values["stamp"]) { _ in if artifact { values = current.values } }
            .navigationTitle(source.text("title")).navigationBarTitleDisplayMode(.inline)
            .safeAreaInset(edge:.bottom) {
                VStack(spacing:10) {
                    if let field = source.rows("fields").first(where: { $0.text("id") == primary }) {
                        TextField(field.text("name"),text:value(primary),axis:.vertical)
                            .lineLimit(1...3).textFieldStyle(.roundedBorder)
                    }
                    HStack {
                        Button("閉じる") { m.form = nil }
                        Spacer()
                        if source.text("kind") != "stats" {
                            if values != current.values { Button("後で続ける") { m.keepDraft(current,values) } }
                            Button("保存") { m.save(current,values) }.buttonStyle(.borderedProminent)
                        }
                    }
                }.disabled(m.busy).padding(.horizontal,16).padding(.vertical,10).floatingGlass().padding(.horizontal,10).padding(.bottom,5)
            }
        }.interactiveDismissDisabled(m.busy || values != current.values)
        .fileImporter(isPresented:$picking,allowedContentTypes:[.item]) { m.receive($0,task:source.text("id"),artifact:artifact ? current : nil,schedule:source.text("kind")=="schedule") }
        .sheet(item:$m.preview) { DocumentPreview(document:$0.source) }
        .modifier(Feedback(m:m,editing:true))
        }
        }.onChange(of:values["endpoint"]) { next in
            if chat,let id=values["provider"],let row=m.home.rows("services").first(where:{$0.selfID==id}),
               let config=try? AIConnection.choice(row,options:m.home.rows("services"),original:AIConnection.read(m.profile),profile:m.profile),next != config.endpoint {
                values["provider"]=nil
                values["token"]=""
            }
        }.onChange(of:values) { next in
            if m.form?.id == edit.id {
                m.pendingValues = next
                if chat { m.pendingValues["token"] = "" }
            }
        }
    }
}

private struct Tools: View {
    @ObservedObject var m: Mobile
    let page:String
    let preview:Bool
    @State private var name = ""
    @State private var importing = false
    var body: some View {
        List {
            switch page {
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
                let person = page == "担当者"
                let kind = person ? "person" : "workspace"
                Button(page + "を追加") { m.edit(kind) }
                ForEach(m.home.rows(person ? "people" : "workspaces"),id:\.selfID) { row in
                    Button(row.text("badge")+row.text("name")) { m.edit(kind,row.text("id")) }
                }
            case "ホーム":
                Section("期限が近いタスク") {
                    ForEach(m.home.rows("tasks").filter{!$0.text("deadline").isEmpty && $0.text("status") != "completed"}.sorted{$0.text("deadline")<$1.text("deadline")}.prefix(8),id:\.selfID) { task in
                        Button(task.text("title")) { m.edit("task",task.selfID) }
                    }
                }
                Section("ワークスペース") {
                    ForEach(m.home.rows("workspaces"),id:\.selfID) { space in
                        Button(space.text("name")) { m.workspace = space.selfID;m.navigate("tasks") }
                    }
                }
            case "会話の一覧": ConversationHistory(m:m,current:"",actor:"",open:{bot,id in m.conversation(bot,id:id)})
            case "タイマー","ポモドーロ": Clocks(m:m,focus:page == "ポモドーロ")
            case "最近の外部通知": IncomingList(m:m)
            case "アーティファクト", "定時タスク", "bot ルーティン", "AI ルール", "外部通知のルール":
                let kind = ["アーティファクト":"artifact","定時タスク":"schedule","bot ルーティン":"routine","外部通知のルール":"catch"][page] ?? "rule"
                if kind == "routine" { Text(m.home.record("jobs").flag("auto") ? "アプリの使用中に実行します。結果は bot の会話から確認できます。" : "予定を確認して会話で実行します。自動送信はしません。").font(.footnote) }
                if kind == "rule" { Text("送信するルールを会話で確認できます。").font(.footnote) }
                Button(page + "を追加") { m.edit(kind) }
                ForEach(m.home.rows(kind),id:\.selfID) { row in
                    Button { m.edit(kind,row.text("id")) } label: {
                        VStack(alignment:.leading,spacing:6) {
                            Text(row.text("name"))
                            Text(row.text("detail")).font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    if kind == "catch" { RemoveFilter(m:m,id:row.selfID) }
                    if kind == "routine" {
                        Button("会話で実行") { m.conversation(row.text("bot"),routine:row.text("id")) }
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
                    Text("プロファイルの ZIP を新しいプロファイルで開きます。元のプロファイルはそのまま残ります。")
                    Button("ZIP から読み込む") { importing = true }
                }
                Section {
                    Text("書き出す ZIP は暗号化されません。添付や bot の記憶など機密情報を含む場合があります。安全な場所に保管してください。")
                    Button("このプロファイルを書き出す") { m.export() }
                }
            default: EmptyView()
            }
        }.task {
            guard !preview, ["タイマー","ポモドーロ"].contains(page) else { return }
            while !Task.isCancelled {
                if m.form == nil && m.error.isEmpty && !m.busy { m.tick() }
                try? await Task.sleep(nanoseconds:1_000_000_000)
            }
        }.fileImporter(isPresented:$importing,allowedContentTypes:[.zip]) { m.receive($0) }
    }
}

private struct SyncPanel: View {
    @ObservedObject var m: Mobile

    @ViewBuilder private var connect: some View {
        Section {
            Text("1 / 3　接続").font(.headline)
            Text("同じ LAN のスマホ同士で同期できます。両方で同じ範囲を選び、一方で「接続を待つ」を押し、表示されたアドレスとポートを相手に入力します。PC は「設定 → 連携と同期 → 端末間同期」を開きます。")
            Picker("同期範囲",selection:$m.scope) {
                ForEach(["tasks","bots","profile","work","bot_details"],id:\.self) { Text(scopes[$0] ?? "").tag($0) }
            }
            Text(m.scope == "bot_details" ? "全 bot の名前・指示に加え、記憶、アイコン、吹き出し、背景と使用画像を送ります。記憶に秘密情報がないか確認してください。会話履歴・自動実行・キーは含みません。" : m.scope == "work" ? "「仕事一式」はワークスペース、タスクの詳細と親子・副所属、繰り返し条件、コメント、添付、アーティファクトと素材を送ります。ファイルの内容も共有されます。bot・キー・削除は対象外です。" : "タスクはタイトル・説明・状態・期限・主所属を共有します。bot は名前と指示だけが対象です。指示に秘密情報がないか確認してください。").font(.footnote)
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
                        Text("2 / 3　照合").font(.headline)
                        Text(m.code).font(.title2.monospaced())
                        Text("相手の画面と同期範囲、コードの全桁を照合してください。一つでも違えば中止してください。")
                        Button("一致したので承認") { m.approve() }.disabled(m.busy)
                    }
                }
                if m.phase == "受信内容の確認" {
                    Text("3 / 3　受信内容を確認して反映").font(.headline)
                    if m.changes.isEmpty { Text("受信した変更はありません") }
                    ForEach(m.changes.indices,id:\.self) { difference($0) }
                    Button("この端末に反映") { m.apply() }
                        .disabled(m.busy || m.conflicts.contains { m.choices[$0] == nil })
                }
            }
        }
    }
}

struct ProposalReview:View {
    @ObservedObject var m:Mobile
    let edit:EditForm
    let request:Record
    @State private var reviewing = false
    @State private var confirmedRemoval = false

    var body:some View {
        Button("変更案を確認") { confirmedRemoval=false;reviewing = true }
            .buttonStyle(.borderedProminent)
            .sheet(isPresented:$reviewing) {
                NavigationStack {
                    ScrollView {
                        VStack(alignment:.leading,spacing:16) {
                            Text(verbatim:request.text("label")).font(.headline)
                            if !request.text("target").isEmpty { Text(verbatim:request.text("target")) }
                            Text(verbatim:request.text("name")).font(.caption.monospaced())
                            Text(verbatim:request.text("args")).font(.body.monospaced()).textSelection(.enabled)
                            Text("このプロファイルに反映します。実行結果は自動で送信しません。").font(.footnote)
                        }.frame(maxWidth:.infinity,alignment:.leading).padding()
                    }.navigationTitle("変更案の確認")
                    .safeAreaInset(edge:.bottom) {
                        VStack {
                            if request.flag("destructive") {
                                Toggle("削除・取り消しの対象と影響を確認しました",isOn:$confirmedRemoval)
                            }
                            Button("今回だけ実行") { reviewing = false; m.review(edit,approve:true) }
                                .disabled(request.flag("destructive") && !confirmedRemoval)
                                .buttonStyle(.borderedProminent)
                            Button("変更案を取り消す") { reviewing = false; m.review(edit,approve:false) }
                        }.disabled(m.busy || m.locked).padding()
                    }
                }
            }
            .onChange(of:m.locked) { if $0 { reviewing = false } }
    }
}

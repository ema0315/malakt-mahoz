import SwiftUI
import UniformTypeIdentifiers

struct ConversationHistory:View {
    @ObservedObject var m:Mobile
    let current:String
    let actor:String
    let open:(String,String?) -> Void
    @State private var search = ""
    @State private var filter = ""
    @State private var deletion:Record?
    private var visible:[Record] {
        m.home.rows("chats").filter { item in
            (filter.isEmpty || item.text("bot") == filter) &&
            (search.isEmpty || (item.text("title")+" "+item.text("preview")).localizedCaseInsensitiveContains(search))
        }
    }

    var body:some View {
        VStack(alignment:.leading,spacing:12) {
            HStack {
                Image(systemName:"magnifyingglass")
                TextField("検索",text:$search).autocorrectionDisabled()
                if !search.isEmpty { Button { search = "" } label:{ Image(systemName:"xmark.circle.fill") } }
                Button { open(filter.isEmpty ? (actor.isEmpty ? m.home.text("mainBotId") : actor) : filter,nil) } label:{ Image(systemName:"plus").frame(width:34,height:34) }.accessibilityLabel("新しい会話")
            }.padding(.horizontal,10).background(.quaternary,in:RoundedRectangle(cornerRadius:12))
            ScrollView(.horizontal,showsIndicators:false) {
                HStack {
                    ForEach(m.home.rows("bots"),id:\.selfID) { bot in
                        Button { filter = filter == bot.selfID ? "" : bot.selfID } label: {
                            VStack {
                                BotBadge(item:bot,tint:botColors[bot.text("color")] ?? .accentColor,moving:m.isRunning(bot.selfID),size:38)
                                    .overlay(alignment:.bottomTrailing) {
                                        if bot.selfID == m.home.text("mainBotId") { Image(systemName:"star.fill").foregroundStyle(.orange).font(.caption) }
                                    }
                                Text(verbatim:bot.text("name")).font(.caption).lineLimit(1)
                            }.frame(width:68,height:76).background(filter == bot.selfID ? Color.accentColor.opacity(0.16) : Color.clear,in:RoundedRectangle(cornerRadius:14))
                        }.buttonStyle(.plain)
                    }
                }
            }
            if visible.isEmpty {
                Text(search.isEmpty ? "会話はまだありません" : "見つかりません").font(.subheadline)
                    .frame(maxWidth:.infinity).padding(.top,34)
            }
            ScrollView {
                LazyVStack(spacing:6) {
                    ForEach(visible,id:\.selfID) { item in
                        HStack {
                            Button { open(item.text("bot"),item.selfID) } label: {
                                VStack(alignment:.leading,spacing:4) {
                                    Text(verbatim:item.text("title")).lineLimit(1)
                                    Text(verbatim:item.text("preview")).lineLimit(2).foregroundStyle(.secondary).font(.caption)
                                }.frame(maxWidth:.infinity,alignment:.leading).contentShape(Rectangle())
                            }.buttonStyle(.plain)
                            Button { deletion=item } label: { Image(systemName:"trash").frame(width:36,height:44) }.accessibilityLabel("会話を消す")
                        }.padding(8).background(item.selfID == current ? Color.accentColor.opacity(0.16) : Color.clear,in:RoundedRectangle(cornerRadius:12))
                    }
                }
            }.scrollDismissesKeyboard(.interactively)
        }.padding(12).frame(maxWidth:.infinity,maxHeight:.infinity,alignment:.topLeading)
        .alert("会話を消しますか？",isPresented:Binding(get:{deletion != nil},set:{if !$0 {deletion=nil}}),presenting:deletion) { row in
            Button("消す",role:.destructive) { m.deleteChat(row) }
            Button("キャンセル",role:.cancel) {}
        } message:{ item in Text(item.text("title")+" の会話履歴は復元できません。") }
    }
}

struct NativeConversation<Options:View>:View {
    @ObservedObject var m:Mobile
    let edit:EditForm
    @Binding var values:[String:String]
    @ViewBuilder let options:() -> Options
    @State private var history = false
    @State private var panel = ""
    @State private var attach = false
    @State private var confirming = false
    @State private var target:(() -> Void)?
    @State private var fetching = false
    @State private var note = ""
    @Environment(\.accessibilityReduceMotion) private var reduced
    private var source:Record { edit.source }
    private var actor:String { source.text("bot") }
    private var bot:Record { m.home.rows("bots").first(where:{$0.selfID == actor}) ?? [:] }
    private var message:String { values["message"] ?? "" }
    private var service:Record {
        let rows = m.home.rows("services")
        if let key = values["provider"],let row = rows.first(where:{$0.selfID == key}) {return row}
        return rows.first(where:{$0.text("url")==values["endpoint"] && !$0.text("url").isEmpty}) ?? [:]
    }
    private var models:[Record] {
        let cached = m.modelCache[m.profile+"."+service.selfID+"."+(values["endpoint"] ?? "")]
        var rows = cached ?? service.rows("models")
        let key = values["model"] ?? ""
        if !key.isEmpty && !rows.contains(where:{$0.selfID==key}) {
            rows.append(["id":key,"name":key=="default" ? "エージェントの標準" : key,"group":"選択中"])
        }
        return rows
    }
    private var enabled:[String] {
        source.rows("fields").filter{$0.text("input")=="toggle" && values[$0.selfID]=="true"}.map{$0.text("name")}
    }
    private func toggleHistory(_ value:Bool) {
        withAnimation(reduced ? nil : .easeOut(duration:0.23)) { history = value }
    }
    private func leave(_ action:@escaping ()->Void) {
        if message.isEmpty || message==edit.values["message"] { action() }
        else { target = action;confirming = true }
    }
    private func open(_ bot:String,_ id:String? = nil) {
        toggleHistory(false)
        if id == source.selfID {return}
        leave { m.conversation(bot,id:id) }
    }
    private func settings(_ id:String = "") {
        leave { m.edit("settings",aiSettings:true,service:id) }
    }
    private func pick(_ id:String) {
        guard let row = m.home.rows("services").first(where:{$0.selfID == id}) else {return}
        do {
            let saved = try AIConnection.read(m.profile)
            let config = try AIConnection.choice(row,options:m.home.rows("services"),original:saved,profile:m.profile)
            let stored = try AIConnection.read("option."+id+"."+m.profile)
            guard saved == config || stored != nil else { settings(id);return }
            values["endpoint"] = config.endpoint
            values["provider"] = config.values["provider"]
            values["token"] = ""
            values["model"] = config.model
            values["selectedModel"] = "true"
            values["acpAgent"] = "profile"
        } catch { m.error = error.localizedDescription }
    }
    @MainActor private func refreshModels() async {
        guard let url = values["endpoint"],!url.isEmpty else {return}
        let profile = m.profile
        let id = service.selfID
        let key = profile+"."+id+"."+url
        let acp = url.hasPrefix("acp://") || url.hasPrefix("wss://")
        note = ""
        guard !fetching,!id.isEmpty else { return }
        fetching = true
        defer {fetching = false}
        do {
            let saved = try AIConnection.read(profile)
            let config = try AIConnection.choice(service,options:m.home.rows("services"),original:saved,profile:profile)
            guard config.endpoint == url else {return}
            var fields = config.values
            fields["provider"] = id
            let result = try await m.send("native",["action":acp ? "acp":"models","values":fields],target:profile)
            guard !Task.isCancelled,profile==m.profile,!m.locked,url==values["endpoint"] else {return}
            if acp {
                let list:[Record] = result.strings("models").filter{$0 != "default"}.map{["id":$0,"name":$0,"group":"利用可能なモデル"]}
                m.modelCache[key] = [["id":"default","name":"エージェントの標準","group":"おすすめ"]]+list
            } else { m.modelCache[key] = result.rows("models") }
        } catch { if !Task.isCancelled { note = "一覧を取得できませんでした" } }
    }
    private func icon(_ name:String,_ label:String,_ action:@escaping ()->Void)->some View {
        Button(action:action) { Image(systemName:name).frame(width:40,height:40).contentShape(Circle()) }
            .buttonStyle(.plain).floatingGlass(radius:20,interactive:true).accessibilityLabel(label)
    }
    private var header:some View {
        HStack(spacing:6) {
            icon("clock.arrow.circlepath","会話履歴"){ toggleHistory(!history) }
            Spacer(minLength:0)
            Menu {
                ForEach(m.home.rows("bots"),id:\.selfID) { row in
                    Button { open(row.selfID) } label:{ Label(row.text("name"),systemImage:actor == row.selfID ? "checkmark":"bubble.left") }
                }
                Button("bot を追加"){ leave {m.edit("bot")} }
                Button("bot を編集"){ leave {m.edit("bot",actor)} }
            } label: {
                HStack(spacing:6) {
                    BotBadge(item:bot,tint:.accentColor,moving:m.isRunning(actor),size:24)
                        .overlay(alignment:.bottomTrailing) { if actor == m.home.text("mainBotId") { Image(systemName:"star.fill").font(.caption2).foregroundStyle(.orange) } }
                    Text(verbatim:source.text("title")).lineLimit(1)
                    Image(systemName:"chevron.down").font(.caption)
                }.padding(.horizontal,12).frame(height:40).floatingGlass(radius:22,interactive:true)
            }
            Spacer(minLength:0)
            icon("plus.bubble","新しい会話"){open(actor)}
            Menu {
                Button("設定"){settings()}
                Button("今回の送信設定"){ panel = "options" }
                Button("シェルを開く"){leave {m.form=nil;m.go(Location(tab:"more",page:"ターミナル"))}}
                Button("別ウィンドウで開く"){
                    leave {
                        m.form=nil
                        m.openWindow(pane:["name":source.text("title"),"bot":actor,"tab":"bots","chat":source.selfID,"workspace":m.workspace])
                    }
                }
                Button("AI の実行履歴"){panel="runs"}
                if let reply = source.rows("history").last(where:{$0.text("k")=="assistant"}) {
                    Button("回答からアーティファクトを作る"){leave {m.edit("artifact",draft:reply.text("t"))}}
                }
                Button("会話の背景・吹き出しを編集"){leave {m.edit("bot",actor)}}
                if !message.isEmpty && source.text("routine").isEmpty { Button("後で続ける"){m.keepDraft(edit,values)} }
                if m.drafts.contains(where:{$0.edit.id==edit.id}) { Button("この下書きを破棄",role:.destructive){panel="draft"} }
            } label: { Image(systemName:"ellipsis").frame(width:40,height:40).floatingGlass(radius:20,interactive:true) }
            icon("xmark","閉じる"){ leave {m.form=nil} }
        }.padding(.horizontal,10).padding(.vertical,8).disabled(m.busy)
    }

    private var thread:some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing:12) {
                    if source.rows("history").isEmpty && !m.isRunning(actor) {
                        VStack(spacing:12) {
                            Button {leave {m.edit("bot",actor)}} label: {
                                VStack(spacing:10) {
                                    BotBadge(item:bot,tint:botColors[bot.text("color")] ?? .secondary,size:64)
                                    Text(verbatim:source.text("title")).font(.headline)
                                }
                            }.buttonStyle(.plain)
                            if values["endpoint"]?.isEmpty != false {
                                Button {settings()} label:{ Label("接続先を設定",systemImage:"gearshape") }.buttonStyle(.bordered)
                            }
                        }.padding(14).background(.thinMaterial.opacity(source.record("look").rows("layers").isEmpty ? 0 : 1),in:RoundedRectangle(cornerRadius:24)).padding(.top,36)
                    } else {
                        ConversationStyle(source:source)
                    }
                    if m.isRunning(actor) {
                        Text(verbatim:message).padding(12).background(.thinMaterial,in:RoundedRectangle(cornerRadius:16)).frame(maxWidth:.infinity,alignment:.trailing)
                        HStack { ProgressView();Text("応答を待っています");Spacer() }.padding(12).background(.thinMaterial,in:Capsule())
                    }
                    if !source.text("result").isEmpty {
                        DisclosureGroup("端末での実行結果") { Text(verbatim:source.text("result")).font(.footnote.monospaced()).textSelection(.enabled) }
                            .padding().background(.regularMaterial,in:RoundedRectangle(cornerRadius:18))
                    }
                    Color.clear.frame(height:1).id("end")
                }.padding(.horizontal,12).frame(maxWidth:.infinity)
            }.scrollDismissesKeyboard(.interactively)
            .background { ChatBackground(source:source) }
            .onAppear { proxy.scrollTo("end",anchor:.bottom) }
            .onChange(of:source.rows("history").count) { _ in proxy.scrollTo("end",anchor:.bottom) }
            .onChange(of:m.isRunning(actor)) { _ in proxy.scrollTo("end",anchor:.bottom) }
        }
    }

    private var composer:some View {
        VStack(spacing:6) {
            if !source.text("acpUsage").isEmpty { AgentUsage(text:source.text("acpUsage")) }
            if let pending = source["pending"] as? Record { ProposalReview(m:m,edit:edit,request:pending) }
            if !enabled.isEmpty {
                Button(enabled.joined(separator:" · ")) { panel = "options" }.font(.caption).lineLimit(2)
            }
            HStack(spacing:8) {
                Button { attach = true } label:{ Image(systemName:"plus").frame(width:36,height:40) }.accessibilityLabel("テキストファイルを添付")
                TextField(source.text("title")+" に聞く",text:Binding(get:{message},set:{values["message"]=$0}),axis:.vertical)
                    .lineLimit(1...6).accessibilityLabel("メッセージ")
                Button { m.save(edit,values) } label:{
                    Image(systemName:"arrow.up").font(.headline).frame(width:38,height:38)
                }.buttonStyle(.plain).foregroundStyle(.white).background(Color.accentColor,in:Circle()).accessibilityLabel("送信")
                    .disabled(message.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty || source["pending"] is Record || values["endpoint"]?.isEmpty != false)
            }.padding(6).floatingGlass(radius:26)
            HStack(spacing:12) {
                Button {panel = "services"} label: {
                    HStack(spacing:3){Text(service.text("name").isEmpty ? "サービス":service.text("name"));Image(systemName:"chevron.down").font(.caption2)}
                }
                Button {panel = "models"} label:{
                    let id = values["model"] ?? ""
                    let label = models.first(where:{$0.selfID == id})?.text("name") ?? id
                    HStack(spacing:3){Text(verbatim:label.isEmpty ? "モデル" : label);Image(systemName:"chevron.down").font(.caption2)}
                }
                let effort = values["effort"] ?? m.home.text("effort")
                Menu {
                    ForEach(["default","low","medium","high","xhigh","max"],id:\.self) { key in
                        Button(key=="default" ? "標準" : key) { values["effort"]=key }
                    }
                } label:{Text(effort.isEmpty || effort=="default" ? "標準 ⌄" : effort+" ⌄")}
                Spacer(minLength:0)
                Button { panel="options" } label:{Image(systemName:"slider.horizontal.3").frame(width:36,height:36)}.accessibilityLabel("今回の送信設定")
            }.font(.subheadline).lineLimit(1).padding(.leading,10)
        }.padding(.horizontal,12).padding(.vertical,6).disabled(m.busy)
    }

    private var presenting:Binding<Bool> { Binding(get:{!panel.isEmpty && panel != "draft"},set:{ if !$0 {panel = ""} }) }

    @ViewBuilder private var presented:some View {
        switch panel {
        case "services":
            ChoiceList(rows:m.home.rows("services"),selected:Binding(get:{service.selfID},set:pick),services:true)
        case "models":
            ChoiceList(rows:models,selected:Binding(get:{values["model"] ?? ""},set:{ values["model"]=$0;values["selectedModel"]="true" }),allowCustom:service.text("kind")=="custom")
                .safeAreaInset(edge:.bottom) {
                    if fetching { ProgressView() }
                    else if !note.isEmpty { Button(note+"・再試行") { Task {await refreshModels()} } }
                }.task { if !["agent","acp","wss"].contains(service.text("kind")) { await refreshModels() } }
                .safeAreaInset(edge:.bottom) {
                    if ["agent","acp","wss"].contains(service.text("kind")) && !fetching { Button("接続を確認・モデルを取得"){Task {await refreshModels()}} }
                }
        case "runs":
            NavigationStack {
                List(m.home.rows("chats"),id:\.selfID) { item in
                    Button { panel="";open(item.text("bot"),item.selfID) } label:{
                        VStack(alignment:.leading) {
                            Text(verbatim:item.text("title")).lineLimit(1)
                            Text([item.text("model"),item.text("elapsed").isEmpty ? "" : item.text("elapsed")+" ms"].joined(separator:" ")).font(.caption)
                            Text(verbatim:item.text("preview")).font(.footnote).lineLimit(2)
                        }
                    }
                }.navigationTitle("AI の実行履歴").toolbar {Button("閉じる"){panel=""}}
            }
        default:
            NavigationStack {
                Form { options() }.navigationTitle("今回の送信設定").navigationBarTitleDisplayMode(.inline)
                    .toolbar {Button("完了"){panel=""}}
            }
        }
    }

    var body:some View {
        VStack(spacing:0) {
            header
            ZStack(alignment:.leading) {
                VStack(spacing:0) { thread;composer }
                if history {
                    Color.black.opacity(0.26).onTapGesture{toggleHistory(false)}
                    ConversationHistory(m:m,current:source.selfID,actor:actor,open:open)
                        .frame(maxWidth:326).floatingGlass(radius:24).padding(6).transition(.move(edge:.leading))
                }
            }.clipped()
        }
        .simultaneousGesture(DragGesture(minimumDistance:22).onEnded { value in
            guard abs(value.translation.width) > 64 && abs(value.translation.width) > abs(value.translation.height)*1.6 && !m.busy else {return}
            toggleHistory(value.translation.width > 0)
        })
        .sheet(isPresented:presenting) { presented }
        .interactiveDismissDisabled(m.busy || !message.isEmpty)
        .alert("メッセージが未送信です",isPresented:$confirming) {
            if source.text("routine").isEmpty {
                Button("下書きに残す"){m.keepDraft(edit,values,close:false);if m.error.isEmpty {target?()};target=nil}
            }
            Button("破棄して続ける",role:.destructive){target?();target=nil}
            Button("編集に戻る",role:.cancel){target=nil}
        } message:{Text("破棄すると、入力中のメッセージは失われます。")}
        .alert("下書きを破棄しますか？",isPresented:Binding(get:{panel=="draft"},set:{_ in panel=""})) {
            Button("破棄する",role:.destructive){m.removeDraft(edit)}
            Button("キャンセル",role:.cancel){}
        }
        .fileImporter(isPresented:$attach,allowedContentTypes:[.plainText,.json,.sourceCode,.commaSeparatedText]) { result in
            guard case let .success(url) = result else {return}
            let access=url.startAccessingSecurityScopedResource()
            defer {if access {url.stopAccessingSecurityScopedResource()}}
            guard let size=try? url.resourceValues(forKeys:[.fileSizeKey]).fileSize,size <= 131072,
                  let text=try? String(contentsOf:url,encoding:.utf8) else {m.error="128 KB 以内の UTF-8 テキストを選んでください";return}
            values["message",default:""] += "\n"+url.lastPathComponent+"\n"+text
        }
        #if NAVIGATION_TEST
        .onChange(of:m.showChoices){ value in history = value=="history" }
        #endif
    }
}

import SwiftUI
import UIKit
import WebKit

@MainActor
enum NavigationTest {
    private static func control(_ id: String, in view: UIView) -> UIButton? {
        if let button = view as? UIButton, button.accessibilityIdentifier == id {
            return button
        }
        for child in view.subviews {
            if let result = control(id, in: child) { return result }
        }
        return nil
    }

    private static func list(in view:UIView) -> UICollectionView? {
        if let v = view as? UICollectionView, v.accessibilityIdentifier == "other-menu", v.numberOfSections > 0 && v.contentSize.height > 300 { return v }
        for child in view.subviews { if let v = list(in:child) { return v } }
        return nil
    }

    private static func preview(in view: UIView) -> WKWebView? {
        if let page = view as? WKWebView { return page }
        for child in view.subviews {
            if let page = preview(in:child) { return page }
        }
        return nil
    }

    private static func reachable(_ button: UIButton, in window: UIWindow) -> Bool {
        let point = button.convert(CGPoint(x: button.bounds.midX, y: button.bounds.midY), to: window)
        guard let hit = window.hitTest(point, with: nil) else { return false }
        return hit === button || hit.isDescendant(of: button)
    }

    private static func fail(_ line: Int = #line) -> Never {
        print("Navigation test stopped at line \(line)")
        fflush(stdout)
        exit(1)
    }

    private static func waitFor(_ label: String, _ check: () async -> Bool) async {
        for _ in 0..<100 {
            if await check() { return }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
        print("Navigation test failed: \(label)")
        exit(1)
    }

    static func run(window: UIWindow, m: Mobile) async {
        func idle() async {
            await waitFor("ready") { !m.busy }
            if !m.error.isEmpty {
                print(m.error)
                fail()
            }
        }
        func tap(_ id: String) async {
            await idle()
            await waitFor(id) {
                guard let button = control(id, in: window), reachable(button, in: window) else { return false }
                button.sendActions(for: .primaryActionTriggered)
                return true
            }
            await idle()
        }
        func expect(_ id: String, title: String? = nil) async {
            await waitFor(id) {
                let shown = window.rootViewController?.presentedViewController
                guard (shown != nil) == (title != nil), shown?.isBeingPresented != true,
                      shown?.isBeingDismissed != true, m.tab == id, m.form?.source.text("title") == title,
                      let add = control("add", in:window) else { return false }
                for tab in ["tasks", "bots", "sync", "more"] {
                    guard let button = control(tab, in:window),
                          button.accessibilityTraits.contains(.selected) == (tab == id),
                          reachable(button, in:window) == (title == nil) else { return false }
                }
                return reachable(add, in:window) == (title == nil && (id == "tasks" || id == "bots"))
            }
        }
        func save(_ changes: [String:String]) async {
            await idle()
            guard let edit = m.form else { fail() }
            await expect(m.tab,title:edit.source.text("title"))
            m.save(edit,edit.values.merging(changes) { _, v in v })
            await idle()
            await expect(m.tab)
        }
        func capture(_ name: String) async {
            await idle()
            try? await Task.sleep(nanoseconds:900_000_000)
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("screen-" + name + ".png")
            let page = preview(in:window)
            let snapshot = try? await page?.takeSnapshot(configuration:nil)
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let image = UIGraphicsImageRenderer(bounds:window.bounds,format:format).image { _ in
                window.drawHierarchy(in:window.bounds, afterScreenUpdates:true)
                if let page, let snapshot {
                    snapshot.draw(in:page.convert(page.bounds,to:window))
                }
            }
            guard let bytes = image.pngData() else { fail() }
            do { try bytes.write(to:url) } catch { fail() }
            print("Captured \(name)")
            fflush(stdout)
            await idle()
        }
        await waitFor("foreground scene") {
            guard let scene = window.windowScene, let delegate = scene.delegate as? SceneDelegate else { return false }
            return scene.activationState == .foregroundActive && delegate.window === window &&
                window.isKeyWindow && window.rootViewController?.viewIfLoaded?.window === window
        }
        await idle()
        await waitFor("dark appearance") { window.traitCollection.userInterfaceStyle == .dark }
        m.choose(nil,"k6cs3n")
        await idle()
        let key = m.profile
        await expect("tasks")
        m.edit("workspace")
        await save(["name":"m5zx82"])
        await tap("add")
        await expect("tasks",title:"タスクを追加")
        m.navigate("bots")
        await expect("tasks",title:"タスクを追加")
        await save(["title":"吾輩は猫である。","description":"名前はまだ無い。","status":"in_process"])
        guard let task = m.home.rows("tasks").first, task.text("workspace") == m.workspace,
              task.text("title") == "吾輩は猫である。" else { fail() }
        m.workspace = "unfiled"
        m.refresh()
        m.workspace = task.text("workspace")
        m.refresh()
        await idle()
        guard m.home.rows("tasks").first?.text("id") == task.text("id") else { fail() }
        await capture("01")
        m.edit("task",task.text("id"))
        await idle()
        await capture("02")
        await save(["comment":"名前はまだ無い。"])
        m.toggle(task)
        await idle()
        await tap("bots")
        await expect("bots")
        await tap("add")
        await expect("bots",title:"botを追加")
        await save(["name":"5bep7f","instructions":"吾輩は猫である。"])
        guard m.home.rows("bots").contains(where: { $0.text("name") == "5bep7f" }) else { fail() }
        await capture("03")
        guard let bot = m.home.rows("bots").first(where: { $0.text("name") == "5bep7f" }) else { fail() }
        m.edit("bot",bot.text("id"))
        await idle()
        await save(["background":"image:dusk fade:#182134,#31234a,alpha=0.35 sparkle:#ffeedd,shape=star,count=18","motion":"bounce","checkIn":"09:05","botModel":"xn3v7k"])
        guard m.home.rows("bots").first(where:{ $0.text("id") == bot.text("id") })?.text("motion") == "bounce" else { fail() }
        m.conversation(bot.text("id"))
        await idle()
        guard m.form?.source.record("look").strings("effects") == ["sparkle"] else { fail() }
        guard let layers=m.form?.source.record("look").rows("layers"),layers.count==3,
              layers.first?.text("kind")=="image",layers.last?.text("shape")=="star" else {fail()}
        print("Bot motion and conversation effects passed")
        await expect("bots",title:"5bep7f")
        guard m.form?.values["include"] == "false" && m.form?.values["token"] == "" else { fail() }
        guard m.form?.values["propose"] == "false",m.form?.values["tools"] == "false",
              m.form?.source.rows("fields").contains(where:{$0.selfID == "propose" && $0.text("input") == "toggle"}) == true else { fail() }
        await capture("03-chat")
        do {
            let profile = UUID().uuidString
            guard let edit = m.form else {fail()}
            let draft = ResumeDraft(edit:edit,values:["message":"4qr2y5","token":"j6y25c","expanded_read":"true"])
            try ResumeDraft.write([draft],profile:profile)
            let saved = try ResumeDraft.read(profile)
            let file = try ResumeDraft.location(profile)
            let raw = try String(contentsOf:file,encoding:.utf8)
            guard saved.count==1,saved[0].values==["message":"4qr2y5"],saved[0].edit.source.text("bot")==bot.selfID,
                !raw.contains("j6y25c"),!raw.contains("expanded_read"),!raw.contains("instructions") else {fail()}
            try FileManager.default.removeItem(at:file)
            let site = URL(string:"https://a7k4bv.invalid/")
            guard sameDownloadOrigin(site,URL(string:"https://a7k4bv.invalid:443/a")),
                  !sameDownloadOrigin(site,URL(string:"https://a7k4bv.invalid:9443/a")),
                  !sameDownloadOrigin(site,URL(string:"https://q5m38g.invalid/a")) else {fail()}
            print("Private conversation drafts and same origin checks passed")
        } catch {fail()}
        m.form = nil
        await expect("bots")
        await tap("sync")
        await expect("sync")
        m.scope = "bots"
        await tap("sync")
        m.navigate("add")
        guard m.scope == "bots" && m.form == nil else { fail() }
        await capture("04")
        await tap("more")
        await expect("more")
        await capture("05")
        guard let root = window.rootViewController else { fail() }
        root.additionalSafeAreaInsets.top = 140
        try? await Task.sleep(nanoseconds:700_000_000)
        await waitFor("scrollable menu") {
            guard let menu = list(in:window), menu.contentSize.height > menu.bounds.height,
                  let bar = control("more",in:window) else { return false }
            let indexes = (0..<menu.numberOfSections).filter { menu.numberOfItems(inSection:$0) > 0 }
            guard let section = indexes.last else { return false }
            let last = IndexPath(item:menu.numberOfItems(inSection:section)-1,section:section)
            menu.setContentOffset(CGPoint(x:0,y:max(-menu.adjustedContentInset.top,menu.contentSize.height+menu.adjustedContentInset.bottom-menu.bounds.height)),animated:false)
            menu.layoutIfNeeded()
            guard let cell = menu.cellForItem(at:last) else { return false }
            let box = cell.convert(cell.bounds,to:window)
            let top = bar.convert(bar.bounds,to:window).minY
            guard let hit = window.hitTest(CGPoint(x:box.midX,y:box.midY),with:nil) else {return false}
            print("Menu",menu.bounds,menu.contentSize,box,top,hit.isDescendant(of:cell))
            return box.maxY <= top && (hit === cell || hit.isDescendant(of:cell))
        }
        await capture("05-bottom")
        root.additionalSafeAreaInsets.top = 0
        m.go(Location(tab:"more",page:"インポートとエクスポート"))
        m.beginSwipe(back:true)
        m.swipe(0.12)
        m.finishSwipe(velocity:0)
        await waitFor("stay") {m.previewTarget == nil && !m.page.isEmpty}
        m.previous()
        await waitFor("back") {m.previewTarget == nil && m.page.isEmpty}
        m.beginSwipe(back:false)
        m.swipe(-0.68)
        m.finishSwipe(velocity:-430)
        await waitFor("forward") {m.previewTarget == nil && m.page == "インポートとエクスポート"}
        m.previous()
        await waitFor("return") {m.previewTarget == nil && m.page.isEmpty}
        m.terminal().panes[0].input = "tasks"
        let choices=m.home.rows("panes")
        guard let all=choices.first(where:{$0.selfID=="tasks"}),
              choices.contains(where:{$0.selfID=="unfiled" && $0.text("workspace")=="unfiled"}),
              choices.contains(where:{$0.text("bot")==bot.selfID}) else {fail()}
        m.choosingPane=true
        await capture("20-choose")
        m.choosingPane=false
        await expect("more")
        guard m.windows.count==1 else {fail()}
        m.openWindow(pane:all)
        await idle()
        guard m.canRevealMenu, m.terminal().panes[0].input.isEmpty else {fail()}
        guard m.tab == "tasks", m.windows.count == 2 else {fail()}
        m.openWindow(0)
        await idle()
        guard m.terminal().panes[0].input == "tasks" else {fail()}
        m.terminal().panes[0].input = ""
        await expect("more")
        m.edit("settings")
        await idle()
        await expect("more",title:"設定")
        await save(["presetName":"q8g4vh"])
        m.edit("settings")
        await idle()
        guard let entry=m.form, entry.values["savedThemes"]?.contains("q8g4vh")==true else {fail()}
        await save(["rename.saved-0":"s6r2wm"])
        m.edit("settings")
        await idle()
        guard let renamed=m.form,renamed.values["savedThemes"]?.contains("s6r2wm")==true else {fail()}
        await capture("06")
        let pages = m.form?.source.rows("pages") ?? []
        guard pages.count == 11, pages.flatMap({$0.rows("sections")}).count == 34,
              pages.first(where:{$0.text("id") == "Ai"})?.rows("sections").first?.text("name") == "bot" else { fail() }
        for page in pages {
            let category = page.text("id")
            m.settingsPath = [category]
            try? await Task.sleep(nanoseconds:450_000_000)
            if category == "Ai" { await capture("06-ai") }
            for group in page.rows("sections") {
                let section = group.text("id")
                print("Opening setting \(section)")
                fflush(stdout)
                m.displayedSetting = ""
                m.settingsPath = [category,"section."+section]
                await waitFor(section) { m.displayedSetting == section }
                await capture("06-"+section)
                if section == "Look" {
                    guard ColorSetting.hex(Color(uiColor:UIColor(hex:"#127369") ?? .clear)) == "#127369" else { fail() }
                    for key in ["Font","MonoFont"] {
                        m.fontListReady = ""
                        m.showChoices = key
                        await waitFor(key) { m.fontListReady == key }
                        await capture("24-"+key)
                        m.showChoices = ""
                        try? await Task.sleep(nanoseconds:700_000_000)
                    }
                }
                m.settingsPath = [category]
                try? await Task.sleep(nanoseconds:400_000_000)
            }
        }
        m.settingsPath = []
        await save(["theme":"light","preset":"sky","remove.saved-0":"s6r2wm"])
        m.edit("settings")
        await idle()
        guard m.form?.values["savedThemes"]=="[]" else {fail()}
        m.form=nil
        await expect("more")
        guard m.home.record("appearance").text("scene") == "sky", UIImage(named:"sky-light.jpg") != nil else {fail()}
        m.page = "タイマー"
        await capture("07")
        m.page = "アーティファクト"
        m.edit("artifact")
        await save(["title":"吾輩は猫である。","body":"# 吾輩は猫である。\n\n名前はまだ無い。","task":task.text("id")])
        guard let doc = m.home.rows("artifact").first, doc.text("task") == task.text("id") else { fail() }
        await capture("08")
        m.edit("artifact",doc.text("id"))
        await idle()
        await expect("more",title:"アーティファクトを編集")
        guard let edit = m.form else { fail() }
        await capture("08-edit")
        m.showPreview(edit,edit.values)
        await idle()
        guard m.preview?.source.text("html").contains("<h1>吾輩は猫である。</h1>") == true else { fail() }
        await waitFor("preview") { window.rootViewController?.presentedViewController?.presentedViewController != nil }
        await waitFor("web view") { preview(in:window) != nil }
        guard let page = preview(in:window) else { fail() }
        for attempt in 0..<1500 {
            if !page.isLoading && page.title == "吾輩は猫である。" { break }
            if attempt % 100 == 0 {
                print("Document loading \(page.isLoading), progress \(page.estimatedProgress), title \(page.title ?? "")")
                fflush(stdout)
            }
            try? await Task.sleep(nanoseconds:100_000_000)
        }
        await capture("08-preview")
        guard !page.isLoading && page.title == "吾輩は猫である。" else { fail() }
        let result = try? await page.find("名前はまだ無い。",configuration:WKFindConfiguration())
        guard result?.matchFound == true else { fail() }
        m.preview = nil
        await waitFor("editor") { window.rootViewController?.presentedViewController?.presentedViewController == nil }
        m.form = nil
        await expect("more")
        m.page = ""
        await idle()
        await waitFor("light appearance") { window.traitCollection.userInterfaceStyle == .light }
        m.choose(nil,"em4sq9")
        await idle()
        guard m.home.rows("tasks").isEmpty else { fail() }
        m.choose(key,"k6cs3n")
        await idle()
        await expect("tasks")
        guard m.home.rows("tasks").first?.text("status") == "completed", m.home.text("theme") == "light" else { fail() }
        m.prefs.set(true,forKey:"resume."+key)
        m.windows[m.active].name="吾輩は猫である。"
        m.query="吾輩"
        m.order="due"
        m.openWindow(m.active,duplicate:true)
        await idle()
        let copyID=m.windows[m.active].id
        m.query="名前"
        m.reorderWindow(m.active,0)
        let restored=Mobile()
        guard restored.windows.count==2,restored.active==0,restored.windows[0].id==copyID,
              restored.windows[1].query=="吾輩",restored.query=="名前",restored.order=="due",
              restored.windows[1].name=="吾輩は猫である。" else {fail()}
        m.closeWindow(0)
        await idle()
        guard Mobile().windows.count==1,m.query=="吾輩" else {fail()}
        m.query=""
        m.order=""
        m.refresh()
        await idle()
        let planned:Record=["title":"吾輩","description":"","due":"2027-05-24","status":"completed"]
        var current=planned
        current["status"]="needs_action"
        let occurrence = Date(timeIntervalSince1970:1823341234)
        guard CalendarSync.occurrenceKey("p2syj7",start:occurrence) != CalendarSync.occurrenceKey("p2syj7",start:occurrence.addingTimeInterval(86400)) else {fail()}
        guard CalendarSync.difference(planned,current,reminders:false).isEmpty,
              CalendarSync.difference(planned,current,reminders:true)=="更新　完了",
              CalendarSync.difference(planned,nil,reminders:true)=="追加",
              CalendarSync.stamp(CalendarSync.date("2027-05-24"),day:true)=="2027-05-24" else {fail()}
        current["due"]="2027-05-25"
        guard CalendarSync.difference(planned,current,reminders:true)=="更新　期限・完了" else {fail()}
        print("Window restore and calendar review passed")
        await capture("09")
        m.sidebar = true
        await capture("10-sidebar")
        m.sidebar = false
        for choice in m.home.rows("panes").filter({["timer","focus"].contains($0.selfID)}) {
            let initialWindow=m.active
            m.openWindow(pane:choice)
            await idle()
            guard m.tab=="more", m.page==choice.text("page") else {fail()}
            m.tick()
            await idle()
            guard m.clock.rows("faces").count==10,m.clock.rows("focusFaces").count==10 else {fail()}
            await capture("21-"+choice.selfID)
            let added=m.active
            m.openWindow(initialWindow)
            await idle()
            m.closeWindow(added)
            await idle()
        }
        await expect("tasks")
        m.edit("task")
        await idle()
        guard let paused = m.form else { fail() }
        m.pendingValues = paused.values.merging(["title":"名前はまだ無い。"]) { _,v in v }
        let lockKey = "lock."+m.profile
        m.prefs.set(true,forKey:lockKey)
        m.checkLock()
        await waitFor("locked") { m.locked && m.form == nil && root.presentedViewController == nil }
        guard let tab = control("tasks",in:window), !reachable(tab,in:window), m.interrupted?.edit.id == paused.id else { fail() }
        await capture("11-lock")
        m.restoreAfterAuthentication()
        await expect("tasks",title:paused.source.text("title"))
        guard m.pendingValues["title"] == "名前はまだ無い。" else { fail() }
        await capture("12-resume")
        m.prefs.set(false,forKey:lockKey)
        m.keepDraft(paused,m.pendingValues)
        await expect("tasks")
        guard m.drafts.count == 1, let again = try? ResumeDraft.read(key), again.first?.values["title"] == "名前はまだ無い。",
              let empty = try? ResumeDraft.read("r95v4f"), empty.isEmpty else { fail() }
        m.loadDrafts()
        await capture("13-drafts")
        guard let saved = m.drafts.first else { fail() }
        m.resumeDraft(saved)
        await expect("tasks",title:paused.source.text("title"))
        guard m.pendingValues["title"] == "名前はまだ無い。" else { fail() }
        m.save(saved.edit,m.pendingValues)
        await idle()
        await expect("tasks")
        guard let finished = try? ResumeDraft.read(key), finished.isEmpty, m.drafts.isEmpty,
              m.home.rows("tasks").contains(where:{$0.text("title") == "名前はまだ無い。"}) else { fail() }
        print("Draft recovery and save passed")
        m.displayedSetting = ""
        m.edit("settings",lockSettings:true)
        await waitFor("lock shortcut") { m.displayedSetting == "Lock" }
        m.form = nil
        await expect("tasks")
        do {
            let sample = AIConnection(model:"p38kqb",token:"q5vs16")
            try sample.save(key)
            let restored = try AIConnection.read(key)
            guard restored == sample else { fail() }
            try AIConnection.remove(key)
            let removed = try AIConnection.read(key)
            guard removed == nil else { fail() }
            print("Keychain save, read and removal passed")
            let services=m.home.rows("services")
            guard let planRow=services.first(where:{$0.selfID=="chatgpt"}),
                  let apiRow=services.first(where:{$0.selfID=="openai"}) else {fail()}
            let choiceGroups=ModelChoices(rows:services).groups(matching:planRow.text("name"),services:true)
            guard choiceGroups.contains(where:{$0.name=="サブスク" && $0.items.contains(where:{$0.selfID==planRow.selfID})}),
                  choiceGroups.contains(where:{$0.name=="API" && $0.items.contains(where:{$0.selfID==apiRow.selfID})}) else {fail()}
            let temporary="q9st7b"
            var api=AIConnection.make(apiRow)
            api.token="r5mt28"
            try api.saveChoice(temporary,options:services,original:nil)
            let plan=try AIConnection.choice(planRow,options:services,original:api,profile:temporary)
            guard plan.plan,plan.model==planRow.text("model"),!plan.model.isEmpty,plan.token.isEmpty else {fail()}
            guard ModelChoices(rows:planRow.rows("models")).groups(matching:plan.model.uppercased()).first?.name=="おすすめ" else {fail()}
            do {try plan.saveChoice(temporary,options:services,original:api);fail()}
            catch {guard error.localizedDescription=="ChatGPT アカウントでサインインしてください" else {fail()}}
            try savePlan(["secret":"d5jg7r"],profile:temporary)
            try plan.saveChoice(temporary,options:services,original:api)
            guard try AIConnection.read(temporary)==plan,
                  try AIConnection.choice(apiRow,options:services,original:plan,profile:temporary)==api,
                  try AIConnection.read("plan."+temporary)?.token=="d5jg7r" else {fail()}
            for id in [temporary,"plan."+temporary,"option.openai."+temporary] {try AIConnection.remove(id)}
            var missing=plan
            missing.model=""
            do {try missing.validate();fail()}
            catch {guard error.localizedDescription=="モデルを一覧から選択するか、モデル名を入力してください" else {fail()}}
            m.displayedSetting=""
            m.edit("settings",aiSettings:true,service:"chatgpt")
            await idle()
            await expect("tasks",title:"設定")
            await waitFor("inline AI") {m.displayedSetting=="AiModel"}
            await capture("18-plan")
            for key in ["services","models"] {
                m.showChoices=key
                await capture("19-"+key)
                m.showChoices=""
                try? await Task.sleep(nanoseconds:700_000_000)
            }
            m.settingsPath=[]
            try? await Task.sleep(nanoseconds:600_000_000)
            m.checkDiscard=true
            await capture("22-discard")
            m.checkDiscard=false
            try? await Task.sleep(nanoseconds:600_000_000)
            m.form=nil
            await expect("tasks")
            m.displayedSetting=""
            print("Account, service and model selection passed")
            let remote = AIConnection(service:"wss",endpoint:"wss://vg53xk.example/p4yn8c",model:"default",token:"fx52zk",cwd:"/h74ma9")
            try remote.save(key)
            guard try AIConnection.read(key) == remote else { fail() }
            guard let agentFile = Bundle.main.url(forResource:"acp",withExtension:"b64"),
                  let module = Data(base64Encoded:try Data(contentsOf:agentFile),options:.ignoreUnknownCharacters) else { fail() }
            let wasm = FileManager.default.temporaryDirectory.appendingPathComponent("f8te4v.wasm")
            try module.write(to:wasm)
            let installed = try await m.send("native",["action":"program","command":"install","name":"f8te4v","path":wasm.path])
            guard let digest = installed.rows("items").first(where:{$0.selfID=="f8te4v"})?.text("hash") else {fail()}
            let acpConfig = AIConnection(service:"acp",endpoint:"acp://local/f8te4v/"+digest,model:"default")
            try acpConfig.save(key)
            guard try AIConnection.read(key) == acpConfig else {fail()}
            let status = try await m.send("native",["action":"acp","values":acpConfig.values])
            guard status.strings("models") == ["xn3v7k"] else {fail()}
            m.edit("settings")
            await idle()
            await expect("tasks",title:"設定")
            m.settingsPath = ["Ai"]
            await waitFor("ACP") { m.displayedSetting == "AiModel" }
            await capture("16-acp")
            m.form = nil
            await expect("tasks")
            m.conversation(bot.selfID)
            await idle()
            await expect("tasks",title:bot.text("name"))
            guard let conversation = m.form else { fail() }
            let agents = conversation.source.rows("fields").first(where:{$0.selfID == "acpAgent"})?.rows("choices")
            guard agents?.contains(where:{$0.selfID == acpConfig.endpoint}) == true else { fail() }
            var question = conversation.values.merging(acpConfig.values) { _,v in v }
            question["message"] = "名前はまだ無い。"
            question["include"] = "true"
            question["acpAgent"] = acpConfig.endpoint
            m.save(conversation,question)
            await idle()
            guard let answer = m.form?.source, answer.rows("history").last?.text("t") == "吾輩は猫である。",
                  answer.record("values").text("acpAgent") == acpConfig.endpoint,
                  answer.text("acpUsage") == "コンテキスト 73 / 8192 トークン" else {fail()}
            await capture("17-usage")
            guard !m.isRunning(bot.selfID) else {fail()}
            m.showChoices="history"
            await capture("23-history")
            m.showChoices=""
            try? await Task.sleep(nanoseconds:450_000_000)
            m.form = nil
            await expect("tasks")
            m.conversation(bot.selfID,id:answer.selfID)
            await idle()
            await expect("tasks",title:bot.text("name"))
            guard m.form?.values["acpAgent"] == acpConfig.endpoint else { fail() }
            await capture("17-agent")
            m.form = nil
            await expect("tasks")
            _ = try await m.send("native",["action":"program","command":"remove","name":"f8te4v","path":digest])
            try FileManager.default.removeItem(at:wasm)
            try AIConnection.remove(key)
            print("ACP model discovery, local conversation and secure connections passed")
            let catalog = try await m.send("native",["action":"caldav","command":"list"])
            guard catalog["accounts"] != nil, catalog["workspaces"] != nil else { fail() }
            let inactive = try await m.send("native",["action":"mcp","command":"status"])
            let active = try await m.send("native",["action":"mcp","command":"start","port":39217,"epoch":inactive["epoch"] ?? 0])
            guard active.text("url").hasPrefix("http://127.0.0.1:") else { fail() }
            malakt_stop_http()
            let stopped = try await m.send("native",["action":"mcp","command":"status"])
            guard stopped.text("url").isEmpty, stopped.text("epoch") != inactive.text("epoch") else { fail() }
            let available = try await m.send("native",["action":"caldav","command":"list"])
            guard available.rows("services").count == 8 else { fail() }
            print("CalDAV catalog and MCP lifecycle passed")
            let plugins = try await m.send("native",["action":"plugin","command":"list"])
            guard let item = plugins.rows("packages").first, let command = item.rows("commands").first(where:{$0.text("export") == "command" && $0.text("on") == "task"}),
                  let target = plugins.rows("task").first(where:{$0.text("name") == "名前はまだ無い。"}) else { fail() }
            let params = ["id":item.selfID,"command":command.selfID,"target":target.selfID,"export":"command"]
            let output = try await m.send("native",["action":"plugin","command":"run","values":params])
            guard output.text("output").contains(target.text("name")) else { fail() }
            print("Wasm task command passed")
            _ = try await m.send("native",["action":"plugin","command":"enable","values":["id":item.selfID]])
            let detail = try await m.send("native",["action":"edit","kind":"task","id":target.selfID])
            guard detail.rows("plugins").first?.rows("actions").first?.selfID == command.selfID else { fail() }
            let tools = try await m.send("native",["action":"console","line":"tools"])
            guard tools.text("output").contains("task-markdown__checklist") else { fail() }
            guard let parent = m.home.rows("tasks").first(where:{$0.selfID==target.selfID}) else {fail()}
            var child = ["parent_id":target.selfID,"title":"吾輩"]
            if !parent.text("workspace").isEmpty && parent.text("workspace") != "unfiled" { child["workspace_id"] = parent.text("workspace") }
            let arguments = String(decoding:try JSONSerialization.data(withJSONObject:child),as:UTF8.self)
            _ = try await m.send("native",["action":"console","line":"create_task "+arguments])
            m.refresh()
            await idle()
            guard let updated = m.home.rows("tasks").first(where:{$0.selfID==target.selfID}),
                  updated.strings("columns").joined().contains("0/1") else {fail()}
            await capture("15-columns")
            _ = try await m.send("native",["action":"plugin","command":"disable","values":["id":item.selfID]])
            guard let file = Bundle.main.url(forResource:"pipe",withExtension:"b64"),
                  let bytes = Data(base64Encoded:try Data(contentsOf:file),options:.ignoreUnknownCharacters) else {fail()}
            let temp = FileManager.default.temporaryDirectory.appendingPathComponent("r7a5s4.wasm")
            try bytes.write(to:temp)
            let programs = try await m.send("native",["action":"program","command":"install","name":"r7a5s4","path":temp.path])
            guard let hash = programs.rows("items").first(where:{$0.selfID=="r7a5s4"})?.text("hash") else {fail()}
            let piped = try await m.send("native",["action":"console","line":"tasks | grep 名前はまだ無い。 | run r7a5s4 k92cvb"])
            guard piped.text("output").hasPrefix("k92cvb"),piped.text("output").contains("名前はまだ無い。") else {fail()}
            _ = try await m.send("native",["action":"program","command":"remove","name":"r7a5s4","path":hash])
            try FileManager.default.removeItem(at:temp)
            print("WASI pipe and plugin activation passed")
            let testTask = try await m.send("native",["action":"console","line":"add 吾輩"])
            let issueArgs = String(decoding:try JSONSerialization.data(withJSONObject:["task_id":testTask.text("created")]),as:UTF8.self)
            let issued = try await m.send("native",["action":"console","line":"issue_ticket "+issueArgs])
            guard let ticketInfo = try JSONSerialization.jsonObject(with:Data(issued.text("output").utf8)) as? Record else {fail()}
            let completionToken = ticketInfo.text("ticket")
            let ticketCheck = try await m.send("native",["action":"ticket","secret":completionToken])
            guard ticketCheck.text("title")=="吾輩",!ticketCheck.text("stamp").isEmpty else {fail()}
            let ticketDone = try await m.send("native",["action":"ticket","secret":completionToken,"expected":ticketCheck.text("stamp"),"body":"名前はまだ無い。"])
            guard !ticketDone.selfID.isEmpty else {fail()}
            print("Ticket review and redemption passed")
            guard let shortcut = ShortcutCommand.parse("shortcut 吾輩",input:"m8hq+v5&6d",profile:m.profile),
                  let request = URLComponents(url:try shortcut.request(),resolvingAgainstBaseURL:false),
                  request.queryItems?.first(where:{$0.name=="text"})?.value == "m8hq+v5&6d",
                  let callback = request.queryItems?.first(where:{$0.name=="x-success"})?.value,
                  let response = URL(string:callback+"?result=p2x9n4"),
                  shortcut.result(response) == "p2x9n4" else {fail()}
            print("Shortcut request and callback passed")
            guard BackgroundWork.registered,BackgroundWork.refreshRegistered else {fail()}
            let targetKey = m.profile
            let tickKey = "last."+targetKey+".tick"
            m.prefs.removeObject(forKey:tickKey)
            m.prefs.set(true,forKey:"background."+targetKey)
            let dailyKey = "last."+targetKey+".daily"
            let beforeDaily = m.prefs.double(forKey:dailyKey)
            let local = await BackgroundWork.perform(localOnly:true)
            guard local,m.prefs.double(forKey:tickKey)>0,m.prefs.double(forKey:dailyKey)==beforeDaily else {fail()}
            m.prefs.removeObject(forKey:tickKey)
            let ran = await BackgroundWork.perform()
            guard BackgroundWork.history(targetKey).contains(where:{$0.contains("定時・繰り返し")}),
                  BackgroundWork.begin(targetKey) else {fail()}
            let overlapping=await BackgroundWork.perform(manual:true)
            BackgroundWork.finish(targetKey)
            guard !overlapping else {fail()}
            m.prefs.set(false,forKey:"background."+targetKey)
            guard ran,m.prefs.double(forKey:tickKey)>0,!BackgroundWork.allowed(targetKey) else {fail()}
            print("Background worker registration and dispatch passed")
            let login = try await m.send("native",["action":"account","command":"begin"])
            guard let link = URLComponents(string:login.text("url")), link.scheme == "https", link.host == "auth.openai.com" else { fail() }
            let end = try await m.send("native",["action":"account","command":"cancel"])
            guard !end.flag("pending") else { fail() }
            print("Account login start and cancel passed")
            let result = try await m.send("native",["action":"console","line":"tasks | grep 名前はまだ無い。 | count"])
            guard result.text("output") == "1" else { fail() }
            m.go(Location(tab:"more",page:"ターミナル"))
            await capture("14-console")
        } catch {
            print(error.localizedDescription)
            fail()
        }
        let resultURL = FileManager.default.temporaryDirectory.appendingPathComponent("navigation-result.txt")
        let run = ProcessInfo.processInfo.environment["MALAKT_NAVIGATION_RUN"] ?? ""
        let message = "Navigation test passed " + run
        do { try message.write(to:resultURL,atomically:true,encoding:.utf8) } catch { fail() }
        print(message)
        fflush(stdout)
        exit(0)
    }
}

import SwiftUI

struct Location: Equatable, Codable {
    var tab: String
    var page = ""
    var title: String { page.isEmpty ? (["tasks":"タスク","bots":"bot","sync":"端末間同期","more":"その他"][tab] ?? "") : page }
}

struct WorkWindow: Identifiable, Codable {
    var id = UUID()
    var name = ""
    var bot:String?
    var chat:String?
    var location = Location(tab:"tasks")
    var back: [Location] = []
    var forward: [Location] = []
    var query = ""
    var workspace = ""
    var filter = ""
    var order = ""
}

private struct WindowSession:Codable {
    var windows:[WorkWindow]
    var active:Int
}

@MainActor
extension Mobile {
    var location: Location { Location(tab:tab,page:page) }

    func go(_ target: Location) {
        guard target != location, form == nil, !busy, previewTarget == nil, !settling else { return }
        windows[active].back.append(location)
        windows[active].forward.removeAll()
        showLocation(target)
    }

    private func showLocation(_ target: Location) {
        let changed = tab != target.tab
        if changed && tab == "sync" { cancel() }
        tab = target.tab
        page = target.page
        windows[active].location = target
        saveWindows()
        if changed { refresh() }
    }

    var canRevealMenu:Bool {
        !busy && !locked && form == nil && !sidebar && !settling && transfer == nil && error.isEmpty &&
        previewTarget == nil && phase.isEmpty && windows[active].back.isEmpty
    }

    func canSwipe(back: Bool) -> Bool {
        guard previewTarget == nil, !busy, form == nil, transfer == nil, !sidebar, !locked, phase.isEmpty,
              error.isEmpty, previewTarget == nil, !settling else { return false }
        return !(back ? windows[active].back : windows[active].forward).isEmpty
    }

    func beginSwipe(back: Bool) {
        guard canSwipe(back:back) else { return }
        movingBack = back
        previewTarget = back ? windows[active].back.last : windows[active].forward.last
        progress = 0
    }

    func swipe(_ distance: CGFloat) {
        guard previewTarget != nil, !settling else { return }
        progress = min(1,max(0,movingBack ? distance : -distance))
    }

    func finishSwipe(velocity: CGFloat, cancel: Bool = false) {
        guard let target = previewTarget, !settling else { return }
        settling = true
        let speed = movingBack ? velocity : -velocity
        let commit = !cancel && (speed > 570 || (progress > 0.34 && speed > -350))
        let duration = UIAccessibility.isReduceMotionEnabled ? 0.12 : 0.25
        withAnimation(.easeOut(duration:duration)) { progress = commit ? 1 : 0 }
        Task {
            try? await Task.sleep(nanoseconds:UInt64(duration*1_000_000_000))
            guard previewTarget == target else { return }
            if commit && form == nil && !locked {
                if movingBack {
                    windows[active].forward.append(location)
                    _ = windows[active].back.popLast()
                } else {
                    windows[active].back.append(location)
                    _ = windows[active].forward.popLast()
                }
                showLocation(target)
            }
            progress = 0
            previewTarget = nil
            settling = false
        }
    }

    func previous() {
        guard canSwipe(back:true) else { return }
        beginSwipe(back:true)
        finishSwipe(velocity:900)
    }

    private func snapshot() -> WorkWindow {
        var state = windows[active]
        state.location = location
        state.query = query
        state.workspace = workspace
        state.filter = filter
        state.order = order
        return state
    }

    func saveWindows() {
        guard prefs.bool(forKey:"resume."+profile),windows.indices.contains(active) else { return }
        var session = WindowSession(windows:windows,active:active)
        session.windows[active] = snapshot()
        let key = "windows."+profile
        if let data = try? JSONEncoder().encode(session),prefs.data(forKey:key) != data {
            prefs.set(data,forKey:key)
        }
    }

    func restoreWindows() {
        guard prefs.bool(forKey:"resume."+profile) else {return}
        if let data = prefs.data(forKey:"windows."+profile),
           let session = try? JSONDecoder().decode(WindowSession.self,from:data),
           session.windows.indices.contains(session.active) {
            windows = session.windows
            active = session.active
        } else if let data = prefs.data(forKey:"lastScreen."+profile),
                  let old = try? JSONDecoder().decode(Location.self,from:data) {
            windows[0].location = old
        }
        restoreWindow()
    }

    func reorderWindow(_ from:Int,_ to:Int) {
        guard windows.indices.contains(from), windows.indices.contains(to), !busy, !locked else {return}
        let id = windows[active].id
        let item = windows.remove(at:from)
        windows.insert(item,at:to)
        active = windows.firstIndex { $0.id == id } ?? 0
        saveWindows()
    }

    func openWindow(_ index: Int? = nil, duplicate:Bool = false,pane:Record? = nil) {
        guard !busy,form == nil,!locked,previewTarget == nil else { return }
        if let index,!windows.indices.contains(index) { return }
        if tab == "sync" { cancel() }
        windows[active] = snapshot()
        if duplicate {
            var item = windows[index ?? active]
            item.id = UUID()
            item.name = (item.name.isEmpty ? item.location.title : item.name)+" のコピー"
            windows.append(item)
        } else if let pane {
            var entry = WorkWindow()
            entry.location = Location(tab:pane.text("tab").isEmpty ? "more":pane.text("tab"),page:pane.text("page"))
            entry.workspace = pane.text("workspace")
            entry.name = pane.text("name")
            entry.bot = pane["bot"] as? String
            entry.chat = pane["chat"] as? String
            windows.append(entry)
        } else if index == nil { windows.append(WorkWindow()) }
        active = duplicate ? windows.count-1 : (index ?? windows.count-1)
        restoreWindow()
        sidebar = false
        saveWindows()
        let entry = windows[active]
        if entry.location.tab == "bots",let bot = entry.bot { conversation(bot,id:entry.chat) }
        else { refresh() }
    }

    private func restoreWindow() {
        let next = windows[active]
        query = next.query
        workspace = next.workspace
        filter = next.filter
        order = next.order
        tab = next.location.tab
        page = next.location.page
    }
}

struct SidePanel: View {
    @State private var editing:UUID?
    @State private var name = ""
    @ObservedObject var m: Mobile
    var body: some View {
        VStack(alignment:.leading,spacing:16) {
            HStack {
                Label(m.profiles[m.profile] ?? "標準",systemImage:"person.crop.circle").font(.headline)
                Spacer()
                Button("閉じる") { m.sidebar = false }
            }
            let look = m.home.record("appearance")
            HStack {
                if !look.text("app.icon").isEmpty { Text(look.text("app.icon")).lineLimit(1) }
                if look.text("app.name_hidden") != "1" { Text(look.text("app.name").isEmpty ? "Malakt Mahoz" : look.text("app.name")).bold().lineLimit(1) }
            }
            Text("ウィンドウ").font(.title2.bold())
            ScrollView {
                VStack(spacing:8) {
                    ForEach(Array(m.windows.enumerated()),id:\.element.id) { index, item in
                        HStack {
                            Button { m.openWindow(index) } label: {
                                VStack(alignment:.leading,spacing:3) {
                                    Label(item.name.isEmpty ? item.location.title : item.name,systemImage:index == m.active ? "checkmark.circle.fill" : "rectangle")
                                    let query = index == m.active ? m.query : item.query
                                    Text([item.name.isEmpty ? "" : item.location.title,query].filter{!$0.isEmpty}.joined(separator:" · ")).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                }.frame(maxWidth:.infinity,alignment:.leading).padding(.vertical,10).contentShape(Rectangle())
                            }
                            Menu {
                                Button("名前を変更") { name=item.name;editing=item.id }
                                Button("複製") { m.openWindow(index,duplicate:true) }
                                Button("上へ移動") { m.reorderWindow(index,index-1) }.disabled(index==0)
                                Button("下へ移動") { m.reorderWindow(index,index+1) }.disabled(index+1==m.windows.count)
                                Button("ウィンドウを閉じる",role:.destructive) { m.closeWindow(index) }.disabled(m.windows.count<2)
                            } label: { Image(systemName:"ellipsis.circle").frame(width:44,height:44) }.accessibilityLabel("ウィンドウの操作")
                        }.padding(.horizontal,12).background(index == m.active ? Color.accentColor.opacity(0.16) : Color.clear,in:RoundedRectangle(cornerRadius:16))
                    }
                }
            }
            if let editing {
                TextField("ウィンドウ名",text:$name).textFieldStyle(.roundedBorder)
                HStack {
                    Button("キャンセル"){ self.editing=nil }
                    Spacer()
                    Button("保存"){
                        if let i=m.windows.firstIndex(where:{$0.id==editing}) {
                            m.windows[i].name=name.trimmingCharacters(in:.whitespacesAndNewlines)
                            m.saveWindows()
                        }
                        self.editing=nil
                    }.buttonStyle(.borderedProminent)
                }
            }
            DraftButtons(m:m)
            Button { m.choosingPane = true } label: { Label("新しいウィンドウ",systemImage:"plus.rectangle.on.rectangle") }
            Button { m.sidebar = false; m.edit("settings") } label: { Label("設定",systemImage:"gearshape") }
        }.padding(18).frame(maxWidth:340,maxHeight:.infinity).floatingGlass(radius:32).padding(10)
        .simultaneousGesture(DragGesture(minimumDistance:24).onEnded { drag in
            if drag.translation.width < -56 && abs(drag.translation.height) < -drag.translation.width {
                withAnimation(.easeOut(duration:0.22)) { m.sidebar = false }
            }
        })
    }
}

struct Shortcuts: View {
    @ObservedObject var m:Mobile
    var body:some View {
        Group {
            Group {
                Button("前のウィンドウ") {m.openWindow((m.active+m.windows.count-1)%m.windows.count)}.keyboardShortcut(m.key("前のウィンドウ"))
                Button("次のウィンドウ") {m.openWindow((m.active+1)%m.windows.count)}.keyboardShortcut(m.key("次のウィンドウ"))
                Button("ウィンドウを複製") {m.openWindow(m.active,duplicate:true)}.keyboardShortcut(m.key("ウィンドウを複製"))
                Button("ウィンドウを閉じる") {m.closeWindow(m.active)}.keyboardShortcut(m.key("ウィンドウを閉じる"))
            }
            Button("新しいウィンドウ") { m.choosingPane = true }.keyboardShortcut(m.key("新しいウィンドウ"))
            Button("設定") { m.edit("settings") }.keyboardShortcut(m.key("設定"))
            Button("戻る") { m.previous() }.keyboardShortcut(m.key("戻る"))
            Button("進む") { m.beginSwipe(back:false);m.finishSwipe(velocity:-900) }.keyboardShortcut(m.key("進む"))
            Button("ターミナル") { m.go(Location(tab:"more",page:"ターミナル")) }.keyboardShortcut(m.key("ターミナル"))
            Button("タスク") { m.navigate("tasks") }.keyboardShortcut(m.key("タスク"))
            Button("bot") { m.navigate("bots") }.keyboardShortcut(m.key("bot"))
            Button("同期") { m.navigate("sync") }.keyboardShortcut(m.key("同期"))
            Button("その他") { m.navigate("more") }.keyboardShortcut(m.key("その他"))
        }.frame(width:0,height:0).opacity(0).accessibilityHidden(true)
    }
}

struct PaneChooser: View {
    @ObservedObject var m: Mobile
    @State private var search = ""
    @State private var selected = ""
    @Environment(\.dismiss) private var dismiss
    private var rows:[Record] {
        m.home.rows("panes").filter {search.isEmpty || ($0.text("name")+" "+$0.text("hint")).localizedCaseInsensitiveContains(search)}
    }
    private var current:Record? { rows.first(where:{$0.selfID == selected}) ?? rows.first }

    var body:some View {
        NavigationStack {
            ScrollView {
                VStack(spacing:18) {
                    if let current {
                        VStack(spacing:12) {
                            if let bot = m.home.rows("bots").first(where:{$0.selfID==current.text("bot")}) {
                                BotBadge(item:bot,tint:.accentColor,size:56)
                            } else {
                                Image(systemName:current.text("icon")).font(.system(size:46)).foregroundStyle(.secondary)
                            }
                            Text(verbatim:current.text("name")).font(.headline)
                            Text(current.text("hint")).font(.footnote).foregroundStyle(.secondary)
                        }.frame(maxWidth:.infinity,minHeight:178).floatingGlass(radius:24)
                    } else { Text("一致する候補がありません") }
                    LazyVGrid(columns:[GridItem(.adaptive(minimum:142),spacing:8)],spacing:8) {
                        ForEach(rows,id:\.selfID) { row in
                            Button { selected = row.selfID } label: {
                                Label(row.text("name"),systemImage:row.text("icon")).font(.subheadline)
                                    .frame(maxWidth:.infinity,minHeight:44,alignment:.leading).padding(.horizontal,10)
                                    .background(current?.selfID == row.selfID ? Color.accentColor.opacity(0.16) : Color.clear,in:RoundedRectangle(cornerRadius:14))
                            }
                        }
                    }
                }.padding(16)
            }.navigationTitle("新しいウィンドウ").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement:.cancellationAction) { Button("キャンセル"){dismiss()} } }
            .safeAreaInset(edge:.bottom) {
                HStack {
                    Image(systemName:"magnifyingglass")
                    TextField("ペインの名前",text:$search).autocorrectionDisabled().onSubmit { open() }
                    Button("開く") { open() }.buttonStyle(.borderedProminent).disabled(current==nil || m.busy)
                }.padding(12).floatingGlass().padding(.horizontal)
            }
        }
    }
    private func open() {
        guard let current else { return }
        dismiss()
        m.openWindow(pane:current)
    }
}

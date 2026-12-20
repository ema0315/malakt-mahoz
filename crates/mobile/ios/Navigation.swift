import SwiftUI

struct Location: Equatable, Codable {
    var tab: String
    var page = ""
    var title: String { page.isEmpty ? (["tasks":"タスク","bots":"bot","sync":"端末間同期","more":"その他"][tab] ?? "") : page }
}

struct WorkWindow: Identifiable {
    let id = UUID()
    var location = Location(tab:"tasks")
    var back: [Location] = []
    var forward: [Location] = []
    var query = ""
    var workspace = ""
    var filter = ""
    var order = ""
}

@MainActor
extension Mobile {
    var location: Location { Location(tab:tab,page:page) }

    func go(_ target: Location) {
        guard target != location, form == nil, !busy else { return }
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
        if prefs.bool(forKey:"resume."+profile),let data = try? JSONEncoder().encode(target) {
            prefs.set(data,forKey:"lastScreen."+profile)
        }
        if changed { refresh() }
    }

    func canSwipe(back: Bool) -> Bool {
        guard !busy, form == nil, transfer == nil, !sidebar, !locked, phase.isEmpty,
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

    func openWindow(_ index: Int? = nil) {
        guard !busy,form == nil else { return }
        if tab == "sync" { cancel() }
        windows[active].location = location
        windows[active].query = query
        windows[active].workspace = workspace
        windows[active].filter = filter
        windows[active].order = order
        if index == nil { windows.append(WorkWindow()) }
        active = index ?? windows.count - 1
        let next = windows[active]
        query = next.query
        workspace = next.workspace
        filter = next.filter
        order = next.order
        tab = next.location.tab
        page = next.location.page
        sidebar = false
        refresh()
    }
}

struct SidePanel: View {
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
                                Label(item.location.title,systemImage:index == m.active ? "checkmark.circle.fill" : "rectangle")
                                    .frame(maxWidth:.infinity,alignment:.leading).padding(.vertical,10).contentShape(Rectangle())
                            }
                            if m.windows.count > 1 {
                                Button { m.closeWindow(index) } label: { Image(systemName:"xmark").frame(width:44,height:44) }.accessibilityLabel("ウィンドウを閉じる")
                            }
                        }.padding(.horizontal,12).background(.thinMaterial,in:RoundedRectangle(cornerRadius:15))
                    }
                }
            }
            DraftButtons(m:m)
            Button { m.openWindow() } label: { Label("新しいウィンドウ",systemImage:"plus.rectangle.on.rectangle") }
            Button { m.sidebar = false; m.edit("settings") } label: { Label("設定",systemImage:"gearshape") }
        }.padding(20).frame(maxWidth:328).background(.regularMaterial,in:RoundedRectangle(cornerRadius:28)).padding(10)
    }
}

struct Shortcuts: View {
    @ObservedObject var m:Mobile
    var body:some View {
        Group {
            Button("新しいウィンドウ") { m.openWindow() }.keyboardShortcut(m.key("新しいウィンドウ"))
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

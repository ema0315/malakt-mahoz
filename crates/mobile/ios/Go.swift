import SwiftUI

private struct GlidesKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var glides: Bool {
        get { self[GlidesKey.self] }
        set { self[GlidesKey.self] = newValue }
    }
}

extension AnyTransition {
    static var appears: AnyTransition { .asymmetric(insertion: .opacity, removal: .identity) }
}

@MainActor final class Answers {
    static let plugins = native("plugin", ["command": "list", "values": [String: Any]()])
    var kept: [String: Record] = [:]

    func key(_ profile: String, _ ask: Record) -> String { "\(profile)|\(line(ask))" }
}

private struct AnswersKey: EnvironmentKey {
    static let defaultValue: Answers? = nil
}

extension EnvironmentValues {
    var answers: Answers? {
        get { self[AnswersKey.self] }
        set { self[AnswersKey.self] = newValue }
    }
}

extension Mobile {
    func prime(_ answers: Answers) async {
        let autos = ["rule", "routine", "schedule", "catch"].map { screen("auto", ["kind": $0, "workspace": nil]) }
        for ask in [screen("people"), screen("bots"), native("access", ["command": "list"])] + autos {
            if let next = try? await read(ask) { answers.kept[answers.key(profile, ask)] = next }
        }
    }

    func primeLists(_ answers: Answers) async {
        await accounts.load()
        let target = profile
        let key = answers.key(target, Answers.plugins)
        guard answers.kept[key] == nil, let next = try? await send(Answers.plugins, target), target == profile, !locked else { return }
        answers.kept[key] = next
    }
}

struct Reading<Content: View>: View {
    @ObservedObject private var m: Mobile
    private let ask: Record
    private let left: () async -> Bool
    private let lost: () -> Void
    private let kept: Binding<Record?>
    private let content: (Record) -> Content
    @State private var shown: Record?
    @State private var waits = false
    @State private var answered = ""
    @Environment(\.arrival) private var arrival
    @Environment(\.glides) private var glides
    @Environment(\.answers) private var answers

    init(_ m: Mobile, _ ask: Record, left: @escaping () async -> Bool = { false }, lost: @escaping () -> Void = {}, kept: Binding<Record?> = .constant(nil), @ViewBuilder content: @escaping (Record) -> Content) {
        self.m = m
        self.ask = ask
        self.left = left
        self.lost = lost
        self.kept = kept
        self.content = content
    }

    var body: some View {
        let now = shown ?? kept.wrappedValue ?? answers.flatMap { $0.kept[$0.key(m.profile, ask)] }
        #if NAVIGATION_TEST
        let _ = now == nil && answers != nil ? Drawn.count("settings unread") : ()
        #endif
        ZStack(alignment: .topLeading) {
            if let now { content(now) } else { Color.clear.frame(width: 1, height: 1) }
        }
        .onAppear {
            guard !waits, now == nil, let arrival else { return }
            waits = true
            arrival.begin()
        }
        .onDisappear { arrived() }
        .task(id: "\(m.stamp)|\(m.profile)|\(line(ask))") {
            do {
                let next = try await m.read(ask)
                guard !Task.isCancelled else { return }
                let asked = "\(m.profile)|\(line(ask))"
                if glides && answered == asked { withAnimation(quint(0.2)) { shown = next } } else { shown = next }
                answered = asked
                kept.wrappedValue = next
                if let answers { answers.kept[asked] = next }
                arrived()
            } catch {
                guard !Task.isCancelled, !(error is CancellationError) else { return }
                arrived()
                let gone = await left()
                guard !gone, !Task.isCancelled else { return }
                m.fail(error.localizedDescription)
                lost()
            }
        }
    }

    private func arrived() {
        guard waits else { return }
        waits = false
        arrival?.end()
    }
}

extension Mobile {
    func menuOf(_ at: CGRect, _ of: String, _ entries: [String: Any?] = [:], _ corner: Corner = .topLeft, more: [Choice] = []) {
        run { [self] in
            let rows = try await read(screen("menu", entries).with(["of": of])).rows("items")
            layers.menu(at, more + choices(rows), corner)
        }
    }

    func choices(_ rows: [Record], _ set: @escaping (Record) -> Void = { _ in }) -> [Choice] {
        rows.map { row in
            Choice(
                row.text("name"), row.text("icon"), row.has("checked") ? row.flag("checked") : nil, kind: row.text("kind"),
                tint: row.text("tint").isEmpty ? nil : hex(row.text("tint")), danger: row.flag("danger"), menu: row.has("menu") ? choices(row.rows("menu"), set) : nil
            ) { [self] in
                if let next = row.maybe("act") { act(next) { [self] done in made(next.text("act"), done) } }
                if let next = row.maybe("go") { go(next) }
                if let next = row.maybe("set") { set(next) }
            }
        }
    }

    private func made(_ act: String, _ done: Record) {
        if ["new_workspace", "new_bot", "new_person"].contains(act) { naming = done.selfID }
        if done.has("readPr"), !mirrored { readPr(done.text("readPr")) }
    }

    func go(_ to: Record, _ at: Window? = nil) {
        let window = at ?? self.window
        let id = to.selfID
        switch to.text("go") {
        case "task":
            window.menu = false
            window.comment = to.text("comment")
            window.task = id
        case "status": changeStatus(id)
        case "copy": copy(to.text("text"), to.text("notice"))
        case "delete_tasks": deleteTasks(to.strings("ids"), shared: to.flag("shared"))
        case "paste_tasks": pasteTasks(window)
        case "plugin": run { [self] in try await runPlugin(to.text("plugin"), to.text("command"), id) }
        case "delete_workspace": deleteWorkspace(id)
        case "move_workspace": moveWorkspace(id)
        case "workspace_icon": spaceIcon(id)
        case "rename_workspace", "rename_bot":
            window.menu = true
            naming = id
        case "workspace_settings": spaceSettings(id)
        case "rules": automation("rule", to.text("workspace"))
        case "routines": automation("routine", to.text("workspace"))
        case "schedules": automation("schedule", to.text("workspace"))
        case "carry":
            window.menu = false
            let own = window.place.kind == "bot" ? window.place.id : base.text("mainBotId")
            if window.place.kind != "bot" { openChat(own) }
            carry(to.text("text"), own)
        case "chat": openChat(to.text("bot"), id, to.text("workspace"))
        case "bot": if to.flag("here") { window.swap(Place("bot", id)) } else { window.go(Place("bot", id)) }
        case "bot_settings":
            window.go(Place("bot", id))
            talk(id, window).page = "bot"
        case "home": window.go(Place("home"))
        case "close_task": window.task = ""
        case "list": window.go(Place("list", to.text("scope")))
        case "arrange": window.arrange(to.obj("set"), to.isNull("mine") ? nil : to.flag("mine"))
        case "dialog": openDialog(to.text("name"), id, window)
        case "lock": if lockEnabled { lock() } else { fail(tr("ロックが有効ではありません")) }
        case "lock_switch": if lockEnabled != to.flag("on") { authenticate(to.flag("on")) }
        case "app_icon": wear()
        case "approve_plugin": askPlugin(id)
        case "artifact": window.go(Place("artifact", id))
        case "file": openFile(id, to.text("name"))
        case "url": browse(to.text("url"))
        case "pomodoro": window.go(Place("pomodoro"))
        case "read_pr": readPr(id)
        case "timer": window.go(Place("timer"))
        default: break
        }
    }

    private func openDialog(_ name: String, _ id: String, _ window: Window) {
        switch name {
        case "people": settings("People")
        case "customize": settings()
        case "lock": settings("Security")
        case "notices": notices()
        case "keys": keys()
        case "artifacts": artifacts()
        case "workspace_settings": spaceSettings(id)
        case "workspace_icon": spaceIcon(id)
        case "ticket": tickets(id)
        case "history":
            let task = id.isEmpty ? window.task : id
            if task.isEmpty { fail(tr("変更履歴は、タスクを開いているときに出せます")) } else { history(task) }
        default: break
        }
    }

    func pasteTasks(_ window: Window) {
        let lines = clipboard().components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        guard !lines.isEmpty else { return fail(tr("クリップボードに文字がありません")) }
        let place = window.place
        act("paste", ["scope": place.kind == "list" ? place.id : "all", "lines": lines])
    }

    func runPlugin(_ plugin: String, _ command: String, _ target: String) async throws {
        let values: Record = ["id": plugin, "command": command, "export": "command", "target": target]
        let reply = try await send(native("plugin", ["command": "run", "values": values]))
        let notice = reply.text("notice")
        if reply.text("copy").isEmpty { say(notice.isEmpty ? tr("実行しました") : notice) } else { copy(reply.text("copy"), notice.isEmpty ? tr("コピーしました") : notice) }
        try await load()
    }

    func deleteTasks(_ ids: [String], shared: Bool = false) {
        guard !ids.isEmpty else { return }
        let place = window.place
        let here = place.kind == "list" && !["all", "unfiled"].contains(place.id) ? place.id : ""
        let gone = { [self] in
            window.picked.removeAll { ids.contains($0) }
            for window in windows where ids.contains(window.task) { window.task = "" }
        }
        let linked = shared && !here.isEmpty
        layers.dialog(tr("タスクを削除")) { [self] layer in
            Quiet(tr("{n} 件のタスクを削除します。元に戻せません。", ["n": ids.count]), size: Size.SM)
            if linked {
                Quiet(tr("ほかのワークスペースと同期しているタスクがあります。削除すると、すべてのワークスペースから消えます。"), size: Size.SM)
            }
            Foot {
                Btn(tr("キャンセル")) { self.layers.close(layer) }
                if linked {
                    Btn(tr("このワークスペースから外す")) {
                        self.layers.close(layer)
                        self.act("unlink_tasks", ["ids": ids, "workspace": here]) { _ in gone() }
                    }
                }
                Btn(tr("削除する"), fill: .danger, tag: "confirm") {
                    self.layers.close(layer)
                    self.act("delete_tasks", ["ids": ids]) { _ in gone() }
                }
            }
        }
    }

    func deleteWorkspace(_ id: String) {
        guard let name = space(id)?.text("name") else { return }
        layers.confirm(tr("ワークスペースを削除"), tr("「{name}」と、そのサブワークスペースとタスクをすべて削除します。元に戻せません。", ["name": name]), tr("削除する")) { [self] in
            act("delete_workspace", ["id": id])
        }
    }

    func moveWorkspace(_ id: String) {
        layers.dialog(tr("ワークスペースを移動")) { [self] layer in
            Reading(self, screen("places", ["except": [id]])) { [self] shown in
                let parent = space(id)?.text("parent") ?? ""
                VStack(alignment: .leading, spacing: s(0.5)) {
                    ForEach(shown.rows("rows"), id: \.selfID) { [self] place in
                        let into = place.selfID
                        PlaceRow(place.isNull("id") ? place.with(["name": tr("いちばん上"), "icon": "layers"]) : place, into == parent) { [self] in
                            layers.close(layer)
                            act("place_workspace", ["id": id, "parent": into.isEmpty ? nil : into, "at": 0])
                        }
                    }
                }
            }
        }
    }
}

struct PlaceRow: View {
    private let place: Record
    private let on: Bool
    private let check: Bool
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ place: Record, _ on: Bool = false, check: Bool = false, run: @escaping () -> Void) {
        self.place = place
        self.on = on
        self.check = check
        self.run = run
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            if check { Tick(on) }
            Icon(place.text("icon"), size: u(14), tint: hue(place.text("tint"), C.foreground))
            Txt(place.text("name"), lines: 1).wide()
        }
        .padding(.leading, s(2) + u(12) * CGFloat(place.int("depth"))).padding(.trailing, s(2))
        .frame(minHeight: u(34))
        .press("place:\(place.selfID)", base: on && !check ? C.accent : .clear, active: C.accent, corner: Round.md, on: on, run: run)
    }
}

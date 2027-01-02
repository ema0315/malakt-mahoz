import SwiftUI

private struct Service: Identifiable {
    let id: String
    let name: String
    let icon: String

    static var all: [Service] { [
        Service(id: "fastmail", name: "Fastmail", icon: "mail"), Service(id: "nextcloud", name: "Nextcloud", icon: "cloud"),
        Service(id: "caldav", name: tr("その他の CalDAV アカウント"), icon: "server"), Service(id: "notion", name: "Notion", icon: "book"),
        Service(id: "redmine", name: "Redmine", icon: "bug"), Service(id: "backlog", name: "Backlog", icon: "layers"),
        Service(id: "clickup", name: "ClickUp", icon: "check-check"), Service(id: "slack", name: "Slack", icon: "message-square"),
    ] }

    var login: Bool { ["fastmail", "nextcloud", "caldav"].contains(id) }
    var project: Bool { ["redmine", "backlog"].contains(id) }
    var slack: Bool { id == "slack" }
    var server: Bool { project || id == "nextcloud" || id == "caldav" }
    var secret: String { login ? tr("パスワード") : project ? tr("API キー") : tr("トークン") }
    var what: String { login ? tr("カレンダー", of: "several") : project ? tr("プロジェクト", of: "several") : id == "notion" ? tr("データベース", of: "several") : tr("リスト", of: "several") }
    var host: String { ["nextcloud": "cloud.example.com", "redmine": "redmine.example.com", "backlog": "example.backlog.jp"][id] ?? "caldav.example.com" }
    var userHint: String { id == "fastmail" ? tr("メールアドレス") : tr("必須") }
    var secretHint: String {
        [
            "fastmail": tr("アプリパスワード"), "notion": tr("インテグレーションのシークレット（ntn_…）"), "clickup": tr("個人用 API トークン（pk_…）"),
            "redmine": tr("個人設定の API アクセスキー"), "backlog": tr("個人設定の「API」で発行したキー"),
        ][id] ?? tr("必須")
    }
}

private func tidy(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

private func whole(_ text: String) -> String {
    let raw = tidy(text)
    return raw.isEmpty || raw.contains("://") ? raw : "https://\(raw)"
}

private func syncedAt(_ value: Any?) -> String {
    guard let at = (value as? NSNumber)?.doubleValue else { return "" }
    let format = DateFormatter()
    format.locale = Locale(identifier: "en_US_POSIX")
    format.dateFormat = "yyyy/MM/dd HH:mm"
    return format.string(from: Date(timeIntervalSince1970: at / 1000))
}

@MainActor final class Accounts: ObservableObject {
    unowned let m: Mobile
    @Published private(set) var catalog: Record?
    @Published private(set) var syncing: Set<String> = []
    @Published private(set) var faults: [String: String] = [:]
    @Published private(set) var fault = ""
    private var again: Set<String> = []
    private var owner = ""

    init(_ m: Mobile) { self.m = m }

    func load() async {
        if owner != m.profile {
            owner = m.profile
            catalog = nil
            faults = [:]
            fault = ""
        }
        do { try await ask("list") } catch is CancellationError {} catch { fault = error.localizedDescription }
    }

    @discardableResult
    func ask(_ command: String, _ values: Record = [:], in owner: String? = nil) async throws -> Record {
        let target = owner ?? m.profile
        let reply = try await m.send(native("caldav", ["command": command, "values": values]), target)
        if target == m.profile, !m.locked, reply.has("accounts") { withAnimation(catalog == nil ? nil : quint(0.2)) { catalog = reply } }
        return reply
    }

    private func named(_ id: String) -> Record? { catalog?.rows("accounts").first { $0.selfID == id } }

    private func login(_ account: Record, _ token: String) -> Record {
        ["id": account.selfID, "endpoint": account.text("endpoint"), "model": account.text("model"), "token": token]
    }

    private func stored(_ account: Record, _ target: String) throws -> String {
        if m.mirrored { return "" }
        let kept = try m.connections.read("caldav.\(target).\(account.selfID)")
        guard let kept, kept.endpoint == account.text("server"), kept.model == account.text("binding"), !kept.token.isEmpty else {
            throw Failure(tr("パスワードかトークンを入力し直してください"))
        }
        return kept.token
    }

    private func keep(_ reply: Record, _ id: String, _ token: String, _ target: String, _ far: Bool) throws {
        guard !far, let row = reply.rows("accounts").first(where: { $0.selfID == id }) else { return }
        try m.connections.write("caldav.\(target).\(id)", Connection(row.text("server"), row.text("binding"), token: token))
    }

    func add(_ found: Record, _ chosen: [String], _ name: String, _ token: String) async throws {
        let (target, far) = (m.profile, m.mirrored)
        let reply = try await ask("add", ["found": line(found), "chosen": line(chosen), "name": name, "token": far ? token : ""], in: target)
        let id = reply.text("added")
        do { try keep(reply, id, token, target, far) } catch {
            let first = error.localizedDescription
            do { try await ask("remove", ["id": id], in: target) } catch {
                throw Failure(tr("{first}（追加したアカウントも外せませんでした。{why}）", ["first": first, "why": error.localizedDescription]))
            }
            throw error
        }
        fault = found.rows("calendars").isEmpty ? tr("このアカウントには、タスクを入れられるカレンダーがありません") : ""
        if !chosen.isEmpty { sync(id) }
        do { try await m.load() } catch { fault = error.localizedDescription }
    }

    func renew(_ account: Record, _ token: String) async throws {
        let (id, target, far) = (account.selfID, m.profile, m.mirrored)
        let reply = try await ask("refresh", login(account, token), in: target)
        try keep(reply, id, token, target, far)
        faults[id] = nil
        fault = ""
        sync(id)
    }

    func link(_ account: Record, _ calendar: Record, _ choice: Record) {
        let id = account.selfID
        Task {
            do {
                try await ask("link", choice.merged(["id": id, "calendar": calendar.selfID]))
                fault = ""
                try await m.load()
                if !choice.text("own").isEmpty || !choice.text("workspace").isEmpty { sync(id) }
            } catch { fault = tr("「{name}」をつなげませんでした。{why}", ["name": calendar.text("name"), "why": error.localizedDescription]) }
        }
    }

    func remove(_ account: Record) {
        let (id, target) = (account.selfID, m.profile)
        Task {
            do { try await ask("remove", ["id": id], in: target) } catch {
                fault = tr("アカウントを外せませんでした。{why}", ["why": error.localizedDescription])
                return
            }
            faults[id] = nil
            fault = ""
            do {
                try m.connections.write("caldav.\(target).\(id)", nil)
                try await m.load()
            } catch { fault = error.localizedDescription }
        }
    }

    func hears(_ before: Record, _ now: Record) {
        for id in Array(faults.keys) where now[id] != nil {
            let state = now.obj(id)
            if line(state) != line(before.obj(id)), !state.flag("syncing"), state.text("error").isEmpty { faults[id] = nil }
        }
    }

    func sync(_ id: String, fresh: Bool = false) {
        guard !m.locked else { return }
        guard syncing.insert(id).inserted else {
            again.insert(id)
            return
        }
        let target = m.profile
        Task {
            await reach(id, target, fresh)
            while again.remove(id) != nil { await reach(id, target, false) }
            syncing.remove(id)
        }
    }

    private func reach(_ id: String, _ target: String, _ fresh: Bool) async {
        if named(id) == nil { await load() }
        guard let account = named(id) else { return }
        var failed: String?
        do {
            let login = login(account, try stored(account, target))
            if fresh {
                do {
                    try await ask("refresh", login, in: target)
                    fault = ""
                } catch {
                    failed = error.localizedDescription
                    fault = error.localizedDescription
                }
            }
            if named(id)?.rows("calendars").contains(where: { !$0.text("workspace").isEmpty }) == true {
                let told = try await ask("sync", login, in: target).text("fault")
                failed = told.isEmpty ? nil : told
            }
            if target == m.profile, !m.locked { try await m.load() }
        } catch { failed = error.localizedDescription }
        faults[id] = failed
    }
}

private struct RowSync: View {
    let id: String
    let signal: String
    let failed: Bool
    let run: () -> Void
    @State private var ran = false
    @State private var done = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            Btn(icon: "", fill: .ghost, size: .xs, tip: tr("今すぐ同期"), tag: "caldav-sync:\(id)", enabled: signal != "updating", run: run)
            SyncMark(signal: done && signal == "online" ? "synced" : signal, size: grip(rem(Big.xs.icon)))
        }
        .task(id: signal) {
            done = ran && !failed && signal == "online"
            ran = signal == "updating"
            guard done else { return }
            try? await Task.sleep(nanoseconds: UInt64((Look.data.num("settle") + Look.data.num("check")) * 1_000_000))
            if !Task.isCancelled { done = false }
        }
    }
}

struct CalDav: View {
    @ObservedObject var m: Mobile
    @ObservedObject private var accounts: Accounts
    @Environment(\.look) private var look

    init(m: Mobile) {
        self.m = m
        accounts = m.accounts
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(1)) {
            if let catalog = accounts.catalog {
                ForEach(catalog.rows("accounts"), id: \.selfID) { account in
                    header(account)
                    ForEach(account.rows("calendars"), id: \.selfID) { row in place(catalog, account, row) }
                }
                Plain(tr("連携を追加"), "plus", tag: "caldav-add") { _ in
                    m.layers.dialog(tr("連携を追加")) { layer in AddAccount(m: m, layer: layer, accounts: accounts) }
                }
            }
            if !accounts.fault.isEmpty { Txt(accounts.fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task(id: "\(m.stamp)|\(m.profile)") { await accounts.load() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("caldav")
    }

    private func said(_ account: Record) -> String {
        let id = account.selfID
        if accounts.syncing.contains(id) || account.obj("state").flag("syncing") { return tr("同期中…") }
        let at = account.rows("calendars").compactMap { $0["synced"] as? NSNumber }.max { $0.doubleValue < $1.doubleValue }
        return at == nil || accounts.faults[id] != nil ? "" : tr("{time} に同期", ["time": syncedAt(at)])
    }

    private func header(_ account: Record) -> some View {
        let (id, name, said) = (account.selfID, account.text("name"), said(account))
        let state = account.obj("state")
        let running = accounts.syncing.contains(id) || state.flag("syncing")
        let kept = state.text("error").isEmpty ? nil : state.text("error")
        let fault = running ? nil : accounts.faults[id] ?? kept
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Icon(Service.all.first { $0.name == account.text("service") }?.icon ?? "server", size: s(4), tint: C.mutedText)
                Txt(name, size: Size.BASE, lines: 1).wide()
                if fault != nil {
                    Btn(icon: "key-round", fill: .ghost, size: .xs, tip: tr("認証情報を変更"), tag: "caldav-key:\(id)") {
                        m.layers.dialog(name) { layer in Reenter(layer: layer, accounts: accounts, account: account) }
                    }
                }
                RowSync(id: id, signal: running ? "updating" : state.flag("offline") ? "offline" : "online", failed: fault != nil) { accounts.sync(id, fresh: true) }
                Btn(icon: "trash", fill: .ghost, size: .xs, tip: tr("アカウントを外す"), tag: "caldav-remove:\(id)") { leave(account) }
            }
            .frame(minHeight: TOUCH)
            Group {
                if let fault { Quiet(fault) } else if !said.isEmpty { Quiet(said, size: Size.SM).id(said).transition(.opacity) }
            }
            .animation(quint(0.2), value: said)
            .padding(.leading, s(6)).padding(.bottom, s(1))
        }
    }

    private func leave(_ account: Record) {
        m.layers.dialog(tr("アカウントを外す"), width: 440) { layer in
            Quiet(tr("「{name}」を本当に外していいですか？", ["name": account.text("name")]), size: Size.SM)
            Foot {
                Btn(tr("キャンセル"), fill: .ghost, tag: "caldav-no") { m.layers.close(layer) }
                Btn(tr("アカウントを外す"), fill: .danger, tag: "confirm") {
                    m.layers.close(layer)
                    accounts.remove(account)
                }
            }
        }
    }

    private func place(_ catalog: Record, _ account: Record, _ row: Record) -> some View {
        let (id, name, current) = (row.selfID, row.text("name"), row.text("workspace"))
        let spaces = catalog.rows("workspaces")
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Check(!current.isEmpty, tip: row.flag("read") ? tr("{name}、読み取りのみ", ["name": name]) : name, tag: "caldav-on:\(id)") {
                    accounts.link(account, row, current.isEmpty ? ["own": "again"] : ["workspace": ""])
                }
                Txt(name, size: Size.BASE, lines: 1).wide()
                if row.flag("read") { Icon("lock", size: s(4), tint: C.mutedText).background(Touch { m.layers.tip(tr("読み取りのみ"), $0) }) }
            }
            .frame(minHeight: u(32)).padding(.leading, s(6))
            if let path = spaces.first(where: { $0.selfID == current })?.text("name") {
                Plain(path, "chevron-down", tag: "caldav-link:\(id)", tip: tr("{name} のワークスペース", ["name": name]), wide: true) { at in
                    let first = [Choice(tr("接続しない")) { accounts.link(account, row, ["workspace": ""]) }, Choice(tr("新しいワークスペース")) { accounts.link(account, row, ["own": "new"]) }]
                    m.layers.menu(at, first + [Choice.line] + spaces.map { space in
                        let mine = space.selfID == current
                        return Choice(space.text("name"), "", mine, off: space.flag("taken") && !mine) { accounts.link(account, row, ["workspace": space.selfID]) }
                    })
                }
                .padding(.leading, s(12)).padding(.bottom, s(1))
            }
        }
    }
}

private struct Labelled<Content: View>: View {
    let name: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        HStack(spacing: s(3)) {
            Quiet(name, size: Size.SM).frame(width: u(96), alignment: .leading)
            content().frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

private struct Reenter: View {
    let layer: DialogLayer
    @ObservedObject var accounts: Accounts
    let account: Record
    @State private var token = ""
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            Entry(token, hint: tr("パスワード・トークン"), tag: "caldav-token", secret: true, enabled: !busy, action: .go, done: save) { token = $0 }
            if !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                Btn(tr("キャンセル"), fill: .ghost, tag: "caldav-cancel", enabled: !busy) { accounts.m.layers.close(layer) }
                Btn(tr("保存"), fill: .primary, tag: "caldav-save", enabled: !token.isEmpty, busy: busy, run: save)
            }
        }
        .holds(layer, !token.isEmpty)
    }

    private func save() {
        guard !busy, !token.isEmpty else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await accounts.renew(account, token)
                accounts.m.layers.close(layer)
            } catch { fault = error.localizedDescription }
        }
    }
}

private struct AddAccount: View {
    let m: Mobile
    let layer: DialogLayer
    let accounts: Accounts
    @State private var service: Service?

    var body: some View {
        if let service { AccountForm(m: m, layer: layer, accounts: accounts, service: service) } else { choices }
    }

    private var choices: some View {
        VStack(spacing: s(1)) {
            ForEach(Service.all) { row in
                HStack(spacing: s(3)) {
                    Icon(row.icon, size: rem(1), tint: C.mutedText)
                    Txt(row.name, color: C.secondaryText).frame(maxWidth: .infinity, alignment: .leading)
                    Icon("chevron-right", size: rem(1), tint: C.mutedText)
                }
                .padding(.horizontal, s(3))
                .frame(minHeight: u(40))
                .press("caldav-pick:\(row.id)", label: row.name, corner: Round.md) {
                    layer.title = row.name
                    service = row
                }
                if row.id == "caldav" { Rectangle().fill(C.border).frame(height: 1).padding(.vertical, s(1)).accessibilityHidden(true) }
            }
        }
    }
}

private struct AccountForm: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @ObservedObject var accounts: Accounts
    let service: Service
    @State private var syncs = true
    @State private var host = ""
    @State private var user = ""
    @State private var secret = ""
    @State private var name = ""
    @State private var place = ""
    @State private var listed = false
    @State private var file: URL?
    @State private var found: Record?
    @State private var on: [Bool] = []
    @State private var fault = ""
    @State private var busy = false
    @Environment(\.look) private var look

    init(m: Mobile, layer: DialogLayer, accounts: Accounts, service: Service) {
        self.m = m
        self.layer = layer
        self.accounts = accounts
        self.service = service
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(3)) {
            if let found { places(found) } else { form }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
        }
        .holds(layer, typed)
    }

    private var typed: Bool { found != nil || busy || file != nil || !place.isEmpty || [host, user, secret, name].contains { !$0.isEmpty } }

    @ViewBuilder private var form: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            if !service.login {
                Labelled(name: tr("方法")) { pick(way(syncs), "intake-mode", tr("方法"), [true, false].map { on in Choice(way(on), "", on == syncs) { syncs = on } }) }
            }
            if syncs { account } else { source }
        }
        Foot {
            Btn(tr("キャンセル"), fill: .ghost, tag: "caldav-cancel", enabled: !busy) { m.layers.close(layer) }
            Btn(syncs ? tr("次へ") : tr("取り込む"), fill: .primary, tag: syncs ? "caldav-connect" : "intake-import", busy: busy, run: submit)
        }
    }

    @ViewBuilder private func places(_ found: Record) -> some View {
        let rows = found.rows("calendars")
        Quiet(tr("同期する{what}", ["what": service.what]), size: Size.SM)
        if rows.isEmpty { Quiet(tr("タスクを入れられる{what}がありません", ["what": service.what]), size: Size.SM) } else {
            Limit(min: u(460), high: u(360)) {
                Scroll { VStack(alignment: .leading, spacing: s(1)) { ForEach(rows.indices, id: \.self) { choice($0, rows[$0]) } } }
            }
        }
        Foot {
            Btn(tr("キャンセル"), fill: .ghost, tag: "caldav-cancel", enabled: !busy) { m.layers.close(layer) }
            Btn(tr("追加"), fill: .primary, tag: "caldav-finish", busy: busy) { finish(found) }
        }
    }

    private func choice(_ ix: Int, _ row: Record) -> some View {
        HStack(spacing: s(2)) {
            HStack(spacing: s(2)) {
                Tick(on[ix])
                Txt(row.text("name"), size: Size.BASE, lines: 1)
            }
            .frame(minHeight: u(32))
            .press("caldav-new:\(ix)", label: row.text("name"), active: .clear, on: on[ix]) { on[ix].toggle() }
            if row.flag("read") { Icon("lock", size: s(4), tint: C.mutedText) }
        }
        .wide()
    }

    private func way(_ on: Bool) -> String { on ? tr("同期する") : service.slack ? tr("取り込む") : tr("ファイルから取り込む") }

    private func pick(_ value: String, _ tag: String, _ tip: String, _ choices: [Choice]) -> some View {
        Plain(value, "chevron-down", tag: tag, tip: tip, enabled: !busy, wide: true) { m.layers.menu($0, choices) }
    }

    @ViewBuilder private var account: some View {
        if service.slack { list("caldav-list") }
        if service.server { server(service.host) }
        if service.login { Labelled(name: tr("ユーザー名")) { Entry(user, hint: service.userHint, tip: tr("ユーザー名"), tag: "caldav-user", kind: .asciiCapable) { user = $0 } } }
        password
        Labelled(name: tr("説明")) { Entry(name, hint: tr("省略可"), tip: tr("説明"), tag: "caldav-name") { name = $0 } }
    }

    private func list(_ tag: String) -> some View {
        Labelled(name: tr("リスト")) { Entry(host, hint: "https://example.slack.com/lists/…", tip: tr("リスト"), tag: tag, kind: .URL) { host = $0 } }
    }

    private func server(_ hint: String) -> some View {
        Labelled(name: tr("サーバー")) { Entry(host, hint: hint, tip: tr("サーバー"), tag: "caldav-url", kind: .URL) { host = $0 } }
    }

    @ViewBuilder private var password: some View {
        if !(service.slack && m.mirrored) {
            Labelled(name: service.secret) { Entry(secret, hint: service.secretHint, tip: service.secret, tag: "caldav-password", secret: true) { secret = $0 } }
        }
    }

    @ViewBuilder private var source: some View {
        if service.slack {
            Labelled(name: tr("種類")) {
                pick(listed ? tr("Slack リスト") : tr("リマインダー"), "intake-slack-kind", tr("種類"), [Choice(tr("リマインダー"), "", !listed) { listed = false }, Choice(tr("Slack リスト"), "", listed) { listed = true }])
            }
            if listed { list("intake-list") }
            password
        } else {
            Labelled(name: tr("ファイル")) {
                Plain(file?.lastPathComponent ?? tr("ファイルを選ぶ"), "folder", tag: "intake-file", enabled: !busy, wide: true) { _ in Picker.files(m) { if let url = $0.first { file = url } } }
            }
            if service.project { server(tr("{host}（省略可）", ["host": service.host])) }
        }
        Labelled(name: tr("取り込む先")) {
            let spaces = accounts.catalog?.rows("workspaces") ?? []
            pick(
                spaces.first { $0.selfID == place }?.text("name") ?? tr("新しいワークスペース"), "intake-place", tr("取り込む先"),
                [Choice(tr("新しいワークスペース"), "", place.isEmpty) { place = "" }] + (spaces.isEmpty ? [] : [Choice.line])
                    + spaces.map { row in Choice(row.text("name"), "", row.selfID == place) { place = row.selfID } }
            )
        }
    }

    private func missing() -> String {
        let blank = { (text: String) in tidy(text).isEmpty }
        if !syncs, !service.slack { return file == nil ? tr("ファイルを選んでください") : "" }
        if service.slack, syncs || listed, blank(host) { return tr("Slack リストの URL を入れてください") }
        let gaps = [
            service.server && blank(host) ? tr("サーバー") : "", service.login && blank(user) ? tr("ユーザー名") : "", blank(secret) && !(service.slack && m.mirrored) ? service.secret : "",
        ].filter { !$0.isEmpty }
        return gaps.isEmpty ? "" : tr("{names}を入れてください", ["names": gaps.joined(separator: tr("・", of: "list"))])
    }

    private func submit() {
        guard !busy, !m.locked else { return }
        fault = missing()
        guard fault.isEmpty else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let target = service.slack ? tidy(host) : whole(host)
                if syncs {
                    let asked: Record = ["provider": service.id, "endpoint": target, "model": tidy(user), "token": tidy(secret)]
                    let next = try await accounts.ask("discover", asked).obj("found")
                    on = next.rows("calendars").map { _ in true }
                    found = next
                    return
                }
                let reply: Record
                if service.slack {
                    reply = try await accounts.ask("import", ["provider": listed ? "slack_list" : "slack_reminder", "endpoint": listed ? target : "", "workspace": place, "token": secret])
                } else {
                    guard let file else { return }
                    reply = try await m.staged(file) { copy in
                        try await accounts.ask("import", ["provider": service.id, "endpoint": target, "workspace": place, "path": copy.path])
                    }
                }
                m.layers.close(layer)
                try await m.load()
            } catch { fault = error.localizedDescription }
        }
    }

    private func finish(_ found: Record) {
        guard !busy, !m.locked else { return }
        busy = true
        fault = ""
        let chosen = zip(found.rows("calendars"), on).filter(\.1).map { $0.0.text("href") }
        Task {
            defer { busy = false }
            do {
                try await accounts.add(found, chosen, tidy(name), tidy(secret))
                m.layers.close(layer)
            } catch { fault = tr("アカウントを保存できませんでした。{why}", ["why": error.localizedDescription]) }
        }
    }
}

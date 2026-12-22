import SwiftUI

private struct Service: Identifiable {
    let id: String
    let name: String
    let icon: String

    static let all = [
        Service(id: "fastmail", name: "Fastmail", icon: "mail"), Service(id: "nextcloud", name: "Nextcloud", icon: "cloud"),
        Service(id: "caldav", name: "その他の CalDAV アカウント", icon: "server"), Service(id: "notion", name: "Notion", icon: "book"),
        Service(id: "redmine", name: "Redmine", icon: "bug"), Service(id: "backlog", name: "Backlog", icon: "layers"),
        Service(id: "clickup", name: "ClickUp", icon: "check-check"), Service(id: "slack", name: "Slack", icon: "message-square"),
    ]

    var login: Bool { ["fastmail", "nextcloud", "caldav"].contains(id) }
    var project: Bool { ["redmine", "backlog"].contains(id) }
    var slack: Bool { id == "slack" }
    var server: Bool { project || id == "nextcloud" || id == "caldav" }
    var secret: String { login ? "パスワード" : project ? "API キー" : "トークン" }
    var host: String { ["nextcloud": "cloud.example.com", "redmine": "redmine.example.com", "backlog": "example.backlog.jp"][id] ?? "caldav.example.com" }
    var userHint: String { id == "fastmail" ? "メールアドレス" : "必須" }
    var secretHint: String {
        [
            "fastmail": "アプリパスワード", "notion": "インテグレーションのシークレット（ntn_…）", "clickup": "個人用 API トークン（pk_…）",
            "redmine": "個人設定の API アクセスキー", "backlog": "個人設定の「API」で発行したキー",
        ][id] ?? "必須"
    }
}

private func whole(_ text: String) -> String {
    let raw = text.trimmingCharacters(in: .whitespacesAndNewlines)
    return raw.isEmpty || raw.contains("://") ? raw : "https://\(raw)"
}

private func syncedAt(_ value: Any?) -> String {
    guard let at = (value as? NSNumber)?.doubleValue else { return "" }
    let format = DateFormatter()
    format.locale = Locale(identifier: "en_US_POSIX")
    format.dateFormat = "yyyy/MM/dd HH:mm"
    return format.string(from: Date(timeIntervalSince1970: at / 1000))
}

@MainActor private final class Accounts: ObservableObject {
    let m: Mobile
    @Published private(set) var catalog: Record?
    @Published private(set) var busy = ""
    @Published private(set) var faults: [String: String] = [:]
    @Published var fault = ""

    init(_ m: Mobile) { self.m = m }

    func clear() {
        catalog = nil
        faults = [:]
        fault = ""
    }

    private func stored(_ account: Record) throws -> String {
        let kept = try m.connections.read("caldav.\(m.profile).\(account.selfID)")
        guard let kept, kept.endpoint == account.text("server"), kept.model == account.text("binding"), !kept.token.isEmpty else {
            throw Failure("パスワードかトークンを入力し直してください")
        }
        return kept.token
    }

    @discardableResult
    func send(_ command: String, _ values: Record, token: String = "", keep: String? = nil) async throws -> Record {
        let target = m.profile
        let reply = try await m.send(native("caldav", ["command": command, "values": values]), target)
        let id = command == "add" ? reply.text("added") : keep ?? ""
        if command == "remove" { try m.connections.write("caldav.\(target).\(values.text("id"))", nil) }
        if !token.isEmpty, let row = reply.rows("accounts").first(where: { $0.selfID == id }) {
            try m.connections.write("caldav.\(target).\(id)", Connection(row.text("server"), row.text("binding"), token: token))
        }
        if m.profile == target, !m.locked { catalog = reply }
        return reply
    }

    func load() { work("") { [self] in try await send("list", [:]) } }

    func link(_ account: Record, _ calendar: String, _ workspace: String) {
        work("") { [self] in try await send("link", ["id": account.selfID, "calendar": calendar, "workspace": workspace]) }
    }

    func remove(_ account: Record) { work("") { [self] in try await send("remove", ["id": account.selfID]) } }

    func sync(_ account: Record) {
        work(account.selfID) { [self] in
            try await reach("sync", account, try stored(account))
            try await m.load()
        }
    }

    func refresh(_ account: Record) { work(account.selfID) { [self] in try await reach("refresh", account, try stored(account)) } }

    func reach(_ command: String, _ account: Record, _ token: String) async throws {
        let values: Record = ["id": account.selfID, "endpoint": account.text("endpoint"), "model": account.text("model"), "token": token]
        let reply = try await send(command, values, token: command == "refresh" ? token : "", keep: account.selfID)
        faults[account.selfID] = nil
        m.say(reply.text("message"))
    }

    private func work(_ id: String, _ block: @escaping @MainActor () async throws -> Void) {
        guard busy.isEmpty, !m.locked else { return }
        busy = id.isEmpty ? "list" : id
        fault = ""
        Task {
            defer { busy = "" }
            do { try await block() } catch is CancellationError {} catch {
                if id.isEmpty { fault = error.localizedDescription } else { faults[id] = error.localizedDescription }
            }
        }
    }
}

struct CalDav: View {
    @ObservedObject var m: Mobile
    @StateObject private var accounts: Accounts

    init(m: Mobile) {
        self.m = m
        _accounts = StateObject(wrappedValue: Accounts(m))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            if let catalog = accounts.catalog {
                ForEach(catalog.rows("accounts"), id: \.selfID) { account in
                    header(account)
                    if let fault = accounts.faults[account.selfID] { Txt(fault, size: Size.XS, color: C.danger).padding(.leading, s(6)) }
                    ForEach(account.rows("calendars"), id: \.selfID) { row in line(catalog, account, row) }
                }
                Plain("連携を追加", "plus", tag: "caldav-add") { _ in
                    m.layers.dialog("連携を追加") { layer in AddAccount(m: m, layer: layer, accounts: accounts) }
                }
            }
            if !accounts.fault.isEmpty { Txt(accounts.fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task(id: m.profile) {
            accounts.clear()
            accounts.load()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("caldav")
    }

    private func header(_ account: Record) -> some View {
        let id = account.selfID
        let name = account.text("name")
        let at = account.rows("calendars").compactMap { $0["synced"] as? NSNumber }.max { $0.doubleValue < $1.doubleValue }
        let running = accounts.busy == id
        return Tucked {
            Icon(Service.all.first { $0.name == account.text("service") }?.icon ?? "server", size: rem(1), tint: C.mutedText)
            Txt(name, lines: 1).frame(maxWidth: .infinity, alignment: .leading)
        } tail: {
            if running { Quiet("同期中…", size: Size.SM).fixedSize() } else if accounts.faults[id] != nil { Icon("cloud-alert", size: rem(1), tint: C.danger) } else if at != nil { Quiet("\(syncedAt(at)) に同期", size: Size.SM, lines: 1) }
            HStack(spacing: s(2)) {
                Btn(icon: "refresh-cw", fill: .ghost, size: .xs, tip: "今すぐ同期", tag: "caldav-sync:\(id)", enabled: accounts.busy.isEmpty) { accounts.sync(account) }
                Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: "\(name) の操作", tag: "caldav-menu:\(id)", place: { m.layers.menu($0, choices(account)) })
            }
        }
    }

    private func choices(_ account: Record) -> [Choice] {
        let name = account.text("name")
        return [
            Choice("一覧を読み直す", "list-restart") { accounts.refresh(account) },
            Choice("認証情報を変更", "key-round") { m.layers.dialog(name) { layer in Reenter(layer: layer, accounts: accounts, account: account) } },
            Choice.line,
            Choice("アカウントを外す", "trash", danger: true) {
                m.layers.confirm("アカウントを外す", "「\(name)」との同期をやめます。", "外す") { accounts.remove(account) }
            },
        ]
    }

    private func line(_ catalog: Record, _ account: Record, _ row: Record) -> some View {
        let id = row.selfID
        let current = row.text("workspace")
        let spaces = catalog.rows("workspaces")
        let taken = Set(catalog.rows("accounts").flatMap { $0.rows("calendars") }.map { $0.text("workspace") }).subtracting(["", current])
        let menu = { (rect: CGRect) in
            m.layers.menu(rect, [Choice("接続しない", "", current.isEmpty) { accounts.link(account, id, "") }, Choice.line] + spaces.filter { !taken.contains($0.selfID) }.map { space in
                Choice(space.text("name"), "", space.selfID == current) { accounts.link(account, id, space.selfID) }
            })
        }
        return Tucked {
            Txt(row.text("name"), lines: 1).frame(maxWidth: .infinity, alignment: .leading)
            if row.flag("read") { Icon("lock", size: rem(1), tint: C.mutedText).accessibilityLabel("読み取りのみ") }
        } tail: {
            Limit(max: u(160)) {
                Plain(spaces.first { $0.selfID == current }?.text("name") ?? "接続しない", tag: "caldav-link:\(id)", tip: "\(row.text("name")) のワークスペース", enabled: accounts.busy.isEmpty, more: true, open: menu)
            }
        }
        .padding(.leading, s(6))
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
            Entry(token, hint: "パスワード・トークン", tag: "caldav-token", secret: true, enabled: !busy, action: .go, done: save) { token = $0 }
            if !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                Btn("キャンセル", fill: .ghost, tag: "caldav-cancel", enabled: !busy) { accounts.m.layers.close(layer) }
                Btn("保存", fill: .primary, tag: "caldav-save", enabled: !token.isEmpty, busy: busy, run: save)
            }
        }
    }

    private func save() {
        guard !busy, !token.isEmpty else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await accounts.reach("refresh", account, token)
                accounts.m.layers.close(layer)
            } catch { fault = error.localizedDescription }
        }
    }
}

private struct AddAccount: View {
    let m: Mobile
    let layer: DialogLayer
    let accounts: Accounts

    var body: some View {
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
                    m.layers.close(layer)
                    m.layers.dialog(row.name) { next in AccountForm(m: m, layer: next, accounts: accounts, service: row) }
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
    @State private var syncs: Bool
    @State private var host = ""
    @State private var user = ""
    @State private var secret = ""
    @State private var name = ""
    @State private var place = ""
    @State private var listed = false
    @State private var file: URL?
    @State private var fault = ""
    @State private var busy = false

    init(m: Mobile, layer: DialogLayer, accounts: Accounts, service: Service) {
        self.m = m
        self.layer = layer
        self.accounts = accounts
        self.service = service
        _syncs = State(initialValue: service.login)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(2)) {
                if !service.login {
                    Labelled(name: "方法") { pick(way(syncs), "intake-mode", "方法", [false, true].map { on in Choice(way(on), "", on == syncs) { syncs = on } }) }
                }
                if syncs { account } else { source }
            }
            Foot {
                Btn("キャンセル", fill: .ghost, tag: "caldav-cancel", enabled: !busy) { m.layers.close(layer) }
                Btn(syncs ? "次へ" : "取り込む", fill: .primary, tag: syncs ? "caldav-connect" : "intake-import", busy: busy, run: submit)
            }
            if !fault.isEmpty { Txt(fault, color: C.danger) }
        }
    }

    private func way(_ on: Bool) -> String { on ? "同期する" : service.slack ? "取り込む" : "ファイルから取り込む" }

    private func pick(_ value: String, _ tag: String, _ tip: String, _ choices: [Choice]) -> some View {
        Plain(value, "chevron-down", tag: tag, tip: tip, enabled: !busy, wide: true) { m.layers.menu($0, choices) }
    }

    @ViewBuilder private var account: some View {
        if service.slack { list("caldav-list") }
        if service.server { server(service.host) }
        if service.login { Labelled(name: "ユーザー名") { Entry(user, hint: service.userHint, tip: "ユーザー名", tag: "caldav-user", kind: .asciiCapable) { user = $0 } } }
        password
        Labelled(name: "説明") { Entry(name, hint: "省略可", tip: "説明", tag: "caldav-name") { name = $0 } }
    }

    private func list(_ tag: String) -> some View {
        Labelled(name: "リスト") { Entry(host, hint: "https://example.slack.com/lists/…", tip: "リスト", tag: tag, kind: .URL) { host = $0 } }
    }

    private func server(_ hint: String) -> some View {
        Labelled(name: "サーバー") { Entry(host, hint: hint, tip: "サーバー", tag: "caldav-url", kind: .URL) { host = $0 } }
    }

    private var password: some View {
        Labelled(name: service.secret) { Entry(secret, hint: service.secretHint, tip: service.secret, tag: "caldav-password", secret: true) { secret = $0 } }
    }

    @ViewBuilder private var source: some View {
        if service.slack {
            Labelled(name: "種類") {
                pick(listed ? "リスト" : "リマインダー", "intake-slack-kind", "種類", [Choice("リマインダー", "", !listed) { listed = false }, Choice("リスト", "", listed) { listed = true }])
            }
            if listed { list("intake-list") }
            password
        } else {
            Labelled(name: "ファイル") {
                Plain(file?.lastPathComponent ?? "ファイルを選ぶ", "folder", tag: "intake-file", enabled: !busy, wide: true) { _ in Picker.files(m) { if let url = $0.first { file = url } } }
            }
            if service.project { server("\(service.host)（省略可）") }
        }
        Labelled(name: "取り込む先") {
            let spaces = accounts.catalog?.rows("workspaces") ?? []
            pick(
                spaces.first { $0.selfID == place }?.text("name") ?? "新しいワークスペース", "intake-place", "取り込む先",
                [Choice("新しいワークスペース", "", place.isEmpty) { place = "" }] + spaces.map { row in Choice(row.text("name"), "", row.selfID == place) { place = row.selfID } }
            )
        }
    }

    private func missing() -> String {
        let blank = { (text: String) in text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        if !syncs, !service.slack { return file == nil ? "ファイルを選んでください" : "" }
        if service.slack, syncs || listed, blank(host) { return "Slack リストの URL を入れてください" }
        let gaps = [
            service.server && blank(host) ? "サーバー" : "", service.login && blank(user) ? "ユーザー名" : "", blank(secret) ? service.secret : "",
        ].filter { !$0.isEmpty }
        return gaps.isEmpty ? "" : gaps.joined(separator: "・") + "を入れてください"
    }

    private func submit() {
        guard !busy, !m.locked else { return }
        fault = missing()
        guard fault.isEmpty else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let target = service.slack ? host.trimmingCharacters(in: .whitespacesAndNewlines) : whole(host)
                let reply: Record
                if syncs {
                    reply = try await accounts.send("add", ["name": name, "provider": service.id, "endpoint": target, "model": user, "token": secret], token: secret)
                } else if service.slack {
                    reply = try await accounts.send("import", ["provider": listed ? "slack_list" : "slack_reminder", "endpoint": listed ? target : "", "workspace": place, "token": secret])
                } else {
                    guard let file else { return }
                    reply = try await m.staged(file) { copy in
                        try await accounts.send("import", ["provider": service.id, "endpoint": target, "workspace": place, "path": copy.path])
                    }
                }
                m.layers.close(layer)
                m.say(reply.text("message"))
                try await m.load()
            } catch { fault = error.localizedDescription }
        }
    }
}

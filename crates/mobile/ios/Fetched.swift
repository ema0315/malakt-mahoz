import SwiftUI

@MainActor final class Fetched: ObservableObject {
    @Published private var changed = 0
    private var woken = Set<String>()

    private static func key(_ profile: String) -> String { "fetched.\(profile)" }

    private func items(_ profile: String) -> [Record] {
        guard let text = UserDefaults.standard.string(forKey: Fetched.key(profile)), let kept = try? parsed(text) else { return [] }
        return kept.rows("items")
    }

    private func keep(_ profile: String, _ items: [Record]) {
        UserDefaults.standard.set(line(["items": items] as Record), forKey: Fetched.key(profile))
        changed += 1
    }

    func wake(_ profile: String) {
        guard woken.insert(profile).inserted, has(profile) else { return }
        run(profile, ["fetched": "restore"])
    }

    @discardableResult
    func run(_ profile: String, _ what: Record) -> Int {
        guard let said = try? Rust.call("", what.with(["items": items(profile)])) else { return 0 }
        keep(profile, said.rows("items"))
        return said.int("made")
    }

    func has(_ profile: String) -> Bool { !items(profile).isEmpty }

    func shown(_ profile: String) -> Record {
        let items = items(profile)
        let missing = items.filter { !$0.text("place").isEmpty && !exists($0.text("place")) }.map { $0.int("id") }
        return (try? Rust.call("", ["fetched": "rows", "items": items, "missing": missing])) ?? [:]
    }

    static func place(_ file: URL) -> String {
        (try? file.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil))?.base64EncodedString() ?? ""
    }

    private func found(_ place: String) -> URL? {
        var stale = false
        return Data(base64Encoded: place).flatMap { try? URL(resolvingBookmarkData: $0, options: [], relativeTo: nil, bookmarkDataIsStale: &stale) }
    }

    private func exists(_ place: String) -> Bool {
        guard let url = found(place) else { return false }
        let open = url.startAccessingSecurityScopedResource()
        defer { if open { url.stopAccessingSecurityScopedResource() } }
        return FileManager.default.fileExists(atPath: url.path)
    }

    func open(_ m: Mobile, _ id: Int) {
        guard let item = items(m.profile).first(where: { $0.int("id") == id }), let url = found(item.text("place")) else { return }
        let open = url.startAccessingSecurityScopedResource()
        Files.open(m, url) { if open { url.stopAccessingSecurityScopedResource() } }
    }
}

struct FetchedButton: View {
    @ObservedObject var m: Mobile
    @ObservedObject var fetched: Fetched

    var body: some View {
        if fetched.has(m.profile) {
            Btn(icon: "download", fill: .ghost, size: .s, tip: tr("ダウンロード"), tag: "downloads", place: { rect in
                m.layers.popup(rect, .topRight) { _ in FetchedList(m: m, fetched: fetched) }
            })
        }
    }
}

private struct FetchedList: View {
    @ObservedObject var m: Mobile
    @ObservedObject var fetched: Fetched
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shown = fetched.shown(m.profile)
        let rows = shown.rows("rows")
        Popover(width: min(u(320), UIScreen.main.bounds.width - 16)) {
            HStack(spacing: s(1)) {
                Txt(tr("ダウンロード"), color: C.popoverText, lines: 1).wide()
                if shown.flag("clear") {
                    Btn(icon: "list-x", fill: .ghost, size: .s, tip: tr("一覧を消去"), tag: "downloads-clear") { fetched.run(m.profile, ["fetched": "clear"]) }
                }
                Btn(icon: "settings", fill: .ghost, size: .s, tip: tr("ダウンロードの設定"), tag: "downloads-settings") {
                    m.layers.closeMenus()
                    m.settingsSection("Browser", tr("ダウンロードの設定"))
                }
            }
            .padding(.leading, s(2))
            if rows.isEmpty { Quiet(tr("ダウンロードはまだありません。")).padding(.horizontal, s(2)).padding(.vertical, s(2)) }
            ForEach(rows, id: \.selfID) { row in line(row) }
        }
    }

    private func line(_ row: Record) -> some View {
        let id = row.int("id")
        let opens = row.flag("open")
        return HStack(spacing: s(2)) {
            HStack(spacing: s(2.5)) {
                if row.flag("running") { Spinner(rem(1)) } else { Icon(row.flag("gone") ? "file-x" : "file-down", size: rem(1), tint: row.flag("gone") ? C.mutedText : C.popoverText) }
                VStack(alignment: .leading, spacing: 0) {
                    Txt(row.text("name"), color: row.flag("gone") ? C.mutedText : C.popoverText, lines: 1)
                    if !row.text("detail").isEmpty { Txt(row.text("detail"), size: Size.XS, color: row.flag("failed") ? C.danger : C.mutedText, lines: 1) }
                }
                .wide()
            }
            .padding(.horizontal, s(2))
            .frame(minHeight: 44)
            .press("download:\(id)", label: row.text("name"), enabled: true, active: C.accent, corner: Round.md, hold: { menu($0, row) }, at: { rect in
                if opens { open(id) } else { menu(rect, row) }
            })
            if !row.flag("running") { RemoveX(tr("一覧から削除"), tag: "download-remove:\(id)") { fetched.run(m.profile, ["fetched": "remove", "id": id]) } }
        }
        .padding(.trailing, s(1))
    }

    private func open(_ id: Int) {
        m.layers.closeMenus()
        fetched.open(m, id)
    }

    private func menu(_ rect: CGRect, _ row: Record) {
        let id = row.int("id")
        var items: [Choice] = []
        if row.flag("open") { items.append(Choice(tr("開く"), "external-link") { open(id) }) }
        items.append(Choice(tr("リンクをコピー"), "link") { m.copy(row.text("url")) })
        if !row.flag("running") { items += [.line, Choice(tr("一覧から削除"), "x") { fetched.run(m.profile, ["fetched": "remove", "id": id]) }] }
        m.layers.menu(rect, items, .free)
    }
}

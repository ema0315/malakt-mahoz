import SwiftUI

extension Mobile {
    func hear(_ host: String, _ said: String) {
        guard !locked, said.hasPrefix("notice:"), let told = try? parsed(String(said.dropFirst(7))) else { return }
        run { [self] in
            let values: Record = ["source": "browser", "app": host, "title": told.text("title"), "body": told.text("body")]
            let told = try await send(native("incoming", ["command": "capture", "values": values]))
            if told.flag("changed") || told.flag("missed") { try await load() }
        }
    }

    fileprivate func dismiss(_ id: String) {
        run { [self] in
            _ = try await send(native("incoming", ["command": "dismiss", "values": ["id": id] as Record]))
            try await load()
        }
    }

    fileprivate func catchApp(_ id: String) {
        run { [self] in
            _ = try await send(native("incoming", ["command": "rule", "values": ["id": id] as Record]))
            try await load()
        }
    }

    fileprivate func answerNotice(_ id: String) {
        run { [self] in
            let told = try await send(native("incoming", ["command": "draft", "values": ["id": id] as Record]))
            let bot = told.text("bot")
            let key = Talk.draftKey(bot, "")
            drafts[key] = [drafts[key], told.text("message")].filter { !$0.isEmpty }.joined(separator: "\n")
            layers.clear()
            openChat(bot)
        }
    }
}

struct Caught: View {
    @ObservedObject var m: Mobile
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Reading(m, screen("caught")) { shown in
            let rows = shown.rows("rows")
            if rows.isEmpty { Quiet(tr("通知はありません。"), size: Size.SM) } else {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows, id: \.selfID) { row in line(row, row.selfID == rows.first?.selfID) }
                }
                .panel(.clear, C.border, Round.md)
            }
        }
    }

    private func line(_ row: Record, _ first: Bool) -> some View {
        let id = row.selfID
        let tone = row.flag("failed") ? C.danger : C.success
        let words = [row.text("title"), row.text("body")].filter { !$0.isEmpty }.joined(separator: " ").replacingOccurrences(of: "\n", with: " ")
        return HStack(spacing: s(2)) {
            VStack(alignment: .leading, spacing: s(0.5)) {
                HStack(spacing: s(2)) {
                    Txt(row.text("app"), lines: 1).wide()
                    Txt(row.text("time"), size: Size.XS, color: C.mutedText, mono: true, lines: 1).fixedSize()
                }
                Quiet(words, lines: 1)
                if !row.text("rule").isEmpty {
                    Limit(max: u(160)) {
                        Txt(row.text("rule"), size: Size.XS, color: tone, lines: 1)
                            .padding(.horizontal, s(2))
                            .background(Capsule(style: .circular).fill(tone.opacity(0.15)))
                    }
                }
            }
            .wide()
            if row.flag("held") {
                RemoveX(tr("一覧から消す"), tag: "caught-remove:\(id)") { m.dismiss(id) }
            } else if row.text("rule").isEmpty {
                Btn(icon: "plus", fill: .ghost, size: .xs, tip: tr("この通知元でルールを追加"), tag: "caught-rule:\(id)") { m.catchApp(id) }
            }
        }
        .padding(.leading, s(3)).padding(.trailing, s(1)).padding(.vertical, s(1.5))
        .press("caught:\(id)", label: "\(row.text("app")) \(row.text("title"))", enabled: row.flag("held"), active: C.muted) { m.answerNotice(id) }
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule() } }
    }
}

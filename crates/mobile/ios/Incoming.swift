import SwiftUI
import UserNotifications

extension Mobile {
    func capture(_ source: String, _ app: String, _ title: String, _ body: String) async throws -> Bool {
        let values: Record = ["source": source, "app": app, "title": title, "body": body]
        return try await send(native("incoming", ["command": "capture", "values": values])).flag("changed")
    }

    fileprivate func gather() {
        run { [self] in
            let target = profile
            let alerts = await UNUserNotificationCenter.current().deliveredNotifications()
            var count = 0
            for alert in alerts {
                guard !locked, target == profile else { return }
                let told = alert.request.content
                if try await capture("os", "Malakt Mahoz", told.title, told.body) { count += 1 }
            }
            say("\(count) 件の通知を取り込みました。")
            try await load()
        }
    }

    fileprivate func dismiss(_ id: String) {
        run { [self] in
            _ = try await send(native("incoming", ["command": "dismiss", "values": ["id": id] as Record]))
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

struct CatchOs: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        let on = row.text("value") == "true"
        HStack(spacing: s(1)) {
            if on {
                Btn(icon: "clipboard-paste", fill: .ghost, size: .s, tip: "通知を貼り付け", tag: "catch-paste") {
                    m.layers.dialog("通知を貼り付け") { layer in PastedNotice(m: m, layer: layer) }
                }
                Btn(icon: "bell", fill: .ghost, size: .s, tip: "このアプリの通知を取り込む", tag: "catch-own", run: m.gather)
            }
            OnOff(on, tip: row.text("name"), tag: "switch:\(row.selfID)") { m.put(row, $0) }
        }
    }
}

private struct PastedNotice: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @State private var app = ""
    @State private var title = ""
    @State private var words = ""
    @State private var busy = false

    private var ready: Bool { !app.isEmpty && !(title + words).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            Part("通知元") { Entry(app, tip: "通知元", tag: "notice-app") { app = $0 } }
            Part("件名") { Entry(title, tip: "件名", tag: "notice-title") { title = $0 } }
            Part("本文") { Entry(words, tip: "本文", tag: "notice-body", lines: 4) { words = $0 } }
            Foot { Btn("取り込む", fill: .primary, tag: "notice-capture", enabled: ready, busy: busy, run: keep) }
        }
    }

    private func keep() {
        busy = true
        m.run {
            defer { busy = false }
            guard try await m.capture("os", app, title, words) else {
                m.say("合うルールがないか、取り込み済みです。")
                return
            }
            m.layers.close(layer)
            m.say("通知を取り込みました。")
            try await m.load()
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
            if rows.isEmpty { Quiet("通知はありません。", size: Size.SM) } else {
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
                Limit(max: u(160)) {
                    Txt(row.text("rule"), size: Size.XS, color: tone, lines: 1)
                        .padding(.horizontal, s(2))
                        .background(Capsule(style: .circular).fill(tone.opacity(0.15)))
                }
            }
            .wide()
            RemoveX("一覧から消す", tag: "caught-remove:\(id)") { m.dismiss(id) }
        }
        .padding(.leading, s(3)).padding(.trailing, s(1)).padding(.vertical, s(1.5))
        .press("caught:\(id)", label: "\(row.text("app")) \(row.text("title"))", active: C.muted) { m.answerNotice(id) }
        .padding(.top, first ? 0 : 1)
        .overlay(alignment: .top) { if !first { Rule() } }
    }
}

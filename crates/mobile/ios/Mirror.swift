import SwiftUI
import UIKit

func distant(_ what: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["far": what]) }

extension Mobile {
    static func mirrors(_ key: String) -> Bool { key.hasPrefix("pc-") }

    var mirrored: Bool { Mobile.mirrors(profile) }
    var pcUnguarded: Bool { mirrored && far.flag("bare") }
    var edits: Bool { !mirrored || far.flag("can") }

    func reach(_ key: String) async throws {
        var news = try await send(distant("open", ["secret": pcSecret(), "lock": true]), key)
        let until = Date().addingTimeInterval(15)
        while !news.flag("open"), news.flag("bare") ? news.text("why").isEmpty : news.int("at") == 0, news.text("state") != "refused", Date() < until {
            try await Task.sleep(nanoseconds: 200_000_000)
            news = try await send(distant("info"), key)
        }
    }

    func joined(_ key: String, _ pc: Record) async throws {
        _ = try await send(distant("joined", ["pc": pc]), key)
        prefs.set(true, forKey: "lock.\(key)")
        try await change(key, pc.text("name"), proven: true)
    }

    func dropMirror(_ key: String) {
        layers.confirm("この端末から外す", "「\(profiles[key] ?? "")」をこの端末から外します。PC のデータは残ります。", "外す") { [self] in
            run { [self] in
                if key == profile { try await change("data", profiles["data"] ?? "") }
                _ = try await send(distant("forget"), key)
                forgetProfile(key)
            }
        }
    }

    func syncSheet(_ key: String) {
        layers.dialog("デバイス間同期") { [self] layer in MirrorSheet(m: self, key: key) { [self] in layers.close(layer) } }
    }
}

struct MirrorChip: View {
    @ObservedObject var m: Mobile
    @Environment(\.look) private var look

    private var told: (String, String)? {
        guard m.mirrored, !m.far.isEmpty else { return nil }
        if m.far.text("state") == "refused" { return ("link-2-off", "PC で登録が取り消されました") }
        if !m.far.flag("open") {
            if m.far.text("state") == "opening" && m.far.text("why").isEmpty { return nil }
            return ("wifi-off", m.far.text("when").isEmpty ? "未接続" : "\(m.far.text("when")) 時点")
        }
        return m.far.flag("edit") ? nil : ("eye", "閲覧のみ")
    }

    var body: some View {
        let _ = look
        ZStack {
            if let (icon, text) = told {
                HStack(spacing: s(1.5)) {
                    Icon(icon, size: rem(0.875), tint: C.mutedText)
                    Txt(text, size: Size.XS, lines: 1)
                }
                .padding(.horizontal, s(3)).frame(height: s(7))
                .pane(s(3.5), thick: .menu, inset: false)
                .padding(.top, s(1))
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("mirror-chip")
                .transition(.emerge)
            }
        }
        .animation(quint(0.2), value: told?.1)
    }
}

private struct MirrorSheet: View {
    @ObservedObject var m: Mobile
    let key: String
    let close: () -> Void
    @State private var info = Record()
    @State private var name = ""
    @State private var saves = 0
    @State private var saved = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(1)) {
                HStack(spacing: s(1)) {
                    Quiet("このスマホでの名前")
                    Spacer(minLength: 0)
                    if saved {
                        HStack(spacing: s(1)) {
                            Icon("check", size: rem(0.875), tint: C.success)
                            Quiet("保存済み")
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("mirror-saved")
                        .transition(.opacity)
                    }
                }
                .animation(quint(0.2), value: saved)
                Entry(name, tip: "このスマホでの名前", tag: "mirror-name", enabled: !info.flag("sync"), leave: save) { name = $0 }
            }
            Split { Txt("名前を PC と同期") } control: {
                Toggle(info.flag("sync"), tip: "名前を PC と同期", tag: "mirror-sync") { put(name.isEmpty ? info.text("theirs") : name, $0) }
            }
            Rule()
            Split { Txt("PC") } control: { Quiet(info.text("pc"), size: Size.SM, lines: 1).accessibilityIdentifier("mirror-pc") }
            Split { Txt("権限") } control: { Quiet(info.flag("edit") ? "編集" : "閲覧のみ", size: Size.SM, lines: 1).accessibilityIdentifier("mirror-access") }
            Rule()
            Plain("この端末から外す", "trash", tag: "mirror-drop") { _ in
                close()
                m.dropMirror(key)
            }
        }
        .task(id: "\(m.stamp)") { await load() }
        .task(id: saves) {
            guard saves > 0 else { return }
            saved = true
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if !Task.isCancelled { saved = false }
        }
        .onDisappear(perform: save)
    }

    private func load() async {
        guard let next = try? await m.send(distant("info"), key) else { return }
        if name == info.text("name") { name = next.text("name") }
        info = next
    }

    private func save() {
        let next = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !info.flag("sync"), !next.isEmpty, next != info.text("name") { put(next, false) }
    }

    private func put(_ own: String, _ sync: Bool) {
        m.run {
            info = try await m.send(distant("name", ["own": own, "sync": sync]), key)
            name = info.text("name")
            m.nameProfile(key, name)
            if !sync { saves += 1 }
        }
    }
}

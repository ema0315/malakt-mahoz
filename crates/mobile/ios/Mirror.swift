import SwiftUI
import UIKit
import WebKit

func distant(_ what: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["far": what]) }

extension Mobile {
    nonisolated static func mirrors(_ key: String) -> Bool { key.hasPrefix("pc-") }

    var mirrored: Bool { Mobile.mirrors(profile) }
    var pcUnguarded: Bool { mirrored && far.flag("bare") }
    var edits: Bool { !mirrored || far.flag("can") }
    var writes: Bool { !mirrored || far.flag("edit") }
    var signal: String { far.text("signal").isEmpty ? "offline" : far.text("signal") }

    func reach(_ key: String) async throws {
        var news = try await send(distant("open", ["secret": pcSecret(), "lock": true]), key)
        let until = Date().addingTimeInterval(15)
        while !news.flag("open"), news.flag("bare") ? news.text("why").isEmpty : news.int("at") == 0, news.text("state") != "refused", Date() < until {
            try await Task.sleep(nanoseconds: 200_000_000)
            news = try await send(news.text("state") == "closed" ? distant("open", ["secret": pcSecret(), "lock": true]) : distant("info"), key)
        }
    }

    func joined(_ key: String, _ pc: Record) async throws {
        _ = try await send(distant("joined", ["pc": pc]), key)
        prefs.set(true, forKey: "lock.\(key)")
        try await change(key, pc.text("name"), proven: true)
    }

    func dropMirror(_ key: String) {
        layers.confirm(tr("この端末から外す"), tr("「{name}」をこの端末から外します。PC のデータは残ります。", ["name": profiles[key] ?? ""]), tr("外す")) { [self] in
            run { [self] in
                if key == profile { try await goHome() }
                if #available(iOS 17.0, *) { await Cookies.store(key).removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) }
                _ = try await send(distant("forget"), key)
                forgetProfile(key)
            }
        }
    }

    func syncNow() {
        guard signal != "updating" else { return }
        run { [self] in
            if try await send(distant("sync", ["secret": pcSecret()])).flag("open") { try await load() }
        }
    }

    func tie(_ space: Record) -> Tie? {
        if space.isNull("synced") { return nil }
        let account = space.text("account")
        let state = mirrored ? far.obj("ties").obj(account) : Record()
        let fault = accounts.faults[account] ?? state.text("error")
        let (signal, told): (String, String)
        if space.flag("orphan") { (signal, told) = ("offline", tr("連携のアカウントがありません")) }
        else if mirrored && !far.flag("open") { (signal, told) = ("offline", tr("オフライン")) }
        else if accounts.syncing.contains(account) || state.flag("syncing") { (signal, told) = ("updating", tr("更新中")) }
        else if !fault.isEmpty { (signal, told) = ("offline", fault) }
        else { (signal, told) = ("online", tr("オンライン")) }
        return Tie(signal: signal, told: "\(space.text("synced"))　\(told)", account: space.flag("orphan") ? "" : account)
    }

    func syncSheet(_ key: String) {
        layers.dialog(tr("デバイス間同期")) { [self] layer in MirrorSheet(m: self, key: key) { [self] in layers.close(layer) } }
    }
}

struct Tie {
    let signal: String
    let told: String
    let account: String
}

private let turn = 0.9

private func settling(_ from: Double, _ by: Double, _ span: Double, _ x: Double) -> Double {
    let speed = 360 * span / turn
    return from + speed * (x - 2 * x * x + x * x * x) + by * (3 * x * x - 2 * x * x * x)
}

private struct Turning {
    var since: Date?
    var stopped: Date?

    func angle(_ now: Date, _ settle: Double) -> Double {
        guard let since else { return 0 }
        guard let stopped else { return max(0, now.timeIntervalSince(since)) / turn * 360 }
        let from = (max(0, stopped.timeIntervalSince(since)) / turn * 360).truncatingRemainder(dividingBy: 360)
        let least = 120 * settle / turn
        var by = 180 - from.truncatingRemainder(dividingBy: 180)
        while by < least { by += 180 }
        return settling(from, by, settle, min(1, max(0, now.timeIntervalSince(stopped)) / settle))
    }
}

struct SyncMark: View {
    let signal: String
    let size: CGFloat
    var tint: Color?
    @State private var turning = Turning()
    @Environment(\.ink) private var ink
    @Environment(\.look) private var look

    private var settle: Double { max(0.1, Look.data.num("settle", 600) / 1000) }
    private var done: Bool { signal == "synced" }
    private var off: Bool { signal == "offline" && turning.since == nil }

    var body: some View {
        let _ = look
        ZStack {
            if let since = turning.since {
                TimelineView(.animation(minimumInterval: 1 / 60, paused: false)) { time in
                    arrows.rotationEffect(.degrees(turning.angle(max(time.date, since), settle)))
                }
            } else { arrows.opacity(off ? 0 : 1) }
            Icon("refresh-cw-off", size: size, tint: tint).opacity(off ? 1 : 0)
            tick
        }
        .frame(width: size, height: size)
        .compositingGroup()
        .animation(quint(0.15), value: off)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .task(id: signal == "updating") {
            if signal == "updating" {
                if !Look.still { turning = Turning(since: Date()) }
                return
            }
            guard turning.since != nil else { return }
            turning.stopped = Date()
            try? await Task.sleep(nanoseconds: UInt64(settle * 1_000_000_000))
            if !Task.isCancelled { turning = Turning() }
        }
    }

    private var arrows: some View { Icon("refresh-cw", size: size, tint: tint) }

    private var tick: some View {
        ZStack {
            Circle().frame(width: size * 0.68, height: size * 0.68).scaleEffect(done ? 1 : 0.01).position(x: size * 0.76, y: size * 0.76).blendMode(.destinationOut)
            Path { path in
                path.move(to: CGPoint(x: size * 0.57, y: size * 0.77))
                path.addLine(to: CGPoint(x: size * 0.71, y: size * 0.91))
                path.addLine(to: CGPoint(x: size * 0.95, y: size * 0.62))
            }
            .stroke(tint ?? ink ?? C.foreground, style: StrokeStyle(lineWidth: size * 0.11, lineCap: .round, lineJoin: .round))
        }
        .opacity(done ? 1 : 0)
        .animation(done ? quint(0.2)?.delay(settle) : quint(0.3), value: done)
    }
}

struct SyncButton: View {
    @ObservedObject var m: Mobile
    @State private var anchor = Anchor()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let told = m.far.text("told").isEmpty ? tr("オフライン") : m.far.text("told")
        ZStack {
            Btn(icon: "", fill: .ghost, size: .s, tip: told, tag: "sync-now") { m.syncNow() }
            SyncMark(signal: m.signal, size: grip(rem(Big.s.icon)))
        }
        .background(Pin(anchor: anchor))
        .onChange(of: m.nudges) { _ in m.layers.tip(told, anchor.rect) }
    }
}

struct SpaceMark: View {
    @ObservedObject var m: Mobile
    @ObservedObject var accounts: Accounts
    let space: Record
    @State private var ran = false
    @State private var done = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if let tie = m.tie(space) {
            SyncMark(signal: done && tie.signal == "online" ? "synced" : tie.signal, size: grip(s(3.5)), tint: C.mutedText)
                .frame(width: TOUCH, height: TOUCH)
                .press("space-sync:\(space.selfID)", label: tie.told, active: C.pressed, corner: Round.md, more: "", hold: { m.layers.tip(tie.told, $0) }, at: { rect in
                    m.layers.tip(tie.told, rect)
                    if m.edits && !tie.account.isEmpty { accounts.sync(tie.account) }
                })
                .task(id: tie.signal) {
                    done = ran && tie.signal == "online"
                    ran = tie.signal == "updating"
                    guard done else { return }
                    try? await Task.sleep(nanoseconds: UInt64((Look.data.num("settle") + Look.data.num("check")) * 1_000_000))
                    if !Task.isCancelled { done = false }
                }
        }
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
                    Quiet(tr("このスマホでの名前"))
                    Spacer(minLength: 0)
                    if saved {
                        HStack(spacing: s(1)) {
                            Icon("check", size: rem(0.875), tint: C.success)
                            Quiet(tr("保存済み"))
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("mirror-saved")
                        .transition(.opacity)
                    }
                }
                .animation(quint(0.2), value: saved)
                Entry(name, tip: tr("このスマホでの名前"), tag: "mirror-name", enabled: !info.flag("sync"), leave: save) { name = $0 }
            }
            Split { Txt(tr("名前を PC と同期")) } control: {
                Toggle(info.flag("sync"), tip: tr("名前を PC と同期"), tag: "mirror-sync") { put(name.isEmpty ? info.text("theirs") : name, $0) }
            }
            Rule()
            Split { Txt("PC") } control: { Quiet(info.text("pc"), size: Size.SM, lines: 1).accessibilityIdentifier("mirror-pc") }
            Split { Txt(tr("権限")) } control: { Quiet(info.flag("edit") ? tr("編集") : tr("閲覧のみ"), size: Size.SM, lines: 1).accessibilityIdentifier("mirror-access") }
            Rule()
            Plain(tr("この端末から外す"), "trash", tag: "mirror-drop") { _ in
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

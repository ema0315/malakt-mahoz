import SwiftUI
import UIKit

let linkCode = "malakt-link:"

func pcAction(_ command: String, _ entries: [String: Any?] = [:]) -> Record { native("pc", entries).with(["command": command]) }
func linked(_ what: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["link": what]) }

@MainActor final class PcLink: ObservableObject {
    private unowned let m: Mobile
    let pc: String
    @Published private(set) var state = "closed"
    @Published private(set) var error = ""
    @Published private(set) var shells: [Record] = []
    @Published private(set) var shell = ""
    @Published private(set) var terminals: [Record]?
    private(set) var strip: Record?
    var heard: () -> Void = {}

    init(_ m: Mobile, _ pc: String) {
        self.m = m
        self.pc = pc
    }

    var ready: Bool { state == "open" }

    func follow(_ terminal: Int? = nil, begin: @escaping @MainActor () async -> Void = {}, draw: @escaping @MainActor (Record) -> Void = { _ in }) async {
        await m.remote.using {
            while !Task.isCancelled {
                for await on in m.$awake.values where on { break }
                do { try await listen(terminal, begin, draw) } catch {
                    if error is CancellationError || Task.isCancelled { return }
                    state = "closed"
                    self.error = error.localizedDescription
                    try? await Task.sleep(nanoseconds: 2_000_000_000)
                }
                try? await Task.sleep(nanoseconds: 200_000_000)
            }
        }
    }

    private func listen(_ terminal: Int?, _ begin: @MainActor () async -> Void, _ draw: @MainActor (Record) -> Void) async throws {
        try Task.checkCancellation()
        _ = try await m.send(pcAction("open", ["id": pc, "secret": try m.connections.linkKey(), "lock": m.lockEnabled]))
        try Task.checkCancellation()
        await begin()
        var seen = 0
        while m.awake {
            let news = try await m.hear(linked("wait", ["id": pc, "after": seen, "terminal": terminal, "shown": seen]))
            seen = news.int("revision")
            let opened = !ready && news.text("state") == "open"
            take(news)
            if opened { await m.remote.load() }
            if state == "closed" { return }
            if let screen = news.maybe("screen") { draw(screen) }
        }
    }

    private func take(_ news: Record) {
        let next = (news.text("state"), news.text("why"))
        if state != next.0 { state = next.0 }
        if error != next.1 { error = next.1 }
        if state == "open" {
            let rows = news.rows("terminals")
            strip = news.maybe("strip")
            if line(shells) != line(news.rows("shells")) { shells = news.rows("shells") }
            if shell != news.text("shell") { shell = news.text("shell") }
            if terminals == nil || line(terminals ?? []) != line(rows) { terminals = rows }
        }
        heard()
    }

    func ask(_ what: String, _ entries: [String: Any?] = [:]) async throws -> Record {
        try await m.send(linked("ask", ["id": pc, "ask": json(entries).with(["do": what])]))
    }
}

@MainActor private final class Outbox {
    private unowned let m: Mobile
    private let pc: String
    private var queue: [Record] = []
    private var busy = false

    init(_ m: Mobile, _ pc: String) {
        self.m = m
        self.pc = pc
    }

    func push(_ ask: Record) {
        if !joined(ask) { queue.append(ask) }
        guard !busy else { return }
        busy = true
        Task {
            while !queue.isEmpty { await deliver(queue.removeFirst()) }
            busy = false
        }
    }

    private func deliver(_ ask: Record) async {
        do { _ = try await m.send(linked("ask", ["id": pc, "ask": ask])) } catch {
            if !["view", "leave", "fit", "scroll"].contains(ask.text("do")) { m.fail(error.localizedDescription) }
        }
    }

    private func joined(_ ask: Record) -> Bool {
        guard var last = queue.last, last.text("do") == ask.text("do"), last.text("terminal") == ask.text("terminal") else { return false }
        switch ask.text("do") {
        case "type": last["text"] = last.text("text") + ask.text("text")
        case "press": last["keys"] = last.strings("keys") + ask.strings("keys")
        case "scroll": last["line"] = ask["line"]
        case "fit":
            last["cols"] = ask.int("cols")
            last["rows"] = ask.int("rows")
        default: return false
        }
        queue[queue.count - 1] = last
        return true
    }
}

@MainActor final class Remote: ObservableObject {
    private unowned let m: Mobile
    @Published private(set) var pcs: [Record] = []
    private var users = 0
    private var boxes: [String: Outbox] = [:]
    private var shown: [String: Far] = [:]

    init(_ m: Mobile) { self.m = m }

    func name(_ id: String) -> String { pcs.first { $0.selfID == id }?.text("name") ?? "" }

    func load() async {
        let target = m.profile
        do {
            let rows = try await m.send(pcAction("list"), target).rows("pcs")
            guard target == m.profile, !m.locked, line(rows) != line(pcs) else { return }
            pcs = rows
            try await m.loadJobs()
        } catch { if !(error is CancellationError), target == m.profile { m.fail(error.localizedDescription) } }
    }

    func forget() {
        pcs = []
        shown = [:]
    }

    func change(_ request: Record) {
        m.run { [self] in
            _ = try await m.send(request)
            await load()
        }
    }

    func using(_ block: () async -> Void) async {
        users += 1
        await block()
        users -= 1
        guard users == 0 else { return }
        Task {
            try? await Task.sleep(nanoseconds: 400_000_000)
            ease()
        }
    }

    func ease() {
        guard users == 0 || !m.awake else { return }
        let rested = rest(false)
        Task {
            await rested.value
            if m.awake { m.feed() }
        }
    }

    @discardableResult
    func rest(_ now: Bool) -> Task<Void, Never> { Task { [m = m] in _ = try? await m.send(linked("rest", ["now": now])) } }

    func push(_ pc: String, _ what: String, _ entries: [String: Any?]) {
        let box = boxes[pc] ?? Outbox(m, pc)
        boxes[pc] = box
        box.push(json(entries).with(["do": what]))
    }

    func show(_ pane: Far, _ terminal: Int, _ size: Far.Extent) {
        shown["\(pane.pc)/\(terminal)"] = pane
        push(pane.pc, "view", ["terminal": terminal, "cols": size.cols, "rows": size.rows])
    }

    func hide(_ pane: Far, _ terminal: Int) {
        let key = "\(pane.pc)/\(terminal)"
        guard shown[key] === pane else { return }
        shown[key] = nil
        push(pane.pc, "leave", ["terminal": terminal])
    }
}

extension View {
    func loadsPcs(_ m: Mobile, when on: Bool = true) -> some View { task(id: "\(m.profile).\(m.stamp)") { if on { await m.remote.load() } } }
}

struct Pcs<Label: View>: View {
    @ObservedObject var m: Mobile
    @ObservedObject var remote: Remote
    @ViewBuilder let label: () -> Label

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            label()
            ForEach(remote.pcs, id: \.selfID) { row in PcRow(m: m, id: row.selfID, name: row.text("name")) }
            Plain(tr("デバイス間同期"), "refresh-cw", tag: "pc-add") { _ in m.addPc() }
        }
        .loadsPcs(m)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pcs")
    }
}

struct PcState: View {
    @ObservedObject var link: PcLink
    @Environment(\.look) private var look

    private var seen: (String, Color?) {
        switch link.state {
        case "refused": return (tr("登録なし"), C.danger)
        case "open": return (tr("接続中"), C.success)
        case "opening" where link.error.isEmpty: return (tr("接続待ち"), nil)
        default: return (tr("未接続"), C.mutedText)
        }
    }

    var body: some View {
        let _ = look
        let (word, color) = seen
        HStack(spacing: s(1)) {
            if let color { Circle().fill(color).frame(width: s(2), height: s(2)) } else { Spinner(s(2.5)) }
            Quiet(word, lines: 1)
        }
        .fixedSize()
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("pc-state")
    }
}

private struct PcRow: View {
    @ObservedObject var m: Mobile
    let id: String
    let name: String
    @StateObject private var link: PcLink
    @Environment(\.look) private var look

    init(m: Mobile, id: String, name: String) {
        self.m = m
        self.id = id
        self.name = name
        _link = StateObject(wrappedValue: PcLink(m, id))
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(3)) {
            Icon("monitor", size: rem(1.125), tint: C.mutedText)
            VStack(alignment: .leading, spacing: s(0.5)) {
                Name(m, "pc:\(id)", name) { m.remote.change(pcAction("rename", ["id": id, "name": $0])) }
                PcState(link: link)
                if !link.error.isEmpty && link.state != "open" { Quiet(link.error) }
            }
            .wide()
            Btn(icon: "ellipsis", fill: .ghost, size: .s, tip: tr("{name} のメニュー", ["name": name]), tag: "pc-menu", place: menu)
        }
        .padding(.leading, s(3)).padding(.trailing, s(1)).padding(.vertical, s(2))
        .panel(.clear, C.border, Round.md)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc:\(name)")
        .task { await link.follow() }
    }

    private func menu(_ rect: CGRect) {
        m.layers.menu(rect, [
            Choice(tr("名前を変更"), "pen") { m.naming = "pc:\(id)" },
            Choice(tr("登録を取り消す"), "trash", danger: true) {
                m.layers.confirm(tr("登録を取り消す"), tr("「{name}」の登録を取り消します。使うときは追加し直します。", ["name": name]), tr("取り消す")) { m.remote.change(pcAction("forget", ["id": id])) }
            },
        ], .topRight)
    }
}

extension Mobile {
    func addPc() { layers.dialog(tr("デバイス間同期")) { layer in AddPc(m: self, layer: layer) } }
}

struct PcNeedsLock: View {
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: s(3)) {
            Icon("lock", size: rem(2.5), tint: C.mutedText)
            Txt(tr("PC のアプリのロックをオンにする必要があります"), align: .center)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("pc-needs-lock")
    }
}

struct NeedsLock: View {
    @ObservedObject var m: Mobile
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: s(3)) {
            Icon("lock", size: rem(2.5), tint: C.mutedText)
            Txt(tr("アプリのロックをオンにする必要があります"), align: .center)
            Btn(tr("ロックをオンにする"), "fingerprint-pattern", fill: .primary, tag: "lock-turn-on") { m.authenticate(true) }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("needs-lock")
    }
}

@MainActor private final class Joining: ObservableObject {
    private unowned let m: Mobile
    private let close: () -> Void
    @Published private(set) var name = ""
    @Published private(set) var fault = ""
    @Published private(set) var busy = false
    @Published private(set) var tried = ""
    @Published var typed = Draft()
    @Published private(set) var asked: Record?
    private var turn = 0
    private var stroke = 0

    init(_ m: Mobile, close: @escaping () -> Void) {
        self.m = m
        self.close = close
    }

    func listen() async {
        while !Task.isCancelled {
            do {
                let heard = try await m.hear(linked("nearby", ["shown": asked?.text("code") ?? ""]))
                if Task.isCancelled { return }
                asked = heard.text("code").isEmpty ? nil : heard
                if !heard.flag("listens") { try await Task.sleep(nanoseconds: 5_000_000_000) }
            } catch {
                if !(error is CancellationError) { m.fail(error.localizedDescription) }
                return
            }
        }
    }

    func answer(_ yes: Bool) {
        guard let code = asked?.text("code") else { return }
        asked = nil
        m.run { [self] in
            _ = try await m.send(linked("answer", ["yes": yes]))
            if yes { start(code) }
        }
    }

    func deaf() { Task { _ = try? await m.send(linked("deaf")) } }

    func scan(_ code: String) { if code != tried { start(code) } }

    func type(_ next: Draft) {
        guard next.text != typed.text else { return typed = next }
        let end = next.range.location == (next.text as NSString).length
        typed = next
        stroke += 1
        let mine = stroke
        m.run { [self] in
            let shown = try await m.send(pcAction("typing", ["text": next.text]))
            guard mine == stroke else { return }
            typed = Draft(shown.text("text"), end ? nil : typed.range)
            if shown.flag("done") { start(typed.text) }
        }
    }

    func start(_ code: String) {
        guard !busy else { return }
        turn += 1
        let mine = turn
        tried = code
        busy = true
        fault = ""
        name = ""
        Task {
            defer { if mine == turn { busy = false } }
            do {
                let kept = m.pcSecret()
                let asked = try await m.send(pcAction("join", ["code": code, "name": UIDevice.current.name, "secret": kept, "lock": m.lockEnabled]))
                guard mine == turn else { return quit() }
                if kept.isEmpty { try m.connections.keepLinkKey(asked.text("secret")) }
                name = asked.text("name")
                let done = try await m.send(pcAction("joined"))
                guard mine == turn else { return }
                try await m.joined(asked.text("profile"), done.obj("pc"))
                close()
            } catch { if mine == turn { fault = error.localizedDescription } }
        }
    }

    private func quit() { Task { _ = try? await m.send(pcAction("cancel")) } }

    func stop() {
        guard busy else { return }
        turn += 1
        busy = false
        quit()
    }
}

private struct AddPc: View {
    @ObservedObject var m: Mobile
    @StateObject private var join: Joining
    @Environment(\.look) private var look

    init(m: Mobile, layer: DialogLayer) {
        self.m = m
        _join = StateObject(wrappedValue: Joining(m) { m.layers.close(layer) })
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(3)) {
            if !m.lockEnabled { NeedsLock(m: m).frame(maxWidth: .infinity).padding(.vertical, s(6)) }
            else if join.busy { waiting } else {
                Group { if let asked = join.asked { question(asked.text("name")) } else { scanning } }
                    .task { await join.listen() }
            }
        }
        .onDisappear {
            join.stop()
            join.deaf()
        }
    }

    private func question(_ name: String) -> some View {
        VStack(spacing: s(3)) {
            Icon("monitor", size: rem(3), tint: C.mutedText)
            Txt(name, size: Size.LG, align: .center).accessibilityIdentifier("pc-name")
            Txt(tr("同期しますか？"))
            HStack(spacing: s(2)) {
                Btn(tr("いいえ"), tag: "pc-no") { join.answer(false) }
                Btn(tr("はい"), fill: .primary, tag: "pc-yes") { join.answer(true) }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, s(8))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc-asked")
    }

    private var waiting: some View {
        VStack(spacing: s(3)) {
            Icon("monitor", size: rem(3), tint: C.mutedText)
            if !join.name.isEmpty { Txt(join.name, size: Size.LG, align: .center).accessibilityIdentifier("pc-name") }
            HStack(spacing: s(2)) {
                Spinner()
                Txt(join.name.isEmpty ? tr("接続しています") : tr("PC で「はい」を押すと開きます"))
            }
            Btn(tr("中止", of: "button"), tag: "pc-stop") { join.stop() }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, s(8))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc-joining")
    }

    @ViewBuilder private var scanning: some View {
        CodeScanner { join.scan($0) }
        if !join.fault.isEmpty {
            HStack(spacing: s(2)) {
                Txt(join.fault, color: C.danger).wide().accessibilityIdentifier("fault")
                Btn(tr("再試行"), "refresh-cw", size: .s, tag: "pc-retry") { join.start(join.tried) }
            }
        }
        VStack(alignment: .leading, spacing: s(1)) {
            Quiet(tr("コード"))
            Field(join.typed, hint: "XXXX XXXX XXXX XXXX", tip: tr("コード"), tag: "pc-code", mono: true, size: Size.LG) { join.type($0) }
        }
    }
}

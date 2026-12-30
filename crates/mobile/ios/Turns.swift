import AVFoundation
import SwiftUI
import UIKit

private let PICTURE: CGFloat = 160

func stepText(_ text: String, _ detail: String) -> String {
    detail.isEmpty ? text : "\(text)\n\(detail)"
}

func trimmedLink(_ found: String) -> String {
    var link = found
    while let last = link.last {
        let unbalanced = last == ")" && link.filter { $0 == "(" }.count < link.filter { $0 == ")" }.count
        if !".,:;!?'*_~".contains(last) && !unbalanced { break }
        link.removeLast()
    }
    return link
}

@MainActor func stepMenu(_ layers: Layers?, _ rect: CGRect, _ text: String, _ linkFrom: String, _ open: OpenURLAction) {
    var items = [Choice(tr("コピー"), "copy") { UIPasteboard.general.string = text }]
    if let found = linkFrom.range(of: "https?://[!#-;=?-\\[\\]-_a-~]+", options: [.regularExpression, .caseInsensitive]) {
        let link = trimmedLink(String(linkFrom[found]))
        if let url = URL(string: link) { items.append(Choice(tr("ブラウザで開く"), "external-link") { open(url) }) }
        items.append(Choice(tr("リンクをコピー"), "link") { UIPasteboard.general.string = link })
    }
    layers?.menu(rect, items, .free)
}

struct StepLine: View {
    let text: String
    let state: String
    let detail: String
    var holds = true
    @Environment(\.look) private var look
    @Environment(\.layers) private var layers
    @Environment(\.openURL) private var openURL

    var body: some View {
        let _ = look
        if holds {
            line.tap("step", hold: { stepMenu(layers, $0, stepText(text, detail), stepText(text, detail), openURL) }, run: {})
        } else {
            line
        }
    }

    private var line: some View {
        HStack(alignment: .top, spacing: s(2)) {
            ZStack { mark }.frame(height: letters(Size.XS) * 1.618)
            VStack(alignment: .leading, spacing: 0) {
                Txt(text, size: Size.XS)
                if !detail.isEmpty { Txt(detail, size: Size.XS, color: state == "denied" ? C.mutedText : C.danger) }
            }
            .wide()
        }
    }

    @ViewBuilder private var mark: some View {
        switch state {
        case "running": Spinner(s(3))
        case "done": Icon("check", size: s(3), tint: C.success)
        case "denied": Icon("ban", size: s(3), tint: C.mutedText)
        default: Icon("x", size: s(3), tint: C.danger)
        }
    }
}

struct Turned: View {
    static let kinds: Set<String> = ["error", "choices", "refs", "files", "agent", "talk", "thread", "agents"]
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let bot: Record
    let row: Record
    let coat: Dress
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        shape.ink(nil).environment(\.halo, nil)
    }

    @ViewBuilder private var shape: some View {
        switch row.text("kind") {
        case "error": Fault(m: m, talk: row.flag("again") && m.writes && !talk.running ? talk : nil, signIn: row.text("signIn"), text: row.text("text"))
        case "choices": Options(m: m, talk: talk, row: row)
        case "refs": SentRefs(m: m, talk: talk, rows: row.rows("rows"))
        case "files": SentFiles(m: m, talk: talk, at: row.has("at") ? row.int("at") : nil, rows: row.rows("rows"), seat: row.text("seat"), made: row.flag("made"))
        case "agent": Continue(m: m, row: row)
        case "talk":
            Replied(m: m, row: row, coat: coat, icon: "terminal", end: "chevron-right", copies: tr("返事をコピー"), open: { m.exchange(talk, bot, row) }) {
                if last { Continue(m: m, row: row) }
            }
        case "thread":
            Replied(m: m, row: row, coat: coat, icon: row.flag("failed") ? "circle-x" : "circle-check", end: "", copies: tr("結果をコピー"), open: { m.openChat(row.text("bot").isEmpty ? talk.bot : row.text("bot"), row.text("chat")) }) { EmptyView() }
        default: Batch(m: m, talk: talk, row: row)
        }
    }

    private var last: Bool { talk.history.last { $0.text("kind") == "talk" && $0.runID == row.runID }?.int("at") == row.int("at") }
}

private extension Dictionary where Key == String, Value == Any {
    var runID: String { "\(obj("run").text("cli"))/\(obj("run").selfID)" }
    var place: Int { int("n") }
}

private struct Fault: View {
    let m: Mobile
    let talk: Talk?
    let signIn: String
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: s(1)) {
            Txt(text, color: C.dangerText)
                .wide()
                .tap("turn-error", hold: { m.layers.menu($0, [Choice(tr("エラーをコピー"), "copy") { m.copy(text) }], .free) }, run: {})
            if let talk { Again(m: m, talk: talk, signIn: signIn) }
        }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            .pane(Round.md, tint: C.danger, inset: false)
    }
}

private struct Options: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    let row: Record

    var body: some View {
        let open = row.flag("open") && m.writes && !talk.running
        let options = row.rows("options")
        Wrap {
            ForEach(Array(options.indices), id: \.self) { at in
                let text = options[at].text("text")
                Btn(text, options[at].flag("on") ? "check" : "", tag: "choice:\(text)", enabled: open, whole: true) { talk.pick(text) }
            }
        }
        .wide()
    }
}

private struct Sent: View {
    let icon: String
    let name: String
    let tag: String
    var tint: Color? = nil
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(1.5)) {
            Icon(icon, size: s(4), tint: tint ?? C.foreground)
            Txt(name, lines: 1)
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: s(8))
        .press(tag, label: name, active: C.pressed, corner: Round.lg, run: run)
        .pane(Round.lg, thick: .menu, inset: false)
    }
}

private struct SentRefs: View {
    let m: Mobile
    let talk: Talk
    let rows: [Record]

    var body: some View {
        Wrap(gap: s(1), end: true) {
            ForEach(Array(rows.indices), id: \.self) { at in
                let one = rows[at]
                Sent(icon: one.text("icon"), name: one.text("name"), tag: "ref:\(one.text("name"))", tint: hue(one.text("tint"), C.foreground)) {
                    if let go = one.maybe("go") { m.go(go) } else { talk.fault = one.text("gone") }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

struct HeldFile: View {
    let m: Mobile
    let talk: Talk
    let file: Carried
    let drop: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let picture = file.part?.flag("image") == true
        HStack(spacing: s(1)) {
            if let part = file.part {
                if picture { SentFile(m: m, chat: talk.id, bot: talk.bot, at: nil, one: part, size: 44) } else { Icon(part.text("icon"), size: s(3)) }
            } else { Spinner(rem(0.75)) }
            Limit(max: 220) { Txt(file.part?.text("name") ?? file.name, size: Size.XS, lines: 1) }
            RemoveX(tr("ファイルを外す"), run: drop)
        }
        .padding(.vertical, picture ? s(0.5) : 0)
        .padding(.leading, picture ? s(0.5) : s(2))
        .frame(minHeight: TOUCH)
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.secondary))
    }
}

struct SentFiles: View {
    let m: Mobile
    let talk: Talk
    let at: Int?
    let rows: [Record]
    var seat = ""
    var made = false

    var body: some View {
        Wrap(gap: s(1), end: !made) {
            ForEach(Array(rows.indices), id: \.self) { n in
                HStack(spacing: s(1)) {
                    SentFile(m: m, chat: talk.id, bot: talk.bot, at: at, one: rows[n], seat: seat)
                    if made && rows[n].text("name").hasSuffix(".mp3") {
                        Voice(m: m, key: "\(m.profile).\(talk.id).\(seat).\(at ?? 0).\(n)", ask: native("chat_file", ["id": talk.id, "bot": talk.bot, "at": at, "seat": seat, "n": rows[n].place, "shelf": ""]), name: rows[n].text("name"))
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: made ? .leading : .trailing)
    }
}

@MainActor private final class Sounding: NSObject, ObservableObject, AVAudioPlayerDelegate {
    static let shared = Sounding()
    @Published private(set) var playing = ""
    private var player: AVAudioPlayer?

    func toggle(_ m: Mobile, _ key: String, _ ask: Record, _ name: String) {
        let stops = playing == key
        stop()
        if stops { return }
        playing = key
        m.run { [self] in
            let folder = try Folder.fresh()
            defer { Folder.remove(folder) }
            do {
                let file = folder.appendingPathComponent(safeName(name))
                _ = try await m.send(ask.with(["path": file.path]))
                let data = try Data(contentsOf: file)
                guard playing == key else { return }
                try AVAudioSession.sharedInstance().setCategory(.playback, options: [.mixWithOthers])
                let next = try AVAudioPlayer(data: data)
                next.delegate = self
                guard next.play() else { throw CocoaError(.fileReadCorruptFile) }
                player = next
            } catch {
                if playing == key { stop() }
                throw error
            }
        }
    }

    private func stop() {
        player?.stop()
        player = nil
        playing = ""
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        let ended = ObjectIdentifier(player)
        Task { @MainActor in
            if self.player.map(ObjectIdentifier.init) == ended { self.stop() }
        }
    }
}

private struct Voice: View {
    let m: Mobile
    let key: String
    let ask: Record
    let name: String
    @ObservedObject private var sounding = Sounding.shared

    var body: some View {
        let on = sounding.playing == key
        Btn(icon: on ? "square" : "play", size: .s, tip: on ? tr("停止") : tr("再生"), tag: "play:\(name)") { sounding.toggle(m, key, ask, name) }
    }
}

private struct SentFile: View {
    let m: Mobile
    let chat: String
    let bot: String
    let at: Int?
    let one: Record
    var size = PICTURE
    var seat = ""
    @State private var image: UIImage?
    @Environment(\.look) private var look

    private var name: String { one.text("name") }
    private var key: String { at.map { "\(m.profile).\(chat).\(seat.isEmpty ? "\($0)" : seat).\(one.place)" } ?? "\(m.profile).\(one.text("path"))" }
    private var ask: Record { native("chat_file", ["id": chat, "bot": bot, "at": at, "seat": seat, "n": one.place, "shelf": at == nil ? one.text("path") : ""]) }

    var body: some View {
        let _ = look
        ZStack {
            if let image {
                Image(uiImage: image).resizable().aspectRatio(contentMode: .fill)
                    .frame(width: u(size), height: u(size))
                    .clipShape(RoundedRectangle(cornerRadius: Round.lg, style: .circular))
                    .overlay(Frame(color: C.border, corner: Round.lg))
                    .allowsHitTesting(false)
                    .tap("file:\(name)", label: name, hold: { m.pictureMenu($0, ask, name) }) { m.openFile(ask, name) }
            } else {
                Sent(icon: one.text("icon"), name: name, tag: "file:\(name)") { m.openFile(ask, name) }
            }
        }
        .task(id: key) {
            image = Pictures.ready(key)
            if image == nil && one.flag("image") { image = try? await Pictures.load(m, key, ask) }
        }
    }
}

struct Continue: View {
    @ObservedObject var m: Mobile
    let row: Record
    var size = Big.m
    var done: () -> Void = {}

    var body: some View {
        if m.mirrored && m.writes {
            Btn(tr("{name} で続ける", ["name": row.text("name")]), "terminal", size: size, tag: "continue-run") {
                m.run { [m] in
                    let made = try await m.send(native("continue_run", ["run": row.obj("run")]))
                    done()
                    m.window.terminal.show(m, made.text("pc"), made.int("terminal"), row.text("name"))
                    m.window.go(Place("terminal"))
                }
            }
            .holding { m.layers.menu($0, [Choice(tr("再開のコマンドをコピー"), "copy") { m.copy(row.text("command")) }], .free) }
        }
    }
}

private struct Replied<More: View>: View {
    let m: Mobile
    let row: Record
    let coat: Dress
    let icon: String
    let end: String
    let copies: String
    let open: () -> Void
    @ViewBuilder let more: () -> More
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let failed = row.flag("failed")
        let blocks = row.rows("prose")
        VStack(alignment: .leading, spacing: s(2)) {
            head.frame(maxWidth: .infinity)
            VStack(alignment: .leading, spacing: 0) {
                if blocks.isEmpty { Txt(row.text("text"), color: failed ? C.danger : nil) } else { Prose(m, blocks, color: coat.text, wide: true) }
            }
            .wide()
            .ink(coat.text)
            .padding(.horizontal, s(4)).padding(.vertical, s(3))
            .tap("reply", hold: { m.layers.menu($0, [Choice(copies, "copy") { m.copy(row.text("text")) }], .free) }, run: {})
            .pane(u(18), tint: coat.fill, line: coat.line, long: true, inset: false)
            more()
        }
    }

    private var head: some View {
        HStack(spacing: s(1.5)) {
            Icon(icon, size: s(3.5), tint: icon == "circle-x" ? C.danger : icon == "circle-check" ? C.success : C.mutedText)
            Quiet(row.text("title"), lines: 1)
            if !row.text("time").isEmpty { Txt(row.text("time"), size: Size.XS, color: C.mutedText, mono: true, lines: 1) }
            if !end.isEmpty { Icon(end, size: s(3.5), tint: C.mutedText) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: s(7))
        .press("open:\(row.text("title"))", label: row.text("title"), active: C.pressed, corner: Round.md, run: open)
    }
}

private struct Batch: View {
    let m: Mobile
    let talk: Talk
    let row: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let jobs = row.rows("rows")
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Icon("terminal", size: s(3), tint: row.flag("failed") ? C.danger : C.mutedText)
                Txt(row.text("text"), size: Size.XS, lines: 1).layoutPriority(1)
                Quiet(row.text("note"), lines: 1).wide()
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            ForEach(Array(jobs.indices), id: \.self) { line(jobs[$0]) }
        }
        .pane(Round.menu)
    }

    private func line(_ job: Record) -> some View {
        HStack(alignment: .top, spacing: s(2)) {
            StepLine(text: job.text("name"), state: job.text("state"), detail: job.text("detail"), holds: false)
            if !job.text("time").isEmpty { Txt(job.text("time"), size: Size.XS, color: C.mutedText, mono: true, lines: 1) }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .press("job:\(job.text("name"))", label: job.text("name")) {
            if let go = job.maybe("go") { m.go(go) } else { talk.fault = job.text("gone") }
        }
        .topLine()
    }
}

private extension Mobile {
    func exchange(_ talk: Talk, _ bot: Record, _ row: Record) {
        let said = talk.history.filter { $0.text("kind") == "talk" && $0.runID == row.runID }
        layers.dialog("\(bot.text("name")) ⇄ \(row.text("name"))") { [self] layer in
            ForEach(Array(said.indices), id: \.self) { at in
                Quiet(bot.text("name"))
                Txt(said[at].text("asked"))
                    .padding(.horizontal, s(4)).padding(.vertical, s(2))
                    .background(C.secondary, in: RoundedRectangle(cornerRadius: u(18), style: .circular))
                Quiet(said[at].text("name"))
                Prose(self, said[at].rows("prose"), wide: true)
                    .wide()
                    .padding(.horizontal, s(4)).padding(.vertical, s(3))
                    .overlay(Frame(color: C.border, corner: u(18)))
            }
            Continue(m: self, row: row) { [layers] in layers.close(layer) }
        }
    }
}

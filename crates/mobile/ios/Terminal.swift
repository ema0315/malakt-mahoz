import SwiftUI
import UIKit
import UniformTypeIdentifiers

let nightColor = hex("0f1115")
var paperColor: Color { nightColor.opacity(Look.solid ? 1 : C.deep ? 0.66 : 0.78) }
let inkColor = hex("d4d7dd")
let dimColor = hex("7d8590")
private let promptColor = hex("7ee787")
private let faultColor = hex("ff7b72")
let shellSize: CGFloat = 13 / 16
private let ansi = [
    "484f58", "ff7b72", "7ee787", "e3b341", "79c0ff", "d2a8ff", "76e3ea", "d4d7dd",
    "7d8590", "ffa198", "aff5b4", "f2cc60", "a5d6ff", "e2c5ff", "b3f0ff", "ffffff",
]
private let escapes = try? NSRegularExpression(
    pattern: "\u{1B}(?:\\[([0-9;:?]*)[ -/]*([@-~])|\\][^\u{07}\u{1B}]*(?:\u{07}|\u{1B}\\\\)|[@-Z\\\\^_])"
)

private func shade(_ index: Int) -> UIColor {
    if index < 16 { return UIColor(hex(ansi[max(0, index)])) }
    if index > 231 {
        let grey = CGFloat(8 + (index - 232) * 10) / 255
        return UIColor(red: grey, green: grey, blue: grey, alpha: 1)
    }
    let at = index - 16
    func part(_ step: Int) -> CGFloat { step == 0 ? 0 : CGFloat(55 + step * 40) / 255 }
    return UIColor(red: part(at / 36), green: part(at / 6 % 6), blue: part(at % 6), alpha: 1)
}

private struct Pen {
    let base: UIColor
    var ink: UIColor?
    var back: UIColor?
    var bold = false
    var under = false

    init(_ base: UIColor) { self.base = base }

    mutating func apply(_ codes: [Int]) {
        var at = 0
        while at < codes.count {
            let code = codes[at]
            switch code {
            case 0: self = Pen(base)
            case 1: bold = true
            case 22: bold = false
            case 4: under = true
            case 24: under = false
            case 30...37: ink = shade(code - 30)
            case 90...97: ink = shade(code - 82)
            case 39: ink = nil
            case 40...47: back = shade(code - 40)
            case 100...107: back = shade(code - 92)
            case 49: back = nil
            case 38, 48:
                var picked: UIColor?
                if at + 2 < codes.count, codes[at + 1] == 5 {
                    picked = shade(min(255, codes[at + 2]))
                    at += 2
                } else if at + 4 < codes.count, codes[at + 1] == 2 {
                    picked = UIColor(red: CGFloat(codes[at + 2]) / 255, green: CGFloat(codes[at + 3]) / 255, blue: CGFloat(codes[at + 4]) / 255, alpha: 1)
                    at += 4
                }
                if code == 38 { ink = picked } else { back = picked }
            default: break
            }
            at += 1
        }
    }

    func style(_ size: CGFloat, _ row: NSParagraphStyle) -> [NSAttributedString.Key: Any] {
        var made: [NSAttributedString.Key: Any] = [.font: Look.face(rem(size), bold: bold, mono: true), .foregroundColor: ink ?? base, .paragraphStyle: row]
        if let back { made[.backgroundColor] = back }
        if under { made[.underlineStyle] = NSUnderlineStyle.single.rawValue }
        return made
    }
}

func printed(_ text: String, _ color: UIColor, _ size: CGFloat = Size.XS) -> NSAttributedString {
    let whole = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n") as NSString
    let row = NSMutableParagraphStyle()
    row.lineBreakMode = .byCharWrapping
    row.minimumLineHeight = rem(size) * 1.54
    row.maximumLineHeight = row.minimumLineHeight
    let made = NSMutableAttributedString()
    var pen = Pen(color)
    var from = 0
    for match in escapes?.matches(in: whole as String, range: NSRange(location: 0, length: whole.length)) ?? [] {
        made.append(NSAttributedString(string: whole.substring(with: NSRange(location: from, length: match.range.location - from)), attributes: pen.style(size, row)))
        from = NSMaxRange(match.range)
        guard match.range(at: 2).location != NSNotFound, whole.substring(with: match.range(at: 2)) == "m" else { continue }
        let codes = whole.substring(with: match.range(at: 1)).split(whereSeparator: { $0 == ";" || $0 == ":" }).map { Int($0) ?? 0 }
        pen.apply(codes.isEmpty ? [0] : codes)
    }
    made.append(NSAttributedString(string: whole.substring(from: from), attributes: pen.style(size, row)))
    return made
}

private func plainText(_ text: String) -> String {
    escapes?.stringByReplacingMatches(in: text, range: NSRange(location: 0, length: (text as NSString).length), withTemplate: "") ?? text
}

struct Printed: UIViewRepresentable {
    private let text: NSAttributedString

    init(_ text: NSAttributedString) { self.text = text }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.isSelectable = true
        view.isScrollEnabled = false
        view.backgroundColor = .clear
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        if !view.attributedText.isEqual(to: text) { view.attributedText = text }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        guard let wide = proposal.width, wide.isFinite, wide > 0 else { return nil }
        return CGSize(width: wide, height: uiView.sizeThatFits(CGSize(width: wide, height: .greatestFiniteMagnitude)).height)
    }
}

struct ShortcutCommand {
    let id = UUID().uuidString.lowercased()
    let name: String
    let input: String
    let profile: String

    init?(_ line: String, _ input: String, _ profile: String) {
        guard line.hasPrefix("shortcut ") else { return nil }
        name = String(line.dropFirst(9)).trimmingCharacters(in: .whitespacesAndNewlines)
        self.input = input
        self.profile = profile
    }

    func link() throws -> URL {
        guard !name.isEmpty else { throw Failure("ショートカットの名前を入力してください") }
        guard input.utf8.count <= 4096 else { throw Failure("ショートカットに渡せる入力は 4 KB までです") }
        var parts = URLComponents()
        parts.scheme = "shortcuts"
        parts.host = "x-callback-url"
        parts.path = "/run-shortcut"
        var items = [URLQueryItem(name: "name", value: name)]
        if !input.isEmpty { items += [URLQueryItem(name: "input", value: "text"), URLQueryItem(name: "text", value: input)] }
        for end in ["success", "cancel", "error"] { items.append(URLQueryItem(name: "x-" + end, value: "malakt-mahoz-result://shortcut/\(id)/\(end)")) }
        parts.queryItems = items
        parts.percentEncodedQuery = parts.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
        guard let link = parts.url else { throw Failure("ショートカットを開けませんでした") }
        return link
    }

    func result(_ url: URL) -> Result<String, Error>? {
        guard url.scheme == "malakt-mahoz-result", url.host == "shortcut", let parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return nil }
        switch parts.path {
        case "/\(id)/success": return .success(parts.queryItems?.first { $0.name == "result" }?.value ?? "")
        case "/\(id)/cancel": return .failure(Failure("キャンセルしました"))
        case "/\(id)/error": return .failure(Failure(parts.queryItems?.first { $0.name == "errorMessage" }?.value ?? "ショートカットを実行できませんでした"))
        default: return nil
        }
    }
}

@MainActor final class ShortcutSession {
    private var pending: (ShortcutCommand, CheckedContinuation<String, Error>)?

    func run(_ command: ShortcutCommand) async throws -> String {
        guard pending == nil else { throw Failure("ほかのショートカットを実行しています") }
        let link = try command.link()
        return try await withCheckedThrowingContinuation { waiting in
            pending = (command, waiting)
            UIApplication.shared.open(link) { [weak self] ok in
                if !ok { self?.finish(command.id, .failure(Failure("ショートカットを開けませんでした"))) }
            }
        }
    }

    @discardableResult
    func receive(_ url: URL, profile: String, locked: Bool) -> Bool {
        guard let command = pending?.0, let result = command.result(url) else { return false }
        finish(command.id, command.profile == profile && !locked ? result : .failure(CancellationError()))
        return true
    }

    func stop() {
        if let command = pending?.0 { finish(command.id, .failure(Failure("待つのをやめました"))) }
    }

    private func finish(_ id: String, _ result: Result<String, Error>) {
        guard let (command, waiting) = pending, command.id == id else { return }
        pending = nil
        waiting.resume(with: result)
    }
}

@MainActor class Pane: ObservableObject, Identifiable {
    nonisolated let id = UUID().uuidString
    let focus = Focus()
    @Published fileprivate(set) var busy = false

    var icon: String { "terminal" }
    var title: String { "" }
    var working: Bool { busy }
    func more() -> Pane { Console() }
}

@MainActor final class Console: Pane {
    enum Kind { case prompt, plain, fault }
    struct Part {
        let kind: Kind
        let text: String
    }

    let task: String
    private let name: String
    @Published var input = ""
    @Published var given = ""
    @Published private(set) var past: [String] = []
    @Published private(set) var parts: [Part] = []
    @Published private(set) var waiting = false
    @Published private(set) var program: LocalProgram?
    private(set) var wiped = 0
    private(set) var asking = ""
    private var mark = 0
    var columns: () -> Int = { 0 }

    init(_ task: String = "", _ title: String = "") {
        self.task = task
        name = title
        super.init()
    }

    override var title: String { name }

    var unused: Bool { task.isEmpty && parts.isEmpty && !busy && input.isEmpty }
    var output: String { parts.map { ($0.kind == .prompt ? "$ " : "") + plainText($0.text) }.joined(separator: "\n") }
    var latest: String { parts.suffix(from: parts.lastIndex { $0.kind == .prompt } ?? 0).map { ($0.kind == .prompt ? "$ " : "") + plainText($0.text) }.joined(separator: "\n") }

    private func show(_ text: String) {
        wiped += 1
        parts.removeSubrange(min(mark, parts.count)...)
        if !text.isEmpty { parts.append(Part(kind: .plain, text: text)) }
    }

    func stop(_ m: Mobile) {
        if asking.isEmpty { m.shortcutSession.stop() } else { m.github.stop(asking) }
    }

    func wipe() {
        mark = 0
        wiped += 1
        parts = []
    }

    func fill(_ text: String) {
        input = text
        focus.request()
    }

    func run(_ m: Mobile, _ command: String, approved: Bool = false) {
        let line = command.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !busy, !m.locked, !line.isEmpty else { return }
        let target = m.profile
        let shortcut = ShortcutCommand(line, given, target)
        if let shortcut, !approved {
            m.layers.confirm("ショートカットを実行", shortcut.name, "今回だけ実行", danger: false) { [weak self] in self?.run(m, line, approved: true) }
            return
        }
        if input.trimmingCharacters(in: .whitespacesAndNewlines) == line { input = "" }
        if past.last != line { past.append(line) }
        if line == "clear" { return wipe() }
        var request = native("console", ["line": line, "input": given])
        let local = line.hasPrefix("tui ") ? LocalProgram() : nil
        let initial = given
        program = local
        let github = local == nil && (line.hasPrefix("gh ") || line.contains(" | gh "))
        parts.append(Part(kind: .prompt, text: line))
        mark = parts.count
        given = ""
        busy = true
        waiting = shortcut != nil || github
        asking = github ? UUID().uuidString : ""
        Task {
            var seen = ""
            let follower = github ? m.github.follow(asking) { [weak self] text in
                if text != seen { self?.show(text) }
                seen = text
            } : nil
            defer {
                follower?.cancel()
                if github { m.github.leave() }
                program = nil
                busy = false
                waiting = false
                asking = ""
            }
            do {
                if github { request = request.with(["values": try m.github.values().merging(["id": asking, "columns": String(columns())]) { _, next in next }]) }
                var text = ""
                if let local {
                    text = try await local.execute(m, target, String(line.dropFirst(4)), initial)
                    guard m.profile == target, !m.locked else { return }
                } else if let shortcut { text = try await m.shortcutSession.run(shortcut) } else {
                    let reply = try await m.send(request, target)
                    follower?.cancel()
                    text = reply.text("output")
                    if github { show("") }
                    if m.profile == target, !m.locked {
                        if reply.flag("changed") { try await m.load() }
                        if !reply.text("created").isEmpty { m.arrange(reply.text("created"), comment: false) }
                        for link in reply.strings("links") { m.browse(link) }
                    }
                }
                if m.profile == target, !text.isEmpty { parts.append(Part(kind: .plain, text: text)) }
            } catch is CancellationError {
            } catch {
                if m.profile == target { parts.append(Part(kind: .fault, text: error.localizedDescription)) }
            }
        }
    }
}

@MainActor final class Terminal: ObservableObject {
    @Published private(set) var panes: [Pane] = [Console()]
    @Published var index = 0
    @Published var split = false

    var pane: Pane { panes[index] }

    func add(_ pane: Pane) {
        panes.append(pane)
        index = panes.count - 1
    }

    func open(_ task: String, _ title: String) {
        let made = Console(task, title)
        if panes.count == 1, let only = pane as? Console, only.unused { panes = [made] } else { add(made) }
    }

    func show(_ m: Mobile, _ pc: String, _ terminal: Int, _ name: String) {
        let kept = panes.firstIndex { pane in (pane as? Far).map { $0.pc == pc && $0.terminal == terminal } ?? false }
        if let kept { index = kept } else { add(Far(m, pc, terminal, name: name)) }
    }

    func hand(_ line: String, _ text: String) {
        if !(pane is Console) {
            if let kept = panes.firstIndex(where: { $0 is Console }) { index = kept } else { add(Console()) }
        }
        guard let console = pane as? Console else { return }
        console.given = text
        console.fill(line)
    }

    func stopPrograms() {
        for case let pane as Console in panes { pane.program?.stopped = true }
    }

    func close(_ at: Int) {
        guard panes.count > 1, panes.indices.contains(at) else { return }
        (panes[at] as? Console)?.program?.stopped = true
        panes.remove(at: at)
        if index > at || index == panes.count { index -= 1 }
        if panes.count == 1 { split = false }
    }

    func act(_ name: String) {
        switch name {
        case "ターミナルを追加": add(pane.more())
        case "前のターミナル": index = (index + panes.count - 1) % panes.count
        case "次のターミナル": index = (index + 1) % panes.count
        case "ターミナルを分割": if panes.count > 1 { split.toggle() }
        case "ターミナルを閉じる": close(index)
        default: return
        }
        pane.focus.request()
    }
}

struct TerminalPage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window

    var body: some View { Consoles(m: m, window: window, terminal: window.terminal) }
}

private struct Consoles: View {
    @ObservedObject var m: Mobile
    let window: Window
    @ObservedObject var terminal: Terminal
    @Environment(\.look) private var look

    private var shown: [Int] { terminal.split ? Array(terminal.panes.indices) : [terminal.index] }

    var body: some View {
        let _ = look
        VStack(spacing: 6) {
            bar
            ForEach(shown, id: \.self) { index in
                inside(terminal.panes[index])
                    .id(terminal.panes[index].id)
                    .pane(tint: paperColor, line: terminal.split && index == terminal.index ? C.primary : nil, inset: false)
                    .environment(\.colorScheme, .dark)
                    .simultaneousGesture(TapGesture().onEnded { terminal.index = index })
            }
        }
        .padding(.horizontal, 6).padding(.bottom, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .loadsPcs(m)
        .preference(key: Ground.self, value: Ground.busy)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal-page")
    }

    @ViewBuilder private func inside(_ pane: Pane) -> some View {
        if let far = pane as? Far { FarView(m: m, pane: far) { m.layers.menu($0, choices(far), .free) } }
        else if let console = pane as? Console { ConsoleView(m: m, pane: console) }
    }

    private func add(_ rect: CGRect) {
        if m.remote.pcs.isEmpty { terminal.add(Console()) } else { m.layers.popup(rect) { _ in Places(m: m, terminal: terminal) } }
    }

    private var bar: some View {
        HStack(spacing: s(1)) {
            Side {
                HStack(spacing: s(1)) {
                    ForEach(Array(terminal.panes.enumerated()), id: \.element.id) { index, pane in PaneTab(terminal: terminal, pane: pane, index: index) }
                    Btn(icon: "plus", fill: .ghost, size: .xs, tip: "ペインを追加", tag: "pane-add", place: add).frame(height: u(26))
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            if terminal.panes.count > 1 {
                Btn(icon: "rows-2", fill: .ghost, size: .xs, tip: "分割", tag: "pane-split", on: terminal.split) { terminal.split.toggle() }
            }
            Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: "操作", tag: "terminal-menu", place: { m.layers.menu($0, choices(terminal.pane), .topRight) })
        }
        .padding(.horizontal, Capped.buttons)
        .frame(height: 38)
        .pane(19, thick: .menu, inset: false)
    }

    private func choices(_ pane: Pane) -> [Choice] {
        if let far = pane as? Far { return choices(far) }
        return (pane as? Console).map { choices($0) } ?? []
    }

    private func choices(_ pane: Far) -> [Choice] {
        guard pane.terminal != nil else { return [] }
        var made = [Choice("貼り付け", "clipboard-paste") { pane.paste(m.clipboard()) }]
        if !pane.blank {
            made.append(Choice("画面をコピー", "copy") { m.copy(pane.sheet.text(), "コピーしました") })
            made.append(quoting { pane.sheet.text() })
        }
        return made + [Choice.line, Choice("ターミナルを終了", "power", danger: true) {
            m.layers.confirm("ターミナルを終了", "PC の「\(pane.title)」を終了します。動いているコマンドも止まります。", "終了する") { pane.end() }
        }]
    }

    private func quoting(_ text: @escaping () -> String) -> Choice {
        Choice("チャットに引用", "text-quote", menu: m.shell.rows("bots").map { bot in Choice(bot.text("name"), "", face: bot) { quote(text(), bot.selfID) } })
    }

    private func choices(_ pane: Console) -> [Choice] {
        let bots = m.shell.rows("bots")
        let key = { (bot: Record) in m.talks["\(window.key).\(bot.selfID)"]?.draft ?? Talk.draftKey(bot.selfID, "") }
        let drafts = bots.filter { !m.drafts[key($0)].isEmpty }
        var made = [
            Choice("コマンド", "terminal", menu: ["help", "tasks", "spaces", "people", "files", "usage", "tools"].map { line in Choice(line, "") { pane.run(m, line) } }),
        ]
        made.append(Choice("ショートカット", "zap") { pane.fill("shortcut ") })
        made.append(Choice("GitHub", "github") { pane.fill("gh ") })
        made += m.commands { pane.fill($0) }
        if !drafts.isEmpty {
            made.append(Choice("下書きを入力に渡す", "file-input", menu: drafts.map { bot in
                Choice(bot.text("name"), "", face: bot) { pane.given = m.drafts[key(bot)] }
            }))
        }
        made += [Choice.line, Choice("完了チケット", "ticket-check") { m.ticket() }]
        if m.remote.pcs.isEmpty { made.append(Choice("PC を追加", "monitor") { m.addPc() }) }
        guard !pane.parts.isEmpty else { return made }
        return made + [
            Choice.line,
            quoting { pane.latest },
            Choice("出力をコピー", "copy") { m.copy(pane.output, "コピーしました") },
            Choice("画面を消す", "eraser") { pane.wipe() },
        ]
    }

    private func quote(_ text: String, _ bot: String) {
        m.quote(bot, "引用（ターミナル）\n```\n\(text)\n```")
    }
}

extension Mobile {
    func commands(_ fill: @escaping (String) -> Void) -> [Choice] {
        let jobs = base.obj("jobs")
        var made: [Choice] = []
        if !jobs.text("shell").isEmpty { made.append(Choice("AI のコマンド", "sparkles") { fill(jobs.text("shell")) }) }
        if !jobs.text("usage").isEmpty { made.append(Choice("使用量のコマンド", "gauge") { fill(jobs.text("usage")) }) }
        made.append(Choice("対話実行", "terminal") { [self] in programs("対話実行") { fill("tui \($0.selfID) ") } })
        made.append(Choice("外部コマンド", "package") { [self] in programs("外部コマンド") { fill("run \($0.selfID) ") } })
        return made
    }
}

private struct Places: View {
    @ObservedObject var m: Mobile
    let terminal: Terminal

    var body: some View {
        Popover(width: u(260)) {
            PlaceLine(icon: "smartphone", text: "この端末", tag: "pane-here") { _ in
                m.layers.closeMenus()
                terminal.add(Console())
            }
            ForEach(m.remote.pcs, id: \.selfID) { row in PcPlaces(m: m, terminal: terminal, pc: row.selfID, name: row.text("name")) }
        }
    }
}

private struct PcPlaces: View {
    @ObservedObject var m: Mobile
    let terminal: Terminal
    let pc: String
    let name: String
    @StateObject private var link: PcLink
    @Environment(\.look) private var look

    init(m: Mobile, terminal: Terminal, pc: String, name: String) {
        self.m = m
        self.terminal = terminal
        self.pc = pc
        self.name = name
        _link = StateObject(wrappedValue: PcLink(m, pc))
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            Rule().padding(.vertical, s(1)).bleed(s(1))
            HStack(spacing: s(2)) {
                Quiet(name, lines: 1).wide()
                if !link.ready { PcState(link: link) }
            }
            .padding(.horizontal, s(2)).padding(.vertical, s(1))
            if !link.error.isEmpty && link.state != "open" { Quiet(link.error).padding(.horizontal, s(2)).padding(.bottom, s(1)) }
            if link.ready { places }
        }
        .task { await link.follow() }
    }

    @ViewBuilder private var places: some View {
        PlaceLine(icon: "plus", text: "新しいターミナル", tag: "pc-new", more: link.shells.count > 1) { rect in
            if link.shells.count < 2 { return add("") }
            m.layers.menu(rect, link.shells.map { shell in Choice(shell.text("name"), "", shell.selfID == link.shell) { add(shell.selfID) } })
        }
        ForEach(link.terminals ?? [], id: \.selfID) { row in
            PlaceLine(icon: row.flag("bot") ? "sparkles" : "terminal", text: row.text("name"), tag: "pc-terminal:\(row.selfID)") { _ in
                m.layers.closeMenus()
                terminal.show(m, pc, row.int("id"), row.text("name"))
            }
        }
    }

    private func add(_ shell: String) {
        m.layers.closeMenus()
        terminal.add(Far(m, pc, shell: shell))
    }
}

private struct PlaceLine: View {
    let icon: String
    let text: String
    let tag: String
    var more = false
    let run: (CGRect) -> Void
    @Environment(\.look) private var look

    init(icon: String, text: String, tag: String, more: Bool = false, run: @escaping (CGRect) -> Void) {
        self.icon = icon
        self.text = text
        self.tag = tag
        self.more = more
        self.run = run
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(2.5)) {
            Icon(icon, size: rem(1), tint: C.popoverText)
            Txt(text, color: C.popoverText, lines: 1).wide()
            if more { Icon("chevron-right", size: rem(0.75), tint: C.mutedText) }
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: s(9))
        .press(tag, label: text, active: C.accent, corner: Round.md, at: run)
    }
}

private struct PaneTab: View {
    @ObservedObject var terminal: Terminal
    @ObservedObject var pane: Pane
    let index: Int

    var body: some View {
        let on = index == terminal.index
        let many = terminal.panes.count > 1
        let lit = many && on
        let name = pane.title.isEmpty ? "ペイン \(index + 1)" : pane.title
        HStack(spacing: s(1)) {
            if pane.working { Spinner(s(3.5)) } else { Icon(pane.icon, size: s(3.5), tint: on ? C.foreground : C.mutedText) }
            Limit(max: u(160)) { Txt(name, size: Size.XS, color: on ? C.foreground : C.mutedText, lines: 1) }.padding(.horizontal, s(1))
            if many { RemoveX("\(name) を閉じる", tag: "pane-close:\(index)") { terminal.close(index) } }
        }
        .padding(.leading, many ? s(2) : s(1)).padding(.trailing, s(1))
        .frame(height: 30)
        .press("pane:\(index)", label: name, base: lit ? C.accent : .clear, active: C.pressed, corner: 15, on: on) { terminal.index = index }
    }
}

private struct ConsoleView: View {
    @ObservedObject var m: Mobile
    @ObservedObject var pane: Console

    var body: some View {
        if let program = pane.program { ProgramView(m: m, pane: program) }
        else { console }
    }

    private var console: some View {
        VStack(spacing: 0) {
            Paper(pane: pane, count: pane.parts.count, wiped: pane.wiped, size: rem(shellSize)).frame(maxWidth: .infinity, maxHeight: .infinity)
            if !pane.given.isEmpty {
                HStack(spacing: s(1)) {
                    Icon("file-input", size: rem(0.875), tint: dimColor)
                    Txt(pane.given, size: Size.XS, color: dimColor, lines: 1).frame(maxWidth: .infinity, alignment: .leading)
                    Btn(icon: "x", fill: .ghost, size: .xs, tip: "入力を外す", tag: "drop-input", tint: dimColor) { pane.given = "" }
                }
                .padding(.horizontal, u(12))
            }
            HStack(spacing: s(2)) {
                Txt("$", size: shellSize, color: pane.busy ? dimColor : promptColor, mono: true).accessibilityHidden(true)
                Entry(
                    pane.input, tip: "コマンド", tag: "terminal-input", mono: true, focus: pane.focus, kind: .asciiCapable, action: .send, bare: true,
                    size: shellSize, color: inkColor, done: { pane.run(m, pane.input) }
                ) { pane.input = $0 }
                HStack(spacing: 0) {
                    if !pane.past.isEmpty {
                        Btn(icon: "history", fill: .ghost, size: .s, tip: "前に入力したコマンド", tag: "terminal-history", tint: dimColor, place: { rect in
                            m.layers.menu(rect, pane.past.reversed().map { line in Choice(line, "") { pane.fill(line) } })
                        })
                    }
                    if pane.waiting {
                        Btn(icon: "square", fill: .ghost, size: .s, tip: "止める", tag: "terminal-stop", tint: inkColor) { pane.stop(m) }
                    } else {
                        Btn(icon: "corner-down-left", fill: .ghost, size: .s, tip: "実行", tag: "terminal-run", enabled: !pane.busy && !pane.input.isEmpty, tint: inkColor) {
                            pane.run(m, pane.input)
                        }
                    }
                }
            }
            .padding(.leading, u(12)).padding(.trailing, s(1))
            .frame(minHeight: u(36))
        }
    }
}

private struct Paper: UIViewRepresentable {
    let pane: Console
    let count: Int
    let wiped: Int
    let size: CGFloat

    @MainActor final class Keeper: NSObject, UIGestureRecognizerDelegate {
        var shown = 0
        var wiped = 0
        var size: CGFloat = 0
        var focus: Focus?

        @objc func tapped() { focus?.request() }

        func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
    }

    func makeCoordinator() -> Keeper { Keeper() }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.isSelectable = true
        view.alwaysBounceVertical = true
        view.indicatorStyle = .white
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: s(2), left: u(12), bottom: 0, right: u(12))
        view.textContainer.lineFragmentPadding = 0
        view.layoutManager.allowsNonContiguousLayout = true
        view.accessibilityIdentifier = "terminal-output"
        view.accessibilityLabel = "出力"
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Keeper.tapped))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        view.addGestureRecognizer(tap)
        pane.columns = { [weak view] in
            guard let view else { return 0 }
            let glyph = ("0" as NSString).size(withAttributes: [.font: Look.face(rem(shellSize), mono: true)]).width
            return Int((view.bounds.width - u(24)) / glyph)
        }
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        let keeper = context.coordinator
        keeper.focus = pane.focus
        if keeper.wiped != wiped || keeper.size != size || keeper.shown > count {
            view.attributedText = NSAttributedString(string: "")
            keeper.wiped = wiped
            keeper.size = size
            keeper.shown = 0
        }
        guard keeper.shown < count else { return }
        for part in pane.parts[keeper.shown..<count] {
            let made = NSMutableAttributedString()
            if view.textStorage.length > 0 { made.append(printed("\n", UIColor(inkColor), shellSize)) }
            if part.kind == .prompt { made.append(printed("$ ", UIColor(promptColor), shellSize)) }
            made.append(printed(part.text, UIColor(part.kind == .fault ? faultColor : inkColor), shellSize))
            view.textStorage.append(made)
        }
        keeper.shown = count
        DispatchQueue.main.async { view.scrollRangeToVisible(NSRange(location: view.textStorage.length, length: 0)) }
    }
}

extension Mobile {
    func programRows() async throws -> [Record] { try await send(native("program", ["command": "list", "name": "", "path": ""])).rows("items") }

    func programs(_ pick: ((Record) -> Void)? = nil) { programs(pick == nil ? "外部コマンド" : "ACP エージェント", pick) }

    func programs(_ title: String, _ pick: ((Record) -> Void)?) {
        layers.dialog(title) { layer in Programs(m: self, layer: layer, pick: pick) }
    }

    func ticket() {
        layers.dialog("完了チケット") { layer in Ticket(m: self, layer: layer, profile: self.profile) }
    }
}

private struct Programs: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let pick: ((Record) -> Void)?
    @State private var rows: [Record]?
    @State private var name = ""
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            if let rows {
                if rows.isEmpty { Quiet("外部コマンドはありません", size: Size.SM) }
                VStack(spacing: s(0.5)) {
                    ForEach(rows, id: \.selfID) { row in line(row) }
                }
            }
            HStack(spacing: s(2)) {
                Entry(name, hint: "名前", tag: "program-name", mono: true, kind: .asciiCapable) { name = $0 }
                Btn("Wasm を追加", "package-plus", tag: "program-add", enabled: !name.isEmpty, busy: busy) {
                    Picker.files(m, [UTType(filenameExtension: "wasm") ?? .data]) { urls in
                        if let url = urls.first { install(url) }
                    }
                }
            }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
        }
        .task { await work { rows = try await m.programRows() } }
    }

    private func line(_ row: Record) -> some View {
        HStack(spacing: s(1)) {
            HStack(spacing: s(2)) {
                Icon("package", size: rem(0.875), tint: C.mutedText)
                Txt(row.selfID, mono: true, lines: 1)
                Spacer(minLength: 0)
            }
            .padding(s(2))
            .press("program:\(row.selfID)", label: row.selfID, enabled: pick != nil, corner: Round.md) {
                pick?(row)
                m.layers.close(layer)
            }
            Btn(icon: "trash", fill: .ghost, size: .s, tip: "\(row.selfID) を削除", tag: "program-remove:\(row.selfID)") {
                m.layers.confirm("外部コマンドを削除", "「\(row.selfID)」を削除します。元に戻せません。", "削除する") {
                    Task { await work { rows = try await change("remove", row.selfID, row.text("hash")) } }
                }
            }
        }
    }

    private func change(_ command: String, _ name: String, _ path: String) async throws -> [Record] {
        try await m.send(native("program", ["command": command, "name": name, "path": path])).rows("items")
    }

    private func install(_ url: URL) {
        Task {
            await work {
                rows = try await m.staged(url) { file in try await change("install", name, file.path) }
                name = ""
            }
        }
    }

    private func work(_ block: @MainActor () async throws -> Void) async {
        guard !busy else { return }
        busy = true
        fault = ""
        defer { busy = false }
        do { try await block() } catch is CancellationError {} catch { fault = error.localizedDescription }
    }
}

private struct Ticket: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let profile: String
    @State private var secret = ""
    @State private var stamp = ""
    @State private var title = ""
    @State private var scope = ""
    @State private var report = ""
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            if stamp.isEmpty {
                Entry(secret, hint: "チケット", tag: "ticket-secret", secret: true, enabled: !busy, action: .go, done: submit) { secret = $0 }
            } else {
                VStack(alignment: .leading, spacing: s(0.5)) {
                    Txt(title)
                    if !scope.isEmpty { Quiet(scope) }
                }
                Entry(report, hint: "完了報告", tag: "ticket-report", enabled: !busy, lines: 4) { report = $0 }
            }
            if !fault.isEmpty { Txt(fault, color: C.danger).accessibilityIdentifier("fault") }
            Foot {
                if stamp.isEmpty {
                    Btn("対象を確認", fill: .primary, tag: "ticket-check", enabled: !secret.isEmpty, busy: busy) { submit() }
                } else {
                    Btn("チケットを変更", fill: .ghost, tag: "ticket-change", enabled: !busy) {
                        stamp = ""
                        secret = ""
                        report = ""
                    }
                    Btn("完了を報告", fill: .primary, tag: "ticket-send", enabled: !report.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, busy: busy) { submit() }
                }
            }
        }
        .onChange(of: m.locked) { if $0 { m.layers.close(layer) } }
        .onChange(of: m.profile) { if $0 != profile { m.layers.close(layer) } }
    }

    private func submit() {
        guard !busy, !m.locked, m.profile == profile, !secret.isEmpty else { return }
        let last = !stamp.isEmpty
        let request = last ? native("ticket", ["secret": secret, "expected": stamp, "body": report]) : native("ticket", ["secret": secret])
        busy = true
        fault = ""
        Task {
            defer { busy = false }
            do {
                let reply = try await m.send(request, profile)
                guard !m.locked, m.profile == profile else { return }
                if last {
                    m.layers.close(layer)
                    m.say("完了を報告しました")
                    try await m.load()
                } else {
                    title = reply.text("title")
                    scope = reply.text("scope")
                    stamp = reply.text("stamp")
                }
            } catch {
                stamp = ""
                fault = error.localizedDescription
            }
        }
    }
}

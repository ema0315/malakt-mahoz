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

@MainActor class Pane: ObservableObject, Identifiable {
    nonisolated let id = UUID().uuidString
    let focus = Focus()
    @Published fileprivate(set) var busy = false

    var icon: String { "terminal" }
    var title: String { "" }
    var working: Bool { busy }
    var operable: Bool { false }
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
    @Published private(set) var past: [String] = []
    @Published private(set) var parts: [Part] = []
    @Published private(set) var waiting = false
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
    override var operable: Bool { !parts.isEmpty }

    var unused: Bool { task.isEmpty && parts.isEmpty && !busy && input.isEmpty }
    var output: String { parts.map { ($0.kind == .prompt ? "$ " : "") + plainText($0.text) }.joined(separator: "\n") }
    private func show(_ text: String) {
        wiped += 1
        parts.removeSubrange(min(mark, parts.count)...)
        if !text.isEmpty { parts.append(Part(kind: .plain, text: text)) }
    }

    func stop(_ m: Mobile) { m.github.stop(asking) }

    func wipe() {
        mark = 0
        wiped += 1
        parts = []
    }

    func fill(_ text: String) {
        input = text
        focus.request()
    }

    func run(_ m: Mobile, _ command: String) {
        let line = command.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !busy, !m.locked, !line.isEmpty else { return }
        let target = m.profile
        if input.trimmingCharacters(in: .whitespacesAndNewlines) == line { input = "" }
        if past.last != line { past.append(line) }
        if line == "clear" { return wipe() }
        var request = native("console", ["line": line])
        let github = line.hasPrefix("gh ") || line.contains(" | gh ")
        parts.append(Part(kind: .prompt, text: line))
        mark = parts.count
        busy = true
        waiting = github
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
                busy = false
                waiting = false
                asking = ""
            }
            do {
                if github { request = request.with(["values": try m.github.values().merging(["id": asking, "columns": String(columns())]) { _, next in next }]) }
                let reply = try await m.send(request, target)
                follower?.cancel()
                let text = reply.text("output")
                if github { show("") }
                if m.profile == target, !m.locked {
                    if reply.flag("changed") { try await m.load() }
                    if !reply.text("created").isEmpty { m.arrange(reply.text("created"), comment: false) }
                    for link in reply.strings("links") { m.browse(link) }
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

    func close(_ at: Int) {
        guard panes.count > 1, panes.indices.contains(at) else { return }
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
            Operations(pane: terminal.pane) { m.layers.menu($0, choices(terminal.pane), .topRight) }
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
        }
        return made + [Choice.line, Choice("ターミナルを終了", "power", danger: true) {
            m.layers.confirm("ターミナルを終了", "PC の「\(pane.title)」を終了します。動いているコマンドも止まります。", "終了する") { pane.end() }
        }]
    }

    private func choices(_ pane: Console) -> [Choice] {
        guard !pane.parts.isEmpty else { return [] }
        return [
            Choice("出力をコピー", "copy") { m.copy(pane.output, "コピーしました") },
            Choice("画面を消す", "eraser") { pane.wipe() },
        ]
    }
}

private struct Operations: View {
    @ObservedObject var pane: Pane
    let open: (CGRect) -> Void

    var body: some View {
        if pane.operable { Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: "操作", tag: "terminal-menu", place: open) }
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
        VStack(spacing: 0) {
            Paper(pane: pane, count: pane.parts.count, wiped: pane.wiped, size: rem(shellSize)).frame(maxWidth: .infinity, maxHeight: .infinity)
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

    func programs(_ pick: @escaping (Record) -> Void) {
        layers.dialog("ACP エージェント") { layer in Programs(m: self, layer: layer, pick: pick) }
    }
}

private struct Programs: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    let pick: (Record) -> Void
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
            .press("program:\(row.selfID)", label: row.selfID, corner: Round.md) {
                pick(row)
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

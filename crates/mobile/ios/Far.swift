import Combine
import SwiftUI
import UIKit
import UniformTypeIdentifiers

private var barColor: Color { Look.solid ? hex("1b1e25") : Color.white.opacity(0.06) }
private var keyColor: Color { Look.solid ? hex("2c303a") : Color.white.opacity(0.12) }
private var pasteColor: Color { Look.solid ? hex("2c303a") : hex("383a3e") }
private let keyDown = hex("414654")
private let typedColor = hex("2c303a")
private let paperTone = 0x0f1115
private let inkTone = 0xd4d7dd
private let bottomLine = -1

struct Piece {
    let x: Int
    let width: Int
    let text: String
    let ink: Int
    let paper: Int
    let style: Int

    init?(_ row: Any) {
        guard let row = row as? [Any], row.count > 5, let text = row[2] as? String else { return nil }
        func number(_ at: Int) -> Int { (row[at] as? NSNumber)?.intValue ?? 0 }
        self.text = text
        x = number(0)
        width = number(1)
        ink = number(3)
        paper = number(4)
        style = number(5)
    }
}

struct Pointer {
    let x: Int
    let y: Int
    let shape: String
}

struct GridSpot: Comparable {
    let line: Int
    let col: Int

    static func < (a: GridSpot, b: GridSpot) -> Bool { (a.line, a.col) < (b.line, b.col) }
}

struct GridRange: Equatable {
    var from: GridSpot
    var to: GridSpot
}

@MainActor final class Sheet {
    var keep: ClosedRange<Int>?
    var broke: () -> Void = {}
    private(set) var cols = 0
    private(set) var rows = 0
    private(set) var back = 0
    private(set) var history = 0
    private(set) var lost = 0
    private(set) var cursor: Pointer?
    private(set) var inputAt: Pointer?
    private var width = 0
    var cursorWidth: Int {
        if width == 1 || width == 2 { return width }
        guard let at = cursor, let piece = line(first + at.y)?.first(where: { $0.x == at.x }) else { return 1 }
        return piece.width == 2 && !piece.text.utf8.allSatisfy { $0 < 128 } ? 2 : 1
    }
    private var lines: [[Piece]] = []
    private var passed: [Int: [Piece]] = [:]
    var drawn: () -> Void = {}

    var empty: Bool { lines.isEmpty }
    var first: Int { lost + history - back }
    var place: Int { back == 0 ? bottomLine : first }

    func wipe() {
        broke()
        lines = []
        passed = [:]
        cursor = nil
        inputAt = nil
        width = 0
        back = 0
        history = 0
        lost = 0
        drawn()
    }

    func take(_ news: Record) {
        let end = lost + history
        for (y, line) in lines.enumerated() where first + y < end || keep?.contains(first + y) == true { passed[first + y] = line }
        let wide = news.int("cols")
        if news.int("lost") + news.int("history") < end || wide != cols {
            passed = [:]
            if cols != 0 { broke() }
        } else if news.int("back") == 0 {
            passed = passed.filter { keep?.contains($0.key) == true }
        }
        cols = wide
        rows = news.int("rows")
        back = news.int("back")
        history = news.int("history")
        lost = news.int("lost")
        cursor = (news["cursor"] as? [Any]).flatMap { at in
            guard at.count > 2, let x = at[0] as? NSNumber, let y = at[1] as? NSNumber else { return nil }
            return Pointer(x: x.intValue, y: y.intValue, shape: at[2] as? String ?? "")
        }
        width = news.int("cursorWidth")
        if let pos = news["inputAt"] as? [NSNumber], pos.count == 2 {
            inputAt = Pointer(x: pos[0].intValue, y: pos[1].intValue, shape: "")
        } else { inputAt = cursor }
        var next = (0..<rows + news.int("more")).map { lines.indices.contains($0) ? lines[$0] : [] }
        for line in news["lines"] as? [Any] ?? [] {
            guard let line = line as? [Any], line.count > 1, let y = (line[0] as? NSNumber)?.intValue, next.indices.contains(y) else { continue }
            next[y] = (line[1] as? [Any] ?? []).compactMap(Piece.init)
        }
        lines = next
        drawn()
    }

    private func ask(_ what: String, _ low: Int, _ high: Int, _ entries: [String: Any?]) -> Record? {
        let sent = (low...max(low, high)).map { at in (line(at) ?? []).map { [$0.x, $0.width, $0.text, $0.style] as [Any] } }
        return try? Rust.call("", json(entries).with(["select": what, "lines": sent]))
    }

    private func range(_ reply: Record?, _ low: Int) -> GridRange? {
        guard let from = reply?["from"] as? [NSNumber], let to = reply?["to"] as? [NSNumber], from.count == 2, to.count == 2 else { return nil }
        return GridRange(from: GridSpot(line: low + from[0].intValue, col: from[1].intValue), to: GridSpot(line: low + to[0].intValue, col: to[1].intValue))
    }

    func word(_ at: GridSpot) -> GridRange? {
        let low = max(0, at.line - 50)
        return range(ask("word", low, at.line + 50, ["at": [at.line - low, at.col]]), low)
    }

    func all() -> GridRange? { range(ask("all", first, first + rows - 1, [:]), first) }

    func text(_ mark: GridRange) -> String {
        let low = mark.from.line
        return ask("text", low, mark.to.line, ["from": [0, mark.from.col], "to": [mark.to.line - low, mark.to.col]])?.text("text") ?? ""
    }

    func line(_ at: Int) -> [Piece]? {
        let y = at - first
        return lines.indices.contains(y) ? lines[y] : passed[at]
    }

    private func words(_ line: [Piece]) -> String {
        var made = ""
        var x = 0
        for piece in line {
            made += String(repeating: " ", count: max(0, piece.x - x)) + piece.text
            x = piece.x + piece.width
        }
        return trimmed(made)
    }

    private func trimmed(_ text: String) -> String { String(text.reversed().drop { $0.isWhitespace }.reversed()) }

    func text() -> String { trimmed(lines.prefix(rows).map(words).joined(separator: "\n")) }
}

@MainActor class GridPane: Pane {
    struct Extent: Equatable {
        let cols: Int
        let rows: Int
    }

    let sheet = Sheet()
    @Published var ctrl = false
    @Published var grid: Extent?
    @Published var mark: GridRange? {
        didSet {
            sheet.keep = mark.map { $0.from.line...$0.to.line }
            marked()
        }
    }
    @Published var barAt: CGFloat?
    var marked: () -> Void = {}
    var bottom: () -> Void = {}
    var settled: () -> Void = {}
    var typed: () -> Void = {}
    var events: [Record] = []

    override init(_ id: String = UUID().uuidString) {
        super.init(id)
        sheet.broke = { [weak self] in self?.unmark() }
    }

    func unmark() { if mark != nil { mark = nil } }

    func push(_ what: String, _ entries: [String: Any?] = [:]) {
        events.append(json(entries).with(["do": what]))
    }

    func type(_ text: String) {
        guard !text.isEmpty else { return }
        unmark()
        bottom()
        if ctrl, let keys = Self.keys(text) {
            for key in keys { press(key) }
            return
        }
        push("type", ["text": text])
    }

    func press(_ key: String) {
        unmark()
        bottom()
        push("press", ["keys": [ctrl && !key.contains("ctrl+") ? "ctrl+\(key)" : key]])
    }

    static func keys(_ text: String) -> [String]? {
        let vowels: [UInt32: UInt32] = [0x3042: 97, 0x3044: 105, 0x3046: 117, 0x3048: 101, 0x304A: 111, 0x3000: 32]
        let codes = text.unicodeScalars.map { (0xFF01...0xFF5E).contains($0.value) ? $0.value - 0xFEE0 : vowels[$0.value] ?? $0.value }
        guard codes.allSatisfy({ (32...126).contains($0) }) else { return nil }
        return codes.map { $0 == 32 ? "space" : String(Character(UnicodeScalar(UInt8($0)))).lowercased() }
    }

    func paste(_ text: String) {
        guard !text.isEmpty else { return }
        unmark()
        bottom()
        push("paste", ["text": text])
    }

    func click(_ col: Int, _ row: Int) { push("click", ["col": col, "row": row]) }

    func scroll(_ line: Int) { push("scroll", ["line": line < 0 ? nil : line]) }

    func fit() { if let grid { push("fit", ["cols": grid.cols, "rows": grid.rows]) } }

}

@MainActor final class Far: GridPane {
    private unowned let m: Mobile
    let pc: String
    let link: PcLink
    let shell: String
    @Published private(set) var terminal: Int?
    @Published private(set) var gone = false
    @Published private(set) var fault = ""
    @Published private(set) var blank = true
    @Published private var called: String
    private var known: Bool
    private var opening = false
    private var ear: AnyCancellable?

    init(_ m: Mobile, _ pc: String, _ terminal: Int? = nil, name: String = "", shell: String = "", id: String = UUID().uuidString) {
        self.m = m
        self.pc = pc
        self.shell = shell
        link = PcLink(m, pc)
        known = terminal != nil
        called = name
        super.init(id)
        self.terminal = terminal
        ear = link.objectWillChange.sink { [weak self] in self?.objectWillChange.send() }
        link.heard = { [weak self] in self?.check() }
    }

    override var icon: String { "monitor" }
    var covered: Bool {
        if link.state == "open" { return terminal == nil }
        return link.state == "refused" || blank
    }

    override var working: Bool { !gone && fault.isEmpty && (link.state != "refused" && link.state != "open" || terminal == nil) }
    override var title: String { row?.text("name") ?? (called.isEmpty ? m.remote.name(pc) : called) }
    override var operable: Bool { terminal != nil }
    override var lasts: Bool { terminal != nil }
    override func more() -> Pane { Far(m, pc, shell: shell) }

    private var row: Record? { terminal.flatMap { id in link.terminals?.first { $0.int("id") == id } } }
    var exited: Bool { row?.flag("exited") ?? false }

    private func fitted() async -> Extent? {
        for await size in $grid.values { if let size { return size } }
        return nil
    }

    func follow() async {
        let id = terminal
        await link.follow(id, begin: { [self] in
            guard let size = await fitted(), let id, !Task.isCancelled else { return }
            m.remote.show(self, id, size)
        }, draw: { [self] news in
            sheet.take(news)
            if blank != sheet.empty { blank = sheet.empty }
        })
        if let id { m.remote.hide(self, id) }
    }

    private func check() {
        guard let rows = link.terminals else { return }
        guard let id = terminal else {
            if !gone && fault.isEmpty { open() }
            return
        }
        if let here = rows.first(where: { $0.int("id") == id }) {
            known = true
            if called != here.text("name") { called = here.text("name") }
        } else if known { drop() }
    }

    private func drop() {
        terminal = nil
        gone = true
        sheet.wipe()
        blank = true
    }

    func open() {
        guard !opening, link.ready else { return }
        opening = true
        fault = ""
        gone = false
        Task {
            defer { opening = false }
            do {
                guard let size = await fitted() else { return }
                let made = try await link.ask("open", ["shell": shell.isEmpty ? nil : shell, "cols": size.cols, "rows": size.rows])
                known = false
                terminal = made.int("terminal")
            } catch { fault = error.localizedDescription }
        }
    }

    override func push(_ what: String, _ entries: [String: Any?] = [:]) {
        guard let terminal else { return }
        if what == "type" || what == "press" {
            m.layers.closeMenus()
            typed()
        }
        m.remote.push(pc, what, entries.merging(["terminal": terminal]) { _, next in next })
    }

    func restart() { push("restart") }

    func end() { push("end") }

    func finish() async throws {
        guard let id = terminal else { return }
        let way = PcLink(m, pc)
        let holding = Task { await way.follow() }
        defer { holding.cancel() }
        for _ in 0..<100 where !way.ready && way.state != "refused" { try await Task.sleep(nanoseconds: 200_000_000) }
        guard way.ready else { throw Failure(way.error.isEmpty ? tr("PC に接続できませんでした") : way.error) }
        if way.terminals?.contains(where: { $0.int("id") == id }) == true { _ = try await way.ask("end", ["terminal": id]) }
    }
}

final class PcTyping: UITextView, UITextViewDelegate {
    static let filler = "\u{200B}"
    weak var pane: GridPane?
    var moved: () -> Void = {}

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        backgroundColor = .clear
        isScrollEnabled = false
        clipsToBounds = false
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        textContainer.lineBreakMode = .byClipping
        autocapitalizationType = .none
        autocorrectionType = .no
        spellCheckingType = .no
        smartDashesType = .no
        smartQuotesType = .no
        smartInsertDeleteType = .no
        keyboardAppearance = .dark
        accessibilityIdentifier = "pc-input"
        text = PcTyping.filler
    }

    required init?(coder: NSCoder) { nil }

    var composing: Bool { markedTextRange != nil }

    private func flush() {
        guard let all = text, all != PcTyping.filler else { return }
        let said = all.replacingOccurrences(of: PcTyping.filler, with: "")
        if composing {
            guard pane?.ctrl == true, GridPane.keys(said) != nil else { return }
            super.unmarkText()
        }
        text = PcTyping.filler
        moved()
        if !all.contains(PcTyping.filler) { pane?.press("backspace") }
        if !said.isEmpty { pane?.type(said) }
    }

    func finish() {
        if composing { super.unmarkText() }
        flush()
    }

    private func later() {
        moved()
        DispatchQueue.main.async { [weak self] in self?.flush() }
    }

    func textViewDidChange(_ view: UITextView) { later() }

    func textViewDidChangeSelection(_ view: UITextView) {
        if !composing, text == PcTyping.filler, selectedRange.location == 0 { selectedRange = NSRange(location: 1, length: 0) }
    }

    override var hasText: Bool { true }

    override func insertText(_ text: String) {
        if composing {
            super.insertText(text)
            return later()
        }
        flush()
        if text == "\n" { pane?.press("enter") } else { pane?.type(text) }
    }

    override func deleteBackward() {
        if composing {
            super.deleteBackward()
            return later()
        }
        flush()
        pane?.press("backspace")
    }

    override func setMarkedText(_ text: String?, selectedRange: NSRange) {
        super.setMarkedText(text, selectedRange: selectedRange)
        later()
    }

    override func unmarkText() {
        super.unmarkText()
        later()
    }

    override func paste(_ sender: Any?) { pane?.paste(UIPasteboard.general.string ?? "") }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool { action == #selector(paste(_:)) || action == #selector(struck(_:)) }

    override func caretRect(for position: UITextPosition) -> CGRect { .zero }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { false }

    override func becomeFirstResponder() -> Bool {
        defer { moved() }
        return super.becomeFirstResponder()
    }

    override func resignFirstResponder() -> Bool {
        defer { moved() }
        return super.resignFirstResponder()
    }

    private static let commands = every()

    private static func every() -> [UIKeyCommand] {
        let held: [(UIKeyModifierFlags, String)] = [(.control, "ctrl+"), (.alternate, "alt+"), (.shift, "shift+")]
        func made(_ input: String, _ name: String, _ flags: UIKeyModifierFlags) -> UIKeyCommand {
            let word = held.filter { flags.contains($0.0) }.map { $0.1 }.joined() + name
            let command = UIKeyCommand(title: "", action: #selector(PcTyping.struck(_:)), input: input, modifierFlags: flags, propertyList: word)
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
        let moves: [(String, String)] = [
            (UIKeyCommand.inputEscape, "escape"), (UIKeyCommand.inputUpArrow, "up"), (UIKeyCommand.inputDownArrow, "down"),
            (UIKeyCommand.inputLeftArrow, "left"), (UIKeyCommand.inputRightArrow, "right"), (UIKeyCommand.inputHome, "home"), (UIKeyCommand.inputEnd, "end"),
            (UIKeyCommand.inputPageUp, "pageup"), (UIKeyCommand.inputPageDown, "pagedown"), (UIKeyCommand.f1, "f1"), (UIKeyCommand.f2, "f2"),
            (UIKeyCommand.f3, "f3"), (UIKeyCommand.f4, "f4"), (UIKeyCommand.f5, "f5"), (UIKeyCommand.f6, "f6"), (UIKeyCommand.f7, "f7"),
            (UIKeyCommand.f8, "f8"), (UIKeyCommand.f9, "f9"), (UIKeyCommand.f10, "f10"), (UIKeyCommand.f11, "f11"), (UIKeyCommand.f12, "f12"),
        ]
        let flags: [UIKeyModifierFlags] = [[], .shift, .control, .alternate, [.control, .shift], [.alternate, .shift], [.control, .alternate]]
        var all: [UIKeyCommand] = []
        for (input, name) in moves { for flag in flags { all.append(made(input, name, flag)) } }
        for flag in [UIKeyModifierFlags.shift, .control, .alternate] { all.append(made("\r", "enter", flag)) }
        for flag in [UIKeyModifierFlags.control, .alternate] { all.append(made("\u{8}", "backspace", flag)) }
        for letter in "abcdefghijklmnopqrstuvwxyz0123456789[]\\/-.".map({ String($0) }) {
            all.append(made(letter, letter, .control))
            all.append(made(letter, letter, .alternate))
        }
        return all + [made("\t", "tab", []), made("\t", "tab", .shift), made(" ", "space", .control)]
    }

    override var keyCommands: [UIKeyCommand]? { composing ? nil : PcTyping.commands }

    @objc private func struck(_ command: UIKeyCommand) { if let word = command.propertyList as? String { pane?.press(word) } }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !composing, presses.contains(where: { $0.key?.keyCode == .keyboardDeleteForward }) { pane?.press("delete") } else { super.pressesBegan(presses, with: event) }
    }
}

enum TerminalZoom {
    static let key = "terminal-zoom"
    static var kept: CGFloat {
        let value = UserDefaults.standard.double(forKey: key)
        return value > 0 ? CGFloat(value) : 1
    }

    static func keep(_ value: CGFloat) { UserDefaults.standard.set(Double(value), forKey: key) }
}

final class PcGrid: UIView, UIScrollViewDelegate, UIGestureRecognizerDelegate, UIEditMenuInteractionDelegate {
    private let pane: GridPane
    private let typing = PcTyping()
    private let page = UIScrollView()
    private var font = UIFont.monospacedSystemFont(ofSize: 13, weight: .regular)
    private var cell: CGFloat = 1
    private var high: CGFloat = 1
    private var plain = UIFont.monospacedSystemFont(ofSize: 13, weight: .regular)
    private var still = CGSize(width: 1, height: 1)
    private var zoom = TerminalZoom.kept
    private var pinching: (zoom: CGFloat, col: CGFloat, line: CGFloat)?
    private var pinchedAt = 0.0
    private var rise: CGFloat = 0
    private var pad: CGFloat = 0
    private var following = true
    private var panned = false
    private var sunk = false
    private var asked = bottomLine
    private var gone = 0
    private var last = CGPoint.zero
    private var tappedAt = 0.0
    private var inks: [Int: CGColor] = [:]
    private let grab = UIPanGestureRecognizer()
    private var held: Bool?
    private var shift = CGSize.zero
    var menu: (CGRect) -> Void = { _ in }
    private lazy var asking = UIEditMenuInteraction(delegate: self)
    private(set) var offering = false

    init(_ pane: GridPane) {
        self.pane = pane
        super.init(frame: .zero)
        isOpaque = false
        contentMode = .redraw
        backgroundColor = .clear
        page.delegate = self
        page.backgroundColor = .clear
        page.contentInsetAdjustmentBehavior = .never
        page.keepWhole()
        page.isDirectionalLockEnabled = true
        page.indicatorStyle = .white
        page.scrollsToTop = false
        page.keyboardDismissMode = .interactive
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        page.addGestureRecognizer(tap)
        let again = UITapGestureRecognizer(target: self, action: #selector(doubled))
        again.numberOfTapsRequired = 2
        again.cancelsTouchesInView = false
        again.delegate = self
        page.addGestureRecognizer(again)
        page.addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(longPressed)))
        grab.addTarget(self, action: #selector(dragged))
        grab.delegate = self
        page.addGestureRecognizer(grab)
        page.panGestureRecognizer.require(toFail: grab)
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(pinched))
        pinch.delegate = self
        page.addGestureRecognizer(pinch)
        addSubview(page)
        typing.pane = pane
        typing.textColor = UIColor(inkColor)
        typing.moved = { [weak self] in
            self?.place()
            self?.setNeedsDisplay()
        }
        typing.addInteraction(asking)
        addSubview(typing)
        pane.typed = { [weak self] in self?.asking.dismissMenu() }
        isAccessibilityElement = true
        accessibilityIdentifier = "pc-screen"
        accessibilityLabel = tr("PC の画面")
        pane.sheet.drawn = { [weak self] in self?.renew() }
        pane.bottom = { [weak self] in self?.follow() }
        pane.marked = { [weak self] in
            self?.place()
            self?.setNeedsDisplay()
        }
        pane.settled = { [weak typing] in typing?.finish() }
        pane.focus.view = typing
    }

    required init?(coder: NSCoder) { nil }

    override var accessibilityValue: String? {
        get { pane.sheet.text() }
        set {}
    }

    override func accessibilityActivate() -> Bool { typing.becomeFirstResponder() }

    private var sheet: Sheet { pane.sheet }
    private var tall: CGFloat { bounds.height - pad }
    private var wide: CGFloat { bounds.width - 2 * pad }
    private var spare: CGFloat { CGFloat(sheet.rows) * high - tall }
    private var lowest: CGFloat { zoom < 1 ? max(spare, -CGFloat(sheet.rows) * high) : max(0, spare) }
    private var farthest: CGFloat { max(0, CGFloat(sheet.history) * high + lowest) }
    private var widest: CGFloat { max(0, CGFloat(sheet.cols) * cell - wide) }

    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        gesture !== grab && other !== grab && !(other is UILongPressGestureRecognizer)
    }

    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        gesture === grab && other is UIPanGestureRecognizer
    }

    func click(_ at: CGPoint) {
        let col = Int(floor((at.x + page.contentOffset.x - pad) / cell))
        let row = Int(floor((at.y + page.contentOffset.y - pad / 2) / high)) - sheet.history
        guard (0..<sheet.cols).contains(col), (0..<sheet.rows).contains(row) else { return }
        pane.click(col, row)
    }

    override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard gesture === grab else { return super.gestureRecognizerShouldBegin(gesture) }
        let moved = grab.translation(in: self)
        let now = grab.location(in: self)
        return handle(near: CGPoint(x: now.x - moved.x, y: now.y - moved.y)) != nil
    }

    private func spot(at point: CGPoint) -> GridSpot {
        let line = max(0, Int(floor((point.y - pad / 2 + page.contentOffset.y) / high)))
        let col = Int(floor((point.x - pad + page.contentOffset.x) / cell))
        return GridSpot(line: sheet.lost + line, col: min(max(col, 0), max(sheet.cols - 1, 0)))
    }

    private func corner(_ at: GridSpot) -> CGPoint {
        CGPoint(x: pad + CGFloat(at.col) * cell - page.contentOffset.x, y: pad / 2 + CGFloat(at.line - sheet.lost) * high - page.contentOffset.y)
    }

    func middle(_ at: GridSpot) -> CGPoint {
        let from = corner(at)
        return CGPoint(x: from.x + cell / 2, y: from.y + high / 2)
    }

    private func handle(near point: CGPoint) -> Bool? {
        guard let mark = pane.mark else { return nil }
        let start = corner(mark.from)
        let end = corner(mark.to)
        let first = hypot(point.x - start.x, point.y - (start.y - 6))
        let second = hypot(point.x - (end.x + cell), point.y - (end.y + high + 6))
        guard min(first, second) < 28 else { return nil }
        return first <= second
    }

    func choose(at point: CGPoint) {
        if let mark = pane.sheet.word(spot(at: point)) {
            asking.dismissMenu()
            pane.mark = mark
        } else {
            pane.unmark()
            offerPaste(at: point)
        }
    }

    private var pinchedNow: Bool { pinching != nil || CACurrentMediaTime() - pinchedAt < 0.3 }

    @objc private func pinched(_ gesture: UIPinchGestureRecognizer) {
        let at = gesture.location(in: self)
        switch gesture.state {
        case .began:
            pinchBegan(at)
        case .changed:
            if gesture.numberOfTouches > 1 { stretch(gesture.scale, at) }
        default:
            pinchEnded()
        }
    }

    var letters: CGFloat { cell }

    func pinchBegan(_ at: CGPoint) {
        page.isScrollEnabled = false
        following = false
        pinching = (zoom, (at.x + page.contentOffset.x - pad) / cell, (at.y + page.contentOffset.y - pad / 2) / high)
    }

    func pinchEnded() {
        guard pinching != nil else { return }
        pinching = nil
        pinchedAt = CACurrentMediaTime()
        page.isScrollEnabled = true
        TerminalZoom.keep(zoom)
        panned = widest > 0
        following = page.contentOffset.y >= farthest - 0.5
        sunk = following
        renew()
    }

    func stretch(_ scale: CGFloat, _ at: CGPoint) {
        guard let from = pinching else { return }
        let whole = sheet.cols > 0 ? wide / (CGFloat(sheet.cols) * still.width) : 1
        zoom = min(max(from.zoom * scale, min(0.5, whole, from.zoom)), max(3, from.zoom))
        resize()
        page.contentSize = CGSize(width: bounds.width + widest, height: bounds.height + farthest)
        page.contentOffset = CGPoint(
            x: min(max(from.col * cell + pad - at.x, 0), widest),
            y: min(max(from.line * high + pad / 2 - at.y, 0), farthest)
        )
        request()
        place()
        setNeedsDisplay()
    }

    private func offerPaste(at point: CGPoint) {
        _ = typing.becomeFirstResponder()
        asking.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: typing.convert(point, from: self)))
    }

    private func atCursor(_ point: CGPoint) -> Bool {
        guard let from = sheet.inputAt.map(spot) else { return false }
        return abs(point.x - from.x - cell / 2) <= TOUCH / 2 && abs(point.y - from.y - high / 2) <= TOUCH / 2
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, willPresentMenuFor configuration: UIEditMenuConfiguration, animator: any UIEditMenuInteractionAnimating) {
        offering = true
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, willDismissMenuFor configuration: UIEditMenuConfiguration, animator: any UIEditMenuInteractionAnimating) {
        offering = false
    }

    @objc private func tapped(_ gesture: UITapGestureRecognizer) {
        guard !pinchedNow else { return }
        let now = CACurrentMediaTime()
        let point = gesture.location(in: self)
        var again = false
        if let mark = pane.mark {
            let at = spot(at: point)
            if at < mark.from || mark.to < at { pane.unmark() }
        } else if now - tappedAt > 0.35 {
            again = typing.isFirstResponder && atCursor(point)
            click(point)
        }
        tappedAt = now
        _ = typing.becomeFirstResponder()
        if again { offerPaste(at: point) }
    }

    @objc private func doubled(_ gesture: UITapGestureRecognizer) {
        if !pinchedNow { choose(at: gesture.location(in: self)) }
    }

    @objc private func dragged(_ gesture: UIPanGestureRecognizer) {
        let now = gesture.location(in: self)
        switch gesture.state {
        case .began:
            let moved = gesture.translation(in: self)
            let began = CGPoint(x: now.x - moved.x, y: now.y - moved.y)
            guard let mark = pane.mark, let start = handle(near: began) else { return }
            held = start
            let from = middle(start ? mark.from : mark.to)
            shift = CGSize(width: from.x - began.x, height: from.y - began.y)
        case .changed:
            guard let start = held, let mark = pane.mark else { return }
            let next = spot(at: CGPoint(x: now.x + shift.width, y: now.y + shift.height))
            let still = start ? mark.to : mark.from
            held = next == still ? start : next < still
            pane.mark = GridRange(from: min(next, still), to: max(next, still))
        default:
            held = nil
            place()
        }
    }

    @objc private func longPressed(_ gesture: UILongPressGestureRecognizer) {
        guard gesture.state == .began, pinching == nil, handle(near: gesture.location(in: self)) == nil else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        menu(CGRect(origin: gesture.location(in: nil), size: .zero))
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil, pane.focus.wanted else { return }
        pane.focus.wanted = false
        DispatchQueue.main.async { [weak self] in _ = self?.typing.becomeFirstResponder() }
    }

    func dress(_ next: UIFont, _ side: CGFloat) {
        guard plain != next || pad != side else { return }
        plain = next
        pad = side
        font = plain
        still = CGSize(width: max(1, long("0")), height: max(1, ceil(plain.ascender - plain.descender)))
        resize()
        setNeedsLayout()
    }

    private func resize() {
        font = plain.withSize(plain.pointSize * zoom)
        cell = max(1, long("0"))
        high = max(1, ceil(font.ascender - font.descender))
        rise = font.ascender
        typing.font = font
        #if NAVIGATION_TEST
        if ProcessInfo.processInfo.environment["MALAKT_FINGER_TERMINAL"] != nil { accessibilityLabel = "zoom \(Int((zoom * 100).rounded()))" }
        #endif
    }

    private func long(_ text: String) -> CGFloat { CGFloat(CTLineGetTypographicBounds(row(text), nil, nil, nil)) }

    private func row(_ text: String) -> CTLine {
        CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [
            .font: font, NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
        ]))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        page.frame = bounds
        if bounds.width > 2 * pad, bounds.height > pad {
            let next = GridPane.Extent(cols: max(2, Int(wide / still.width)), rows: max(1, Int(tall / still.height)))
            DispatchQueue.main.async { [pane] in if pane.grid != next { pane.grid = next } }
        }
        renew()
    }

    private func renew() {
        let moved = CGFloat(sheet.lost - gone) * high
        gone = sheet.lost
        asked = sheet.place
        page.contentSize = CGSize(width: bounds.width + widest, height: bounds.height + farthest)
        if !following, moved > 0 { page.contentOffset.y = max(0, page.contentOffset.y - moved) }
        if following, pinching == nil { settle() } else {
            put(page.contentOffset.x, page.contentOffset.y)
            following = page.contentOffset.y >= farthest - 0.5
            request()
        }
        place()
        setNeedsDisplay()
    }

    private func put(_ x: CGFloat, _ y: CGFloat) {
        let next = CGPoint(x: min(max(x, 0), widest), y: min(max(y, 0), farthest))
        if next != page.contentOffset, !page.isDragging, !page.isDecelerating { page.contentOffset = next }
    }

    private func settle() {
        let over = max(0, spare)
        let seen = spare < 0 ? lowest : sunk ? over : sheet.inputAt.map { min(max(CGFloat($0.y + 1) * high - tall, 0), over) } ?? over
        let x = CGFloat(sheet.inputAt?.x ?? 0) * cell
        let left = min(max(page.contentOffset.x, min(widest, max(0, x + 2 * cell - wide))), min(widest, x))
        put(panned ? page.contentOffset.x : left, CGFloat(sheet.history) * high + seen)
        request()
    }

    private func follow() {
        if page.isDecelerating { page.setContentOffset(page.contentOffset, animated: false) }
        following = true
        panned = false
        sunk = false
        asked = bottomLine
        settle()
        place()
        setNeedsDisplay()
    }

    func scrollViewDidScroll(_ view: UIScrollView) {
        if page.isDragging || page.isDecelerating { wander(last) }
        last = page.contentOffset
        place()
        setNeedsDisplay()
    }

    func scrollViewDidEndDragging(_ view: UIScrollView, willDecelerate: Bool) { if !willDecelerate { rest() } }

    func scrollViewDidEndDecelerating(_ view: UIScrollView) { rest() }

    private func rest() { DispatchQueue.main.async { [weak self] in self?.renew() } }

    private func wander(_ before: CGPoint) {
        let now = page.contentOffset
        if now.x != before.x { panned = true }
        if now.y != before.y {
            following = now.y >= farthest - 0.5
            sunk = following
        }
        request()
    }

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        guard direction == .up || direction == .down else { return false }
        let before = page.contentOffset
        put(before.x, before.y + (direction == .up ? tall : -tall))
        wander(before)
        return true
    }

    private func request() {
        let top = min(max(page.contentOffset.y, 0), farthest)
        let back = min(max(Int(ceil((CGFloat(sheet.history) * high - top) / high - 0.01)), 0), sheet.history)
        let line = back == 0 ? bottomLine : sheet.lost + sheet.history - back
        guard line != asked else { return }
        asked = line
        pane.scroll(line)
    }

    private func spot(_ at: Pointer) -> CGPoint {
        CGPoint(
            x: pad + CGFloat(at.x) * cell - page.contentOffset.x,
            y: pad / 2 + CGFloat(sheet.history - sheet.back + at.y) * high - page.contentOffset.y
        )
    }

    private func place() {
        let at = sheet.inputAt.map(spot) ?? CGPoint(x: pad, y: bounds.height - high)
        let width = typing.composing ? ceil(long(typing.text ?? "")) + 2 : cell
        let next = CGRect(x: min(at.x, max(pad, bounds.width - pad - width)), y: at.y, width: width, height: high)
        if typing.frame != next { typing.frame = next }
        typing.backgroundColor = typing.composing ? UIColor(typedColor) : .clear
        placeBar()
    }

    private func placeBar() {
        var next: CGFloat?
        if let mark = pane.mark, held == nil {
            let bar: CGFloat = 52
            let above = corner(mark.from).y - bar - 14
            let below = corner(mark.to).y + high + 20
            next = min(max(above >= 0 ? above : below, 0), max(0, bounds.height - bar))
        }
        DispatchQueue.main.async { [pane] in if pane.barAt != next { pane.barAt = next } }
    }

    private func shade(_ rgb: Int) -> CGColor {
        if let kept = inks[rgb] { return kept }
        let made = CGColor(red: CGFloat(rgb >> 16 & 255) / 255, green: CGFloat(rgb >> 8 & 255) / 255, blue: CGFloat(rgb & 255) / 255, alpha: 1)
        inks[rgb] = made
        return made
    }

    override func draw(_ rect: CGRect) {
        guard let pen = UIGraphicsGetCurrentContext() else { return }
        guard tall > 0 else { return }
        let first = Int(floor(page.contentOffset.y / high))
        for at in first...(first + Int(ceil(tall / high))) {
            let y = pad / 2 + CGFloat(at) * high - page.contentOffset.y
            for piece in sheet.line(sheet.lost + at) ?? [] { draw(piece, y, pen) }
        }
        if let at = sheet.cursor, !typing.composing { draw(at, spot(at), pen) }
        if let mark = pane.mark { draw(mark, pen) }
    }

    private func draw(_ mark: GridRange, _ pen: CGContext) {
        pen.setFillColor(UIColor.systemBlue.withAlphaComponent(0.35).cgColor)
        for line in mark.from.line...mark.to.line {
            let from = line == mark.from.line ? mark.from.col : 0
            let to = line == mark.to.line ? mark.to.col + 1 : sheet.cols
            pen.fill(CGRect(origin: corner(GridSpot(line: line, col: from)), size: CGSize(width: CGFloat(to - from) * cell, height: high)))
        }
        pen.setFillColor(UIColor.systemBlue.cgColor)
        let start = corner(mark.from)
        let end = corner(GridSpot(line: mark.to.line, col: mark.to.col + 1))
        pen.fill(CGRect(x: start.x - 1, y: start.y, width: 2, height: high))
        pen.fillEllipse(in: CGRect(x: start.x - 6, y: start.y - 12, width: 12, height: 12))
        pen.fill(CGRect(x: end.x - 1, y: end.y, width: 2, height: high))
        pen.fillEllipse(in: CGRect(x: end.x - 6, y: end.y + high, width: 12, height: 12))
    }

    private func draw(_ piece: Piece, _ y: CGFloat, _ pen: CGContext) {
        let area = CGRect(x: pad + CGFloat(piece.x) * cell - page.contentOffset.x, y: y, width: CGFloat(piece.width) * cell, height: high)
        guard area.maxX > 0, area.minX < bounds.width else { return }
        if piece.paper != paperTone {
            pen.setFillColor(shade(piece.paper))
            pen.fill(area)
        }
        write(piece, area.origin, piece.ink, pen)
        let thick = max(1, high / 16)
        if piece.style & 4 != 0 { pen.fill(CGRect(x: area.minX, y: y + rise + 1.5 * thick, width: area.width, height: thick)) }
        if piece.style & 8 != 0 { pen.fill(CGRect(x: area.minX, y: y + high * 0.55, width: area.width, height: thick)) }
    }

    private func write(_ piece: Piece, _ at: CGPoint, _ color: Int, _ pen: CGContext) {
        let line = row(piece.text)
        pen.setFillColor(shade(color))
        let shifts: [CGFloat] = piece.style & 1 != 0 ? [0, font.pointSize / 28] : [0]
        for shift in shifts {
            pen.textMatrix = CGAffineTransform(a: 1, b: 0, c: piece.style & 2 != 0 ? 0.2 : 0, d: -1, tx: 0, ty: 0)
            pen.textPosition = CGPoint(x: at.x + shift, y: at.y + rise)
            CTLineDraw(line, pen)
        }
    }

    private func draw(_ at: Pointer, _ spot: CGPoint, _ pen: CGContext) {
        let under = sheet.line(sheet.first + at.y)?.first { at.x >= $0.x && at.x < $0.x + $0.width }
        let area = CGRect(origin: spot, size: CGSize(width: CGFloat(sheet.cursorWidth) * cell, height: high))
        pen.setFillColor(shade(inkTone))
        guard typing.isFirstResponder else {
            let thick = max(1, high / 16)
            pen.setStrokeColor(shade(inkTone))
            return pen.stroke(area.insetBy(dx: thick / 2, dy: thick / 2), width: thick)
        }
        switch at.shape {
        case "beam": pen.fill(CGRect(x: area.minX, y: area.minY, width: max(2, cell / 6), height: high))
        case "underline": pen.fill(CGRect(x: area.minX, y: area.maxY - max(2, high / 10), width: area.width, height: max(2, high / 10)))
        default:
            pen.fill(area)
            guard let under else { return }
            pen.saveGState()
            pen.clip(to: area)
            write(under, CGPoint(x: pad + CGFloat(under.x) * cell - page.contentOffset.x, y: area.minY), paperTone, pen)
            pen.restoreGState()
        }
    }
}

private struct PcGridView: UIViewRepresentable {
    let pane: GridPane
    let font: UIFont
    let side: CGFloat
    let menu: (CGRect) -> Void

    func makeUIView(context: Context) -> PcGrid { PcGrid(pane) }

    func updateUIView(_ view: PcGrid, context: Context) {
        view.menu = menu
        view.dress(font, side)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: PcGrid, context: Context) -> CGSize? { proposal.replacingUnspecifiedDimensions() }
}

private final class PasteHolder: UIView {
    var run: (String) -> Void = { _ in }
    private(set) var control: UIPasteControl?
    private var fill: UIColor?

    override init(frame: CGRect) {
        super.init(frame: frame)
        pasteConfiguration = UIPasteConfiguration(acceptableTypeIdentifiers: [UTType.plainText.identifier, UTType.url.identifier])
    }

    required init?(coder: NSCoder) { nil }

    func dress(_ tag: String, _ words: Bool, _ next: UIColor) {
        guard fill != next else { return }
        fill = next
        control?.removeFromSuperview()
        let look = UIPasteControl.Configuration()
        look.displayMode = words ? .iconAndLabel : .iconOnly
        look.cornerStyle = .fixed
        look.cornerRadius = Round.md
        look.baseBackgroundColor = next
        look.baseForegroundColor = UIColor(inkColor)
        let made = UIPasteControl(configuration: look)
        made.target = self
        made.accessibilityIdentifier = tag
        addSubview(made)
        control = made
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        control?.frame = bounds
    }

    override func canPaste(_ itemProviders: [NSItemProvider]) -> Bool {
        itemProviders.contains { $0.canLoadObject(ofClass: NSString.self) || $0.canLoadObject(ofClass: NSURL.self) }
    }

    override func paste(itemProviders: [NSItemProvider]) {
        let done: @Sendable (NSItemProviderReading?, Error?) -> Void = { [weak self] said, _ in
            guard let text = (said as? String) ?? (said as? URL)?.absoluteString else { return }
            DispatchQueue.main.async { self?.run(text) }
        }
        if let words = itemProviders.first(where: { $0.canLoadObject(ofClass: NSString.self) }) {
            _ = words.loadObject(ofClass: NSString.self, completionHandler: done)
        } else if let link = itemProviders.first(where: { $0.canLoadObject(ofClass: NSURL.self) }) {
            _ = link.loadObject(ofClass: NSURL.self, completionHandler: done)
        }
    }
}

private struct SystemPaste: UIViewRepresentable {
    let tag: String
    let words: Bool
    let run: (String) -> Void
    @Environment(\.look) private var look

    func makeUIView(context: Context) -> PasteHolder { PasteHolder() }

    func updateUIView(_ view: PasteHolder, context: Context) {
        view.run = run
        let _ = look
        view.dress(tag, words, UIColor(pasteColor))
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: PasteHolder, context: Context) -> CGSize? {
        if words { return uiView.control?.intrinsicContentSize }
        return CGSize(width: proposal.width ?? TOUCH, height: proposal.height ?? TOUCH)
    }
}

private struct NightKey: View {
    private let label: String
    private let icon: String
    private let tag: String
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ label: String, _ icon: String = "", tag: String, run: @escaping () -> Void) {
        self.label = label
        self.icon = icon
        self.tag = tag
        self.run = run
    }

    var body: some View {
        let _ = look
        HStack(spacing: s(1.5)) {
            if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: inkColor) }
            Txt(label, color: inkColor, lines: 1, leading: 1.25)
        }
        .padding(.horizontal, s(2.5))
        .frame(minHeight: s(7))
        .press(tag, label: label, base: keyColor, active: keyDown, corner: Round.md, run: run)
    }
}

struct FarView: View {
    @ObservedObject var m: Mobile
    @ObservedObject var pane: Far
    let menu: (CGRect) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: 0) {
            PcGridView(pane: pane, font: Look.face(rem(shellSize), mono: true), side: u(12), menu: menu)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .opacity(pane.covered ? 0 : 1)
                .overlay { FarWaiting(m: m, pane: pane) }
                .overlay(alignment: .top) { picked }
                .clipped()
            if pane.exited { exited } else { FarKeys(m: m, pane: pane) }
        }
        .task(id: pane.terminal) { await pane.follow() }
        .task(id: pane.grid) {
            try? await Task.sleep(nanoseconds: 120_000_000)
            if !Task.isCancelled { pane.fit() }
        }
    }

    @ViewBuilder private var picked: some View {
        if let at = pane.barAt, let mark = pane.mark {
            HStack(spacing: s(1)) {
                Btn(tr("コピー"), "copy", fill: .ghost, size: .s, tag: "pick:copy") {
                    m.copy(pane.sheet.text(mark), tr("コピーしました"))
                    pane.unmark()
                }
                Btn(tr("すべて選択"), "", fill: .ghost, size: .s, tag: "pick:all") { pane.mark = pane.sheet.all() }
                SystemPaste(tag: "pick:paste", words: true) { pane.paste($0) }.fixedSize()
            }
            .padding(s(1))
            .pane(Round.lg, thick: .menu, inset: false)
            .environment(\.colorScheme, .dark)
            .offset(y: at)
        }
    }

    private var exited: some View {
        HStack(spacing: s(2)) {
            Txt(tr("終了しました"), color: dimColor, lines: 1).wide()
            NightKey(tr("再起動"), "rotate-cw", tag: "pc-restart") { pane.restart() }
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(1.5))
        .background(barColor)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc-exited")
    }
}

private struct FarWaiting: View {
    @ObservedObject var m: Mobile
    @ObservedObject var pane: Far

    private var joined: Bool { pane.link.state == "open" }

    var body: some View {
        if joined && !pane.covered { EmptyView() }
        else if pane.covered { whole } else { again }
    }

    private var again: some View {
        HStack(spacing: s(1)) {
            Spinner(rem(0.75), dimColor)
            Txt(tr("接続待ち"), size: Size.XS, color: dimColor, lines: 1)
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .pane(Round.md, tint: nightColor.opacity(Look.solid ? 1 : 0.85), line: Color.white.opacity(0.08), inset: false)
        .padding(s(2))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("pc-waiting")
    }

    private var whole: some View {
        VStack(spacing: s(3)) { told }
            .padding(s(5))
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pc-waiting")
    }

    @ViewBuilder private var told: some View {
        let link = pane.link
        let name = m.remote.name(pane.pc)
        if link.state == "refused" { said("link-2-off", tr("{name} に登録されていません", ["name": name])) }
        else if !joined {
            Spinner(rem(1.25), dimColor)
            Txt(tr("{name} に接続しています", ["name": name]), color: inkColor, align: .center)
            if !link.error.isEmpty { Txt(link.error, size: Size.XS, color: dimColor, align: .center) }
        } else if pane.gone {
            said("terminal", tr("終了しました"))
            NightKey(tr("新しいターミナル"), "plus", tag: "pc-new") { pane.open() }
        } else if !pane.fault.isEmpty {
            said("circle-alert", pane.fault)
            NightKey(tr("再試行"), "refresh-cw", tag: "pc-retry") { pane.open() }
        } else { Spinner(rem(1.25), dimColor) }
    }

    @ViewBuilder private func said(_ icon: String, _ text: String) -> some View {
        Icon(icon, size: rem(1.75), tint: dimColor)
        Txt(text, color: inkColor, align: .center)
    }
}

private struct FarKeys: View {
    @ObservedObject var m: Mobile
    @ObservedObject var pane: GridPane
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(1)) {
            cap("escape", "Esc") { pane.press("escape") }
            cap("tab", "Tab") { pane.press("tab") }
            cap("ctrl", "Ctrl", on: pane.ctrl) { pane.ctrl.toggle() }
            cap("up", tr("上"), "arrow-up", repeats: true) { pane.press("up") }
            cap("down", tr("下"), "arrow-down", repeats: true) { pane.press("down") }
            cap("left", tr("左"), "arrow-left", repeats: true) { pane.press("left") }
            cap("right", tr("右"), "arrow-right", repeats: true) { pane.press("right") }
            cap("break", "^C") { pane.press("ctrl+c") }
            SystemPaste(tag: "key:paste", words: false) { text in
                pane.settled()
                pane.paste(text)
            }
            .frame(maxWidth: .infinity)
            .frame(height: TOUCH)
        }
        .padding(s(1.5))
        .snug()
        .background(barColor)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pc-keys")
        .onAppear { m.layers.keys(shown: true) }
        .onDisappear { m.layers.keys(shown: false) }
    }

    private func cap(_ tag: String, _ tip: String, _ icon: String = "", on: Bool = false, repeats: Bool = false, run: @escaping () -> Void) -> some View {
        let color = on ? C.primaryText : inkColor
        return ZStack { if icon.isEmpty { Txt(tip, size: Size.XS, color: color, lines: 1) } else { Icon(icon, size: grip(rem(0.875)), tint: color) } }
            .frame(maxWidth: .infinity)
            .frame(height: TOUCH)
            .key("key:\(tag)", label: tip, base: on ? C.primaryFill : keyColor, active: keyDown, repeats: repeats) {
                pane.settled()
                run()
            }
    }
}

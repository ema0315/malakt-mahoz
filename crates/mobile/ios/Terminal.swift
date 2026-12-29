import Combine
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
        var made: [NSAttributedString.Key: Any] = [.font: Look.face(letters(size), bold: bold, mono: true), .foregroundColor: ink ?? base, .paragraphStyle: row]
        if let back { made[.backgroundColor] = back }
        if under { made[.underlineStyle] = NSUnderlineStyle.single.rawValue }
        return made
    }
}

func printed(_ text: String, _ color: UIColor, _ size: CGFloat = Size.XS) -> NSAttributedString {
    let whole = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n") as NSString
    let row = NSMutableParagraphStyle()
    row.lineBreakMode = .byCharWrapping
    row.minimumLineHeight = letters(size) * 1.54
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
    nonisolated let id: String
    let focus = Focus()
    @Published fileprivate(set) var busy = false
    fileprivate var led = false
    fileprivate var starter = false

    init(_ id: String = UUID().uuidString) { self.id = id }

    var kind: String { "terminal" }
    var unused: Bool { false }
    var icon: String { "terminal" }
    var title: String { "" }
    var working: Bool { busy }
    var operable: Bool { false }
    var lasts: Bool { false }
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

    override var lasts: Bool { !unused }

    override var unused: Bool { task.isEmpty && parts.isEmpty && !busy && input.isEmpty }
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

@MainActor final class Web: Pane {
    let browsing = Browsing()
    private(set) var tab = 0
    @Published private var called = ""
    @Published private var named = ""
    private var ears: [AnyCancellable] = []

    override init(_ id: String = UUID().uuidString) {
        super.init(id)
        ears = [
            browsing.$title.removeDuplicates().sink { [weak self] in self?.named = $0 },
            browsing.$loading.removeDuplicates().sink { [weak self] in self?.busy = $0 },
        ]
    }

    override var kind: String { "browser" }
    override var icon: String { "globe" }
    override var title: String { named.isEmpty ? called.isEmpty ? tr("新しいタブ") : called : named }
    override var unused: Bool { tab == 0 && browsing.fresh }

    fileprivate func follow(_ row: Record, _ busy: Bool) {
        tab = row.int("tab")
        if called != row.text("name") { called = row.text("name") }
        browsing.follow(row.text("url"), busy)
    }
}

@MainActor final class Lead {
    private unowned let m: Mobile
    let pc: String
    fileprivate var strip = Record()
    fileprivate var told: Int?
    fileprivate var waits = 0
    fileprivate var idle: () -> Void = {}

    init(_ m: Mobile, _ pc: String) {
        self.m = m
        self.pc = pc
    }

    fileprivate func tab(_ pane: Pane) -> Int {
        if let far = pane as? Far { return far.pc == pc ? far.terminal ?? 0 : 0 }
        return (pane as? Web)?.tab ?? 0
    }

    fileprivate func made(_ row: Record, _ id: String) -> Pane {
        guard row.text("kind") == "browser" else { return Far(m, pc, row.int("tab"), name: row.text("name"), id: id) }
        let web = Web(id)
        let tab = row.int("tab")
        web.browsing.moved = { [weak self] url in self?.ask("page", ["tab": tab, "url": url], holds: true) }
        return web
    }

    fileprivate func open(_ shell: String) { send(["do": "open", "shell": shell.isEmpty ? nil : shell, "front": true]) }

    fileprivate func ask(_ what: String, _ entries: [String: Any?], holds: Bool = false, quiet: Bool = false, failed: @escaping () -> Void = {}, done: @escaping (Record) -> Void = { _ in }) {
        send(json(entries).with(["do": "strip", "strip": what]), holds: holds, quiet: quiet, failed: failed, done: done)
    }

    private func send(_ entries: [String: Any?], holds: Bool = false, quiet: Bool = false, failed: @escaping () -> Void = {}, done: @escaping (Record) -> Void = { _ in }) {
        if holds { waits += 1 }
        Task { [self] in
            defer {
                if holds {
                    waits -= 1
                    if waits == 0 { idle() }
                }
            }
            do { done(try await m.send(linked("ask", ["id": pc, "ask": json(entries)]))) } catch {
                if !(error is CancellationError) && !quiet { m.fail(error.localizedDescription) }
                failed()
            }
        }
    }

    fileprivate func name(_ key: String) { m.naming = key }

    fileprivate func end(_ tab: Int) { m.remote.push(pc, "end", ["terminal": tab]) }
}

@MainActor final class Terminal: ObservableObject {
    @Published private(set) var panes: [Pane]
    @Published var index = 0
    @Published var split = false
    @Published private(set) var background: [Pane] = []
    @Published private(set) var behind: [Record] = []
    private(set) var lead: Lead?
    private var wish = ""
    let strip = Strip()

    init() {
        let first = Console()
        first.starter = true
        panes = [first]
        strip.order = { [unowned self] in self.panes.map(\.id) }
        strip.active = { [unowned self] in self.pane.id }
        strip.settle = { [unowned self] in self.settle($0, $1, $2) }
    }

    var pane: Pane { panes[index] }

    private func settle(_ order: [String], _ active: String, _ closed: [String]) {
        if !closed.isEmpty && closed.count == panes.count { add(Console()) }
        let rank = { (pane: Pane) in order.firstIndex(of: pane.id) ?? order.count }
        let sorted = panes.sorted { rank($0) < rank($1) }
        index = 0
        panes = sorted
        index = sorted.firstIndex { $0.id == active } ?? 0
        for id in closed { if let at = panes.firstIndex(where: { $0.id == id }) { close(at) } }
    }

    func follow(_ m: Mobile, _ pc: String, _ strip: Record) {
        let lead = led(m, pc)
        if line(lead.strip) == line(strip) { return }
        lead.strip = strip
        settle(lead)
        if wish.isEmpty { return }
        let kind = wish
        wish = ""
        turn(kind)
    }

    private func led(_ m: Mobile, _ pc: String) -> Lead {
        if let lead, lead.pc == pc { return lead }
        let made = Lead(m, pc)
        lead = made
        made.idle = { [weak self, weak made] in if let made { self?.replay(made) } }
        strip.lead = { [weak self] in self?.gather($0) }
        return made
    }

    private func replay(_ lead: Lead) {
        let rows = lead.strip.rows("tabs")
        for case let web as Web in panes {
            if let row = rows.first(where: { $0.int("tab") == web.tab }) { web.follow(row, false) }
        }
    }

    private func settle(_ lead: Lead) {
        let rows = panes.map { pane -> Record in ["id": pane.id, "tab": lead.tab(pane), "led": pane.led, "spare": pane.starter && pane.unused] }
        guard let said = try? Rust.call("", json(["follow": lead.strip, "panes": rows, "active": pane.id, "told": lead.told, "busy": lead.waits > 0])) else { return }
        lead.told = said["told"] is NSNull ? nil : said.int("told")
        var next = said.rows("panes").map { place -> Pane in
            let row = place.maybe("row")
            let pane = panes.first { $0.id == place.selfID } ?? lead.made(row ?? [:], place.selfID)
            if let row {
                pane.led = true
                (pane as? Web)?.follow(row, lead.waits > 0)
            }
            return pane
        }
        if next.isEmpty { next = [Terminal().pane] }
        if next.map(\.id) != panes.map(\.id) {
            index = 0
            panes = next
        }
        let at = next.firstIndex { $0.id == said.text("active") } ?? 0
        if index != at { index = at }
        if next.count == 1 { split = false }
        behind = said.rows("behind")
        strip.restore(said.rows("groups"))
    }

    private func gather(_ what: Record) {
        guard let lead else { return }
        var ask = what
        if what.has("tab") {
            guard let pane = panes.first(where: { $0.id == what.text("tab") }), lead.tab(pane) != 0 else { return }
            ask["tab"] = lead.tab(pane)
        }
        lead.ask(what.text("strip"), ask, done: { [weak self] said in
            guard let self, said.int("made") > 0 else { return }
            lead.name(strip.name(said.int("made")))
        })
    }

    func groups(_ pane: Pane) -> Bool { lead.map { $0.tab(pane) != 0 } ?? true }

    func closes(_ pane: Pane) -> Bool { panes.count > 1 || lead.map { $0.tab(pane) != 0 } ?? false }

    func wants(_ kind: String) {
        if lead == nil { wish = kind }
        turn(kind)
    }

    func turn(_ kind: String) {
        let linked = kind == "browser" && lead != nil
        let spare = { (pane: Pane) in pane.starter && pane.unused }
        guard kind != pane.kind || linked && spare(pane) else { return }
        if let at = panes.lastIndex(where: { $0.kind == kind && !(linked && spare($0)) }) { return select(at) }
        guard !linked, panes.count == 1, spare(pane) else { return kind == "browser" ? addPage() : add(Console()) }
        let made: Pane = kind == "browser" ? Web() : Console()
        made.starter = true
        panes = [made]
    }

    func addPage() {
        guard let lead else { return add(Web()) }
        lead.ask("page", ["url": ""])
    }

    func addFar(_ m: Mobile, _ pc: String, _ shell: String) {
        if m.mirrored { led(m, pc).open(shell) } else { add(Far(m, pc, shell: shell)) }
    }

    func raise(_ row: Record) { lead?.ask("show", ["tab": row.int("tab")]) }

    func finish(_ row: Record) { lead?.end(row.int("tab")) }

    func select(_ at: Int) {
        index = at
        strip.tidy()
        if let lead, lead.tab(pane) != 0 { lead.ask("show", ["tab": lead.tab(pane)], holds: true, quiet: true) }
    }

    func bring(_ pane: Pane) {
        background.removeAll { $0 === pane }
        add(pane)
    }

    func end(_ m: Mobile, _ pane: Pane) {
        guard let far = pane as? Far else {
            background.removeAll { $0 === pane }
            (pane as? Console)?.stop(m)
            return
        }
        m.run { [self] in
            try await far.finish()
            background.removeAll { $0 === pane }
        }
    }

    func add(_ pane: Pane) {
        panes.append(pane)
        select(panes.count - 1)
    }

    func open(_ task: String, _ title: String) {
        let made = Console(task, title)
        if panes.count == 1, pane.unused { panes = [made] } else { add(made) }
    }

    func show(_ m: Mobile, _ pc: String, _ terminal: Int, _ name: String) {
        let lead = m.mirrored ? led(m, pc) : nil
        let same = { (pane: Pane) in (pane as? Far).map { $0.pc == pc && $0.terminal == terminal } ?? false }
        if let kept = panes.firstIndex(where: same) { select(kept) } else if let lead { lead.ask("show", ["tab": terminal]) } else if let kept = background.first(where: same) { bring(kept) } else { add(Far(m, pc, terminal, name: name)) }
    }

    func close(_ at: Int) {
        guard panes.indices.contains(at), closes(panes[at]) else { return }
        let gone = panes[at]
        let tab = lead?.tab(gone) ?? 0
        if let lead, tab != 0 {
            lead.ask("shut", ["tab": tab], failed: { [weak self] in self?.settle(lead) })
            if panes.count == 1 {
                panes = [Terminal().pane]
                return
            }
        }
        let last = at == panes.count - 1
        if index > at || (index == at && last) { index -= 1 }
        panes.remove(at: at)
        if gone.lasts && tab == 0 { background.append(gone) }
        if panes.count == 1 { split = false }
        strip.tidy()
    }

    private func more() {
        if pane is Web { return addPage() }
        if let lead, let far = pane as? Far, far.pc == lead.pc { return lead.open(far.shell) }
        add(pane.more())
    }

    func act(_ name: String) {
        switch name {
        case "ターミナルを追加": more()
        case "前のターミナル": select(strip.step(index, -1))
        case "次のターミナル": select(strip.step(index, 1))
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

    var body: some View { Consoles(m: m, window: window, terminal: window.terminal).background { if m.mirrored { Leader(m: m, remote: m.remote, terminal: window.terminal) } } }
}

private struct Leader: View {
    let m: Mobile
    @ObservedObject var remote: Remote
    let terminal: Terminal

    var body: some View {
        if let pc = remote.pcs.first?.selfID { Following(m: m, terminal: terminal, pc: pc).id(pc) }
    }
}

private struct Following: View {
    let m: Mobile
    let terminal: Terminal
    let pc: String

    var body: some View {
        Color.clear.accessibilityHidden(true).task {
            let link = PcLink(m, pc)
            link.heard = { [weak link] in if let strip = link?.strip { terminal.follow(m, pc, strip) } }
            await link.follow()
        }
    }
}

private final class Along: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

private struct PaneTapped: ViewModifier {
    let run: () -> Void

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) { content.gesture(PaneTap(run: run)) } else { content.simultaneousGesture(TapGesture().onEnded { run() }) }
    }
}

@available(iOS 18.0, *)
private struct PaneTap: UIGestureRecognizerRepresentable {
    let run: () -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Along { Along() }

    func makeUIGestureRecognizer(context: Context) -> UITapGestureRecognizer {
        let tap = UITapGestureRecognizer()
        tap.cancelsTouchesInView = false
        tap.delaysTouchesEnded = false
        tap.delegate = context.coordinator
        return tap
    }

    func handleUIGestureRecognizerAction(_ recognizer: UITapGestureRecognizer, context: Context) {
        if recognizer.state == .ended { run() }
    }
}

struct Consoles: View {
    @ObservedObject var m: Mobile
    let window: Window
    @ObservedObject var terminal: Terminal
    var listing = false
    @Environment(\.look) private var look
    @Environment(\.colorScheme) private var scheme

    private var shown: [Int] { terminal.split ? Array(terminal.panes.indices) : [terminal.index] }

    var body: some View {
        let _ = look
        Group {
            if listing { bar }
            else if !terminal.split, let web = terminal.pane as? Web {
                Browser(m: m, window: window, browsing: web.browsing, solo: terminal).id(web.id)
            } else { stacked }
        }
        .loadsPcs(m)
        .onChange(of: terminal.pane.kind) { kind in
            if window.place.tabbed && window.place.kind != kind { window.swap(Place(kind)) }
        }
    }

    private var stacked: some View {
        VStack(spacing: 6) {
            TopRow(m: m, window: window, terminal: terminal) { PaneName(pane: terminal.pane) }
                .padding(.horizontal, -6)
            ForEach(shown, id: \.self) { index in
                inside(terminal.panes[index])
                    .id(terminal.panes[index].id)
                    .pane(tint: terminal.panes[index] is Web ? nil : paperColor, line: terminal.split && index == terminal.index ? C.primary : nil, inset: false)
                    .environment(\.colorScheme, terminal.panes[index] is Web ? scheme : .dark)
                    .modifier(PaneTapped { if terminal.index != index { terminal.select(index) } })
            }
        }
        .padding(.horizontal, 6).padding(.bottom, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .preference(key: Ground.self, value: Ground.busy)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal-page")
    }

    @ViewBuilder private func inside(_ pane: Pane) -> some View {
        if let far = pane as? Far { FarView(m: m, pane: far) { m.layers.menu($0, choices(far), .free) } }
        else if let console = pane as? Console { ConsoleView(m: m, pane: console) }
        else if let web = pane as? Web { Browser(m: m, window: window, browsing: web.browsing) }
    }

    private func add(_ rect: CGRect) {
        m.layers.popup(rect) { _ in Places(m: m, terminal: terminal) }
    }

    private var bar: some View {
        HStack(spacing: s(1)) {
            Side {
                HStack(spacing: s(1)) {
                    StripRow(m: m, strip: terminal.strip, gap: s(1)) { index in
                        if terminal.panes.indices.contains(index) { PaneTab(m: m, terminal: terminal, pane: terminal.panes[index], index: index) }
                    }
                    Btn(icon: "plus", fill: .ghost, size: .xs, tip: tr("ペインを追加"), tag: "pane-add", place: add)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .clipShape(Capsule())
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            if !terminal.background.isEmpty || !terminal.behind.isEmpty {
                Btn(icon: "layers", fill: .ghost, size: .xs, tip: tr("バックグラウンド"), tag: "pane-background", place: { rect in
                    m.layers.popup(rect, .topRight) { _ in Behind(m: m, terminal: terminal) }
                })
            }
            if terminal.panes.count > 1 {
                Btn(icon: "rows-2", fill: .ghost, size: .xs, tip: tr("分割"), tag: "pane-split", on: terminal.split) { terminal.split.toggle() }
            }
            Operations(pane: terminal.pane) { m.layers.menu($0, choices(terminal.pane), .topRight) }
        }
        .padding(.horizontal, 2)
        .frame(height: TOUCH + 4)
        .pane(TOUCH / 2 + 2, thick: .menu, inset: false)
        .snug()
    }

    private func choices(_ pane: Pane) -> [Choice] {
        if let far = pane as? Far { return choices(far) }
        return (pane as? Console).map { choices($0) } ?? []
    }

    private func choices(_ pane: Far) -> [Choice] {
        guard pane.terminal != nil else { return [] }
        var made = [Choice(tr("貼り付け"), "clipboard-paste") { pane.paste(m.clipboard()) }]
        if !pane.blank {
            made.append(Choice(tr("画面をコピー"), "copy") { m.copy(pane.sheet.text()) })
        }
        return made + [Choice.line, Choice(tr("ターミナルを終了"), "power", danger: true) {
            m.layers.confirm(tr("ターミナルを終了"), tr("PC の「{name}」を終了します。動いているコマンドも止まります。", ["name": pane.title]), tr("終了する", of: "terminal")) { pane.end() }
        }]
    }

    private func choices(_ pane: Console) -> [Choice] {
        guard !pane.parts.isEmpty else { return [] }
        return [
            Choice(tr("出力をコピー"), "copy") { m.copy(pane.output) },
            Choice(tr("画面を消す"), "eraser") { pane.wipe() },
        ]
    }
}

private struct PaneName: View {
    @ObservedObject var pane: Pane

    var body: some View {
        Txt(pane.title, size: Size.BASE, bold: true, lines: 1).padding(.horizontal, Capped.words(BAR)).accessibilityIdentifier("title")
    }
}

private struct Operations: View {
    @ObservedObject var pane: Pane
    let open: (CGRect) -> Void

    var body: some View {
        if pane.operable { Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: tr("操作"), tag: "terminal-menu", place: open) }
    }
}

private struct Places: View {
    @ObservedObject var m: Mobile
    let terminal: Terminal

    var body: some View {
        Popover(width: u(260)) {
            PlaceLine(icon: "smartphone", text: tr("この端末"), tag: "pane-here") { _ in
                m.layers.closeMenus()
                terminal.add(Console())
            }
            PlaceLine(icon: "globe", text: tr("ブラウザ"), tag: "pane-page") { _ in
                m.layers.closeMenus()
                terminal.addPage()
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
        PlaceLine(icon: "plus", text: tr("新しいターミナル"), tag: "pc-new", more: link.shells.count > 1) { rect in
            if link.shells.count < 2 { return add("") }
            m.layers.menu(rect, link.shells.map { shell in Choice(shell.text("name"), "", shell.selfID == link.shell) { add(shell.selfID) } })
        }
        ForEach(link.terminals ?? [], id: \.selfID) { row in
            PlaceLine(icon: row.flag("bot") ? "bot" : "terminal", text: row.text("name"), tag: "pc-terminal:\(row.selfID)") { _ in
                m.layers.closeMenus()
                terminal.show(m, pc, row.int("id"), row.text("name"))
            }
        }
    }

    private func add(_ shell: String) {
        m.layers.closeMenus()
        terminal.addFar(m, pc, shell)
    }
}

private extension Record {
    var behind: Int { int("tab") }
}

private struct Behind: View {
    @ObservedObject var m: Mobile
    @ObservedObject var terminal: Terminal

    var body: some View {
        Popover(width: u(260)) {
            ForEach(terminal.behind, id: \.behind) { row in
                HStack(spacing: 0) {
                    PlaceLine(icon: "monitor", text: row.text("name"), tag: "behind:\(row.int("tab"))") { _ in
                        m.layers.closeMenus()
                        terminal.raise(row)
                    }
                    Btn(icon: "power", fill: .ghost, size: .s, tip: tr("終了", of: "terminal"), tag: "behind-end:\(row.int("tab"))") {
                        m.layers.closeMenus()
                        confirm(row.text("name")) { terminal.finish(row) }
                    }
                }
            }
            ForEach(Array(terminal.background.enumerated()), id: \.element.id) { index, pane in
                let name = pane.title.isEmpty ? tr("ペイン {n}", ["n": index + 1]) : pane.title
                HStack(spacing: 0) {
                    PlaceLine(icon: pane.icon, text: name, tag: "background:\(index)") { _ in
                        m.layers.closeMenus()
                        terminal.bring(pane)
                    }
                    Btn(icon: "power", fill: .ghost, size: .s, tip: tr("終了", of: "terminal"), tag: "background-end:\(index)") { end(pane, name) }
                }
            }
        }
    }

    private func end(_ pane: Pane, _ name: String) {
        m.layers.closeMenus()
        guard pane is Far else { return terminal.end(m, pane) }
        confirm(name) { terminal.end(m, pane) }
    }

    private func confirm(_ name: String, _ run: @escaping () -> Void) {
        m.layers.confirm(tr("ターミナルを終了"), tr("PC の「{name}」を終了します。動いているコマンドも止まります。", ["name": name]), tr("終了する", of: "terminal"), run: run)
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
    let m: Mobile
    @ObservedObject var terminal: Terminal
    @ObservedObject var pane: Pane
    let index: Int

    var body: some View {
        let on = index == terminal.index
        let many = terminal.panes.count > 1
        let shuts = terminal.closes(pane)
        let lit = many && on
        let name = pane.title.isEmpty ? tr("ペイン {n}", ["n": index + 1]) : pane.title
        HStack(spacing: s(1)) {
            if pane.working { Spinner(s(3.5)) } else { Icon(pane.icon, size: s(3.5), tint: on ? C.foreground : C.mutedText) }
            Limit(max: u(160)) { Txt(name, size: Size.XS, color: on ? C.foreground : C.mutedText, lines: 1) }.padding(.horizontal, s(1))
            if shuts { RemoveX(tr("{name} を閉じる", ["name": name]), tag: "pane-close:\(index)") { terminal.close(index) } }
        }
        .padding(.leading, shuts ? s(3) : s(2)).padding(.trailing, shuts ? 0 : s(2))
        .frame(height: TOUCH)
        .press("pane:\(index)", label: name, base: lit ? C.accent : .clear, active: C.pressed, corner: TOUCH / 2, on: on, hold: { if terminal.groups(pane) { m.layers.menu($0, terminal.strip.choices(m, tab: pane.id), .free) } }) { terminal.select(index) }
    }
}

private struct ConsoleView: View {
    @ObservedObject var m: Mobile
    @ObservedObject var pane: Console

    var body: some View {
        VStack(spacing: 0) {
            Paper(pane: pane, count: pane.parts.count, wiped: pane.wiped, size: letters(shellSize)).frame(maxWidth: .infinity, maxHeight: .infinity)
            HStack(spacing: s(2)) {
                Txt("$", size: shellSize, color: pane.busy ? dimColor : promptColor, mono: true).accessibilityHidden(true)
                Entry(
                    pane.input, tip: tr("コマンド"), tag: "terminal-input", mono: true, focus: pane.focus, kind: .asciiCapable, action: .send, bare: true,
                    size: shellSize, color: inkColor, done: { pane.run(m, pane.input) }
                ) { pane.input = $0 }
                HStack(spacing: 0) {
                    if !pane.past.isEmpty {
                        Btn(icon: "history", fill: .ghost, size: .s, tip: tr("前に入力したコマンド"), tag: "terminal-history", tint: dimColor, place: { rect in
                            m.layers.menu(rect, pane.past.reversed().map { line in Choice(line, "") { pane.fill(line) } })
                        })
                    }
                    if pane.waiting {
                        Btn(icon: "square", fill: .ghost, size: .s, tip: tr("止める"), tag: "terminal-stop", tint: inkColor) { pane.stop(m) }
                    } else {
                        Btn(icon: "corner-down-left", fill: .ghost, size: .s, tip: tr("実行"), tag: "terminal-run", enabled: !pane.busy && !pane.input.isEmpty, tint: inkColor) {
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
        view.accessibilityLabel = tr("出力")
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Keeper.tapped))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        view.addGestureRecognizer(tap)
        pane.columns = { [weak view] in
            guard let view else { return 0 }
            let glyph = ("0" as NSString).size(withAttributes: [.font: Look.face(letters(shellSize), mono: true)]).width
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

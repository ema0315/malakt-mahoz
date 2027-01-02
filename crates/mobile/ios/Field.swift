import SwiftUI
import UIKit

struct Draft: Equatable {
    var text: String
    var range: NSRange

    init(_ text: String = "", _ range: NSRange? = nil) {
        self.text = text
        self.range = range ?? NSRange(location: (text as NSString).length, length: 0)
    }

    var before: String { (text as NSString).substring(to: min(range.location, (text as NSString).length)) }
    var after: String { (text as NSString).substring(from: min(NSMaxRange(range), (text as NSString).length)) }

    func insert(_ piece: String) -> Draft {
        let start = before
        return Draft(start + piece + after, NSRange(location: ((start + piece) as NSString).length, length: 0))
    }

    func line(_ piece: String) -> Draft {
        let lead = before.isEmpty || before.hasSuffix("\n") ? "" : "\n"
        let trail = after.hasPrefix("\n") ? "" : "\n"
        return insert(lead + piece + trail)
    }
}

#if NAVIGATION_TEST
@MainActor enum FocusTrail {
    static var lines: [String] = []
}
#endif

@MainActor func focusTrail(_ text: @autoclosure () -> String) {
    #if NAVIGATION_TEST
    FocusTrail.lines = Array(FocusTrail.lines.suffix(60)) + [String(format: "%.3f %@", CACurrentMediaTime(), text())]
    #endif
}

final class Focus {
    weak var view: UIView?
    var wanted = false

    @MainActor func request() {
        focusTrail("request, field in window \(view?.window != nil)")
        guard let view, view.window != nil else { return wanted = true }
        Presses.open(view)
        guard view is FocusField, !view.isFirstResponder else { return }
        focusTrail("request refused")
        wanted = true
        view.setNeedsLayout()
    }

    @MainActor func leave() { view?.resignFirstResponder() }
}

struct FieldLook {
    var hint = ""
    var tip = ""
    var tag = ""
    var secret = false
    var mono = false
    var enabled = true
    var all = false
    var kind: UIKeyboardType = .default
    var action: UIReturnKeyType = .done
    var lines = 1
    var most = 1
    var least: CGFloat = 0
    var size: CGFloat = Size.SM
    var bold = false
    var align: NSTextAlignment = .natural
    var color: Color? = nil
    var snug = false
    var hintLines = 1

    var tall: CGFloat { snug ? rem(size) : letters(size) }
    var font: UIFont { Look.face(tall, bold: bold, mono: mono) }
    var high: CGFloat { most == 1 ? tall * 1.618 : tall / size * 1.25 }
    var gap: CGFloat { max(0, high - font.lineHeight) }
    var ink: UIColor { UIColor(color ?? C.foreground) }
    var plain: Bool { secret || mono || kind != .default }
}

struct Entry: View {
    private let value: String
    private let change: (String) -> Void
    private let look: FieldLook
    private let icon: String
    private let small: Bool
    private let clear: Bool
    private let bare: Bool
    private let framed: Bool
    private let focus: Focus?
    private let leave: (() -> Void)?
    private let done: (() -> Void)?
    @State private var range: NSRange

    init(
        _ value: String, hint: String = "", tip: String? = nil, tag: String? = nil, icon: String = "", small: Bool = false, clear: Bool = false,
        secret: Bool = false, mono: Bool = false, enabled: Bool = true, focus: Focus? = nil, all: Bool = false, kind: UIKeyboardType = .default,
        action: UIReturnKeyType = .done, lines: Int = 1, most: Int? = nil, high: CGFloat = 0, bare: Bool = false, framed: Bool = true, size: CGFloat = Size.SM, bold: Bool = false,
        align: NSTextAlignment = .natural, color: Color? = nil,
        leave: (() -> Void)? = nil, done: (() -> Void)? = nil, change: @escaping (String) -> Void
    ) {
        self.value = value
        self.change = change
        let name = tip ?? hint
        look = FieldLook(
            hint: hint, tip: name, tag: tag ?? name, secret: secret, mono: mono, enabled: enabled, all: all, kind: kind, action: action,
            lines: lines, most: most ?? (lines > 1 ? Int.max : 1), least: high, size: size, bold: bold, align: align, color: color
        )
        self.icon = icon
        self.small = small
        self.clear = clear
        self.bare = bare
        self.framed = framed
        self.focus = focus
        self.leave = leave
        self.done = done
        _range = State(initialValue: NSRange(location: (value as NSString).length, length: 0))
    }

    var body: some View {
        FieldFrame(
            draft: Draft(value, range), given: look, icon: icon, small: small, clear: clear, bare: bare, framed: framed, focus: focus, leave: leave, done: done
        ) { next in
            range = next.range
            if next.text != value { change(next.text) }
        }
    }
}

struct Field: View {
    private let draft: Draft
    private let change: (Draft) -> Void
    private let look: FieldLook
    private let icon: String
    private let small: Bool
    private let clear: Bool
    private let bare: Bool
    private let focus: Focus?
    private let leave: (() -> Void)?
    private let done: (() -> Void)?
    private let take: (() -> Void)?
    private let talked: Talked?

    init(
        _ draft: Draft, hint: String = "", tip: String? = nil, tag: String? = nil, icon: String = "", small: Bool = false, clear: Bool = false,
        mono: Bool = false, enabled: Bool = true, focus: Focus? = nil, lines: Int = 1, most: Int? = nil, bare: Bool = false,
        size: CGFloat = Size.SM, leave: (() -> Void)? = nil, done: (() -> Void)? = nil, take: (() -> Void)? = nil, talked: Talked? = nil,
        change: @escaping (Draft) -> Void
    ) {
        self.draft = draft
        self.change = change
        let name = tip ?? hint
        var made = FieldLook(
            hint: hint, tip: name, tag: tag ?? name, mono: mono, enabled: enabled, lines: lines, most: most ?? (lines > 1 ? Int.max : 1), size: size
        )
        if take != nil { made.hintLines = 3 }
        look = made
        self.take = take
        self.talked = talked
        self.icon = icon
        self.small = small
        self.clear = clear
        self.bare = bare
        self.focus = focus
        self.leave = leave
        self.done = done
    }

    var body: some View {
        FieldFrame(
            draft: draft, given: look, icon: icon, small: small, clear: clear, bare: bare, focus: focus, leave: leave, done: done, take: take, talked: talked, change: change
        )
    }
}

private struct FieldFrame: View {
    let draft: Draft
    let given: FieldLook
    let icon: String
    let small: Bool
    let clear: Bool
    let bare: Bool
    var framed = true
    let focus: Focus?
    let leave: (() -> Void)?
    let done: (() -> Void)?
    var take: (() -> Void)? = nil
    var talked: Talked? = nil
    let change: (Draft) -> Void
    @State private var lit = false
    @State private var own = Focus()
    @Environment(\.look) private var stamp
    @Environment(\.snug) private var snug

    private var look: FieldLook {
        var made = given
        made.snug = snug
        return made
    }

    var body: some View {
        let _ = stamp
        let single = look.most == 1
        let side: CGFloat = bare ? 0 : rem(small ? 0.5 : 0.625)
        HStack(alignment: single ? .center : .top, spacing: 0) {
            if !icon.isEmpty { Icon(icon, size: rem(0.875), tint: C.foreground).padding(.trailing, s(1.5)) }
            text(single).padding(.vertical, single || bare ? 0 : s(1.5))
            if clear && !draft.text.isEmpty { RemoveX(tr("{name} を消す", ["name": look.tip])) { change(Draft("")) } }
        }
        .padding(.leading, side).padding(.trailing, clear && !draft.text.isEmpty ? 0 : side)
        .frame(minHeight: bare ? clear ? TOUCH : nil : max(look.least, small ? rem(1.5) : rem(2), clear ? TOUCH : 0), alignment: single ? .center : .top)
        .modifier(Box(bare: bare, framed: framed, lit: lit) { (focus ?? own).request() })
        .opacity(look.enabled ? 1 : 0.5)
    }

    private func text(_ single: Bool) -> some View {
        ZStack(alignment: .topLeading) {
            if draft.text.isEmpty && !look.hint.isEmpty && !single {
                Txt(look.hint, size: look.size, color: C.mutedText, bold: look.bold, mono: look.mono, lines: look.hintLines, leading: look.high / look.tall)
            }
            if single {
                LineInput(draft: draft, look: look, focus: focus ?? own, lit: $lit, leave: leave, done: done, change: change)
            } else {
                AreaInput(draft: draft, look: look, focus: focus ?? own, lit: $lit, leave: leave, done: done, take: take, talked: talked, change: change)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private struct Box: ViewModifier {
        let bare: Bool
        let framed: Bool
        let lit: Bool
        let run: () -> Void

        func body(content: Content) -> some View {
            if bare { content } else if !framed { content.background(Touch { _ in run() }) } else {
                content
                    .background(Touch { _ in run() })
                    .background(C.field)
                    .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
                    .overlay(Frame(color: lit ? C.ring : C.input, corner: Round.md))
            }
        }
    }
}

final class InputKeeper: NSObject, UITextFieldDelegate, UITextViewDelegate {
    var draft = Draft()
    var look = FieldLook()
    var signature = ""
    var lit: (Bool) -> Void = { _ in }
    var change: (Draft) -> Void = { _ in }
    var leave: (() -> Void)?
    var done: (() -> Void)?
    static var atOnce = false
    static var turning = false
    static var removed = false
    private static weak var typing: UIView?
    private var begun = false
    private var since = 0
    private var quiet = false

    func silently(_ change: () -> Void) {
        quiet = true
        change()
        quiet = false
    }

    @MainActor static func settle() {
        guard let input = typing as? UITextInput, input.markedTextRange != nil else { return }
        input.unmarkText()
    }

    private func start(_ view: UIView) {
        begun = true
        (view as? FocusField)?.focus?.wanted = false
        since = (view as? FocusField)?.removals ?? 0
        InputKeeper.typing = view
        DispatchQueue.main.async { [weak self, weak view] in
            guard let self, let view else { return }
            self.lit(true)
            if self.look.all {
                (view as? UITextField)?.selectAll(nil)
                (view as? UITextView)?.selectAll(nil)
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak view] in
            guard let view, view.isFirstResponder else { return }
            reveal(view)
        }
    }

    private func finish(_ view: UIView) {
        guard begun, !InputKeeper.turning else { return }
        begun = false
        let lit = lit
        let leave = leave
        let since = since
        let end = { [weak view] in
            lit(false)
            InputKeeper.removed = view?.window == nil || (view as? FocusField).map { $0.removals != since } == true
            focusTrail("editing ended, removed \(InputKeeper.removed)")
            leave?()
            InputKeeper.removed = false
        }
        if InputKeeper.atOnce { end() } else { DispatchQueue.main.async(execute: end) }
    }

    func send() {
        if let done { done() }
    }

    func textFieldDidBeginEditing(_ field: UITextField) { start(field) }
    func textFieldDidEndEditing(_ field: UITextField) { finish(field) }

    func textFieldShouldReturn(_ field: UITextField) -> Bool {
        if done == nil { field.resignFirstResponder() } else { send() }
        return false
    }

    func textFieldDidChangeSelection(_ field: UITextField) { tell(field.text ?? "", selected(field)) }

    func textViewDidBeginEditing(_ view: UITextView) { start(view) }
    func textViewDidEndEditing(_ view: UITextView) { finish(view) }
    func textViewDidChange(_ view: UITextView) {
        tell(view.text, view.selectedRange)
        view.invalidateIntrinsicContentSize()
    }
    func textViewDidChangeSelection(_ view: UITextView) { tell(view.text, view.selectedRange) }

    func selected(_ field: UITextField) -> NSRange {
        guard let range = field.selectedTextRange else { return NSRange(location: ((field.text ?? "") as NSString).length, length: 0) }
        let start = field.offset(from: field.beginningOfDocument, to: range.start)
        return NSRange(location: start, length: field.offset(from: range.start, to: range.end))
    }

    func tell(_ text: String, _ range: NSRange) {
        let next = Draft(text, range)
        guard next != draft else { return }
        draft = next
        if !quiet { change(next) }
    }
}

extension UIScrollView {
    func keepWhole() {
        guard #available(iOS 26.0, *) else { return }
        for effect in [topEdgeEffect, leftEdgeEffect, bottomEdgeEffect, rightEdgeEffect] { effect.isHidden = true }
    }
}

@MainActor func reveal(_ view: UIView) {
    var above = view.superview
    while let next = above {
        if let scroll = next as? UIScrollView, scroll.isScrollEnabled,
           scroll.contentSize.height > scroll.bounds.height - scroll.adjustedContentInset.top - scroll.adjustedContentInset.bottom {
            var rect = view.convert(view.bounds, to: scroll)
            if let text = view as? UITextView, let range = text.selectedTextRange {
                let caret = text.caretRect(for: range.end)
                if caret.origin.y.isFinite { rect = text.convert(caret, to: scroll) }
            }
            scroll.scrollRectToVisible(rect.insetBy(dx: 0, dy: -24), animated: true)
            return
        }
        above = next.superview
    }
}

final class Presses: NSObject, UIGestureRecognizerDelegate {
    private static let shared = Presses()
    private(set) static var away = false
    static var dismissals = 0

    static func watch(_ view: UIView) {
        let press = UITapGestureRecognizer(target: shared, action: #selector(pressed))
        press.cancelsTouchesInView = false
        press.delegate = shared
        view.addGestureRecognizer(press)
    }

    private override init() {
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(shown), name: UIResponder.keyboardWillShowNotification, object: nil)
        center.addObserver(self, selector: #selector(hidden), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    @MainActor @objc private func shown() {
        Keyboard.came()
        if !Keyboard.warming { Presses.away = false }
    }

    @MainActor @objc private func hidden() { if !Keyboard.warming { Presses.away = true } }

    @MainActor static func open(_ view: UIView) {
        if !view.isFirstResponder { view.becomeFirstResponder() }
        guard away else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [weak view] in
            guard let view, away, !InputKeeper.turning, view.isFirstResponder else { return }
            InputKeeper.turning = true
            focusTrail("keyboard away, turning")
            view.resignFirstResponder()
            let dismissed = dismissals
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak view] in
                if dismissed == dismissals && (UIResponder.writing == nil || UIResponder.writing === view) {
                    if let field = view as? FocusField { field.take() } else { view?.becomeFirstResponder() }
                }
                InputKeeper.turning = false
            }
        }
    }

    @MainActor @objc private func pressed(_ press: UITapGestureRecognizer) {
        if let view = press.view { Presses.open(view) }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

@MainActor enum Keyboard {
    private(set) static var ready = false
    private(set) static var warming = false
    private static var touched: CFTimeInterval = 0
    private static var waiting: Task<Void, Never>?

    static func came() { ready = true }
    static func touch() { touched = CACurrentMediaTime() }

    static func warm(_ window: UIWindow, _ calm: @escaping @MainActor () -> Bool) {
        guard !ready, waiting == nil, !UIAccessibility.isVoiceOverRunning else { return }
        touch()
        waiting = Task { [weak window] in
            defer { waiting = nil }
            while !ready {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard let window, UIApplication.shared.applicationState == .active else { return }
                if CACurrentMediaTime() - touched >= 1, calm(), UIResponder.writing == nil, window.rootViewController?.presentedViewController == nil { open(window) }
            }
        }
    }

    private static func open(_ window: UIWindow) {
        warming = true
        let field = UITextField()
        window.addSubview(field)
        field.becomeFirstResponder()
        field.resignFirstResponder()
        field.removeFromSuperview()
        ready = true
        DispatchQueue.main.async { warming = false }
    }
}

final class FocusField: UITextField {
    var focus: Focus?
    var removals = 0

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { removals += 1 }
        focusTrail("\(accessibilityIdentifier ?? "") in window \(window != nil), wanted \(focus?.wanted == true)")
        guard window != nil, let focus, focus.wanted else { return }
        focus.wanted = false
        DispatchQueue.main.async { [weak self] in self?.take() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard window != nil, let focus, focus.wanted else { return }
        focus.wanted = false
        DispatchQueue.main.async { [weak self] in
            if UIResponder.writing == nil { self?.take() }
        }
    }

    func take() {
        let taken = window != nil && becomeFirstResponder()
        focusTrail("\(accessibilityIdentifier ?? "") took focus \(taken), in window \(window != nil)")
        if !taken { focus?.wanted = true }
    }
}

final class FocusArea: UITextView {
    var focus: Focus?
    var send: (() -> Void)?
    private var taker: NextSwipe?
    private var row: NextRow?
    private var talked = Talked()

    var offering: Bool { taker?.take != nil }

    func offer(_ take: (() -> Void)?, _ words: String, _ font: UIFont) {
        if taker == nil && take != nil {
            let made = NextSwipe()
            let pan = UIPanGestureRecognizer(target: made, action: #selector(NextSwipe.moved))
            pan.delegate = made
            addGestureRecognizer(pan)
            taker = made
        }
        taker?.take = take
        if row == nil && take != nil {
            let made = NextRow()
            row = made
            inputAccessoryView = made
            if isFirstResponder { reloadInputViews() }
        }
        row?.show(take == nil ? "" : words, font, take)
        accessibilityCustomActions = take.map { take in
            [UIAccessibilityCustomAction(name: tr("下書きを入れる")) { _ in
                take()
                return true
            }]
        }
    }

    func converse(_ next: Talked) {
        guard #available(iOS 18.4, *), next != talked else { return }
        talked = next
        let me = "me", bot = "bot"
        let context = UIMessageConversationContext()
        context.threadIdentifier = next.thread
        context.selfIdentifiers = [me]
        context.responsePrimaryRecipientIdentifiers = [bot]
        var mine = PersonNameComponents(), theirs = PersonNameComponents()
        mine.givenName = me
        theirs.givenName = bot
        context.participantNameByIdentifier = [me: mine, bot: theirs]
        context.entries = next.lines.map { line -> UIConversationContext.Entry in
            let entry = UIMessageConversationContext.MessageEntry()
            entry.entryIdentifier = "\(next.thread).\(line.id)"
            entry.text = line.text
            entry.senderIdentifier = line.mine ? me : bot
            entry.primaryRecipientIdentifiers = [line.mine ? bot : me]
            entry.sentDate = Date()
            entry.wasSentBySelf = line.mine
            return entry
        }
        conversationContext = context
        if isFirstResponder { inputDelegate?.conversationContext(context, didChange: self) }
    }

    override var keyCommands: [UIKeyCommand]? {
        send == nil ? nil : [UIKeyCommand(input: "\r", modifierFlags: .command, action: #selector(commit))]
    }

    @objc private func commit() {
        InputKeeper.settle()
        send?()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil, let focus, focus.wanted else { return }
        focus.wanted = false
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            if self.window == nil { focus.wanted = true } else { self.becomeFirstResponder() }
        }
    }
}

private final class NextRow: UIView {
    private static let height: CGFloat = 44
    private let glass = UIVisualEffectView()
    private let button = UIButton(type: .system)
    private var take: (() -> Void)?

    init() {
        super.init(frame: .zero)
        autoresizingMask = .flexibleHeight
        clipsToBounds = true
        if #available(iOS 26.0, *) {
            let effect = UIGlassEffect()
            effect.isInteractive = true
            glass.effect = effect
        } else {
            glass.effect = UIBlurEffect(style: .systemUltraThinMaterial)
        }
        glass.layer.cornerRadius = (NextRow.height - 8) / 2
        glass.clipsToBounds = true
        button.accessibilityIdentifier = "next-draft"
        button.titleLabel?.lineBreakMode = .byTruncatingTail
        button.addAction(UIAction { [weak self] _ in
            InputKeeper.settle()
            self?.take?()
        }, for: .touchUpInside)
        addSubview(glass)
        glass.contentView.addSubview(button)
    }

    required init?(coder: NSCoder) { nil }

    override var intrinsicContentSize: CGSize { CGSize(width: UIView.noIntrinsicMetric, height: take == nil ? 0 : NextRow.height) }

    override func layoutSubviews() {
        super.layoutSubviews()
        glass.frame = CGRect(x: 8, y: 4, width: max(0, bounds.width - 16), height: NextRow.height - 8)
        button.frame = glass.bounds.insetBy(dx: 12, dy: 0)
    }

    func show(_ words: String, _ font: UIFont, _ take: (() -> Void)?) {
        let changed = (self.take == nil) != (take == nil)
        self.take = take
        isHidden = take == nil
        button.setTitle(words, for: .normal)
        button.titleLabel?.font = font
        button.tintColor = UIColor(C.foreground)
        if changed { invalidateIntrinsicContentSize() }
    }
}

private final class NextSwipe: NSObject, UIGestureRecognizerDelegate {
    var take: (() -> Void)?

    @objc func moved(_ pan: UIPanGestureRecognizer) {
        if pan.state == .ended && pan.translation(in: pan.view).x > 40 { take?() }
    }

    func gestureRecognizerShouldBegin(_ first: UIGestureRecognizer) -> Bool {
        guard take != nil, let pan = first as? UIPanGestureRecognizer else { return false }
        let speed = pan.velocity(in: pan.view)
        return speed.x > 0 && speed.x > abs(speed.y) * 1.2
    }
}

private struct LineInput: UIViewRepresentable {
    let draft: Draft
    let look: FieldLook
    let focus: Focus
    @Binding var lit: Bool
    let leave: (() -> Void)?
    let done: (() -> Void)?
    let change: (Draft) -> Void

    func makeCoordinator() -> InputKeeper { InputKeeper() }

    func makeUIView(context: Context) -> FocusField {
        let view = FocusField()
        view.delegate = context.coordinator
        Presses.watch(view)
        view.borderStyle = .none
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.autocapitalizationType = .none
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.addAction(UIAction { [weak keeper = context.coordinator, weak view] _ in
            guard let keeper, let view else { return }
            keeper.tell(view.text ?? "", keeper.selected(view))
        }, for: .editingChanged)
        view.focus = focus
        focus.view = view
        return view
    }

    func updateUIView(_ view: FocusField, context: Context) {
        let keeper = context.coordinator
        keeper.look = look
        keeper.lit = { lit = $0 }
        keeper.change = change
        keeper.leave = leave
        keeper.done = done
        view.focus = focus
        focus.view = view
        view.isEnabled = look.enabled
        view.accessibilityIdentifier = look.tag
        view.accessibilityLabel = look.tip.isEmpty ? nil : look.tip
        let signature = "\(Look.signature).\(look.size).\(look.bold).\(look.mono).\(look.secret).\(look.hint).\(look.kind.rawValue).\(look.action.rawValue).\(look.align.rawValue)"
        if keeper.signature != signature {
            keeper.signature = signature
            view.font = look.font
            view.tintColor = UIColor(C.foreground)
            view.isSecureTextEntry = look.secret
            view.keyboardType = look.kind
            view.returnKeyType = look.action
            view.textAlignment = look.align
            view.autocorrectionType = look.plain ? .no : .default
            view.spellCheckingType = look.plain ? .no : .default
            view.attributedPlaceholder = NSAttributedString(string: look.hint, attributes: [.foregroundColor: UIColor(C.mutedText), .font: look.font])
        }
        view.textColor = look.ink
        if view.markedTextRange == nil && view.text != draft.text {
            keeper.silently { view.text = draft.text }
            keeper.draft = Draft(draft.text, keeper.selected(view))
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: FocusField, context: Context) -> CGSize? {
        let ideal = measure(draft.text.isEmpty ? look.hint : draft.text, look.size, bold: look.bold, mono: look.mono) + 4
        let wide = proposal.width.map { $0.isFinite ? $0 : ideal } ?? ideal
        return CGSize(width: wide, height: max(look.high, look.font.lineHeight))
    }
}

private struct AreaInput: UIViewRepresentable {
    let draft: Draft
    let look: FieldLook
    let focus: Focus
    @Binding var lit: Bool
    let leave: (() -> Void)?
    let done: (() -> Void)?
    let take: (() -> Void)?
    let talked: Talked?
    let change: (Draft) -> Void

    func makeCoordinator() -> InputKeeper { InputKeeper() }

    private var attributes: [NSAttributedString.Key: Any] {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = look.gap
        style.alignment = look.align
        return [.font: look.font, .foregroundColor: look.ink, .paragraphStyle: style]
    }

    func makeUIView(context: Context) -> FocusArea {
        let view = FocusArea()
        view.delegate = context.coordinator
        Presses.watch(view)
        view.backgroundColor = .clear
        view.textContainer.lineFragmentPadding = 0
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.autocapitalizationType = .none
        view.showsHorizontalScrollIndicator = false
        view.keepWhole()
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.focus = focus
        focus.view = view
        return view
    }

    func updateUIView(_ view: FocusArea, context: Context) {
        let keeper = context.coordinator
        keeper.look = look
        keeper.lit = { lit = $0 }
        keeper.change = change
        keeper.leave = leave
        keeper.done = done
        view.focus = focus
        view.send = done
        view.offer(take, look.hint, look.font)
        if let talked { view.converse(talked) }
        focus.view = view
        view.isEditable = look.enabled
        view.accessibilityIdentifier = look.tag
        view.accessibilityLabel = look.tip.isEmpty ? nil : look.tip
        let signature = "\(Look.signature).\(look.size).\(look.bold).\(look.mono).\(look.align.rawValue)"
        let fresh = keeper.signature != signature
        if fresh {
            keeper.signature = signature
            view.tintColor = UIColor(C.foreground)
            view.keyboardType = look.kind
            view.autocorrectionType = look.plain ? .no : .default
            view.spellCheckingType = look.plain ? .no : .default
            view.textContainerInset = UIEdgeInsets(top: look.gap / 2, left: 0, bottom: look.gap / 2, right: 0)
        }
        guard view.markedTextRange == nil else { return }
        if view.text != draft.text || fresh {
            let range = draft.range
            keeper.silently {
                view.attributedText = NSAttributedString(string: draft.text, attributes: attributes)
                view.typingAttributes = attributes
                if NSMaxRange(range) <= (draft.text as NSString).length { view.selectedRange = range }
            }
            keeper.draft = Draft(draft.text, view.selectedRange)
        } else if view.selectedRange != draft.range && NSMaxRange(draft.range) <= (draft.text as NSString).length {
            keeper.silently { view.selectedRange = draft.range }
            keeper.draft = Draft(draft.text, view.selectedRange)
        }
        if draft.text.isEmpty { view.typingAttributes = attributes }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: FocusArea, context: Context) -> CGSize? {
        let wide = proposal.width.map { $0.isFinite ? $0 : 320 } ?? 320
        let fitted = uiView.sizeThatFits(CGSize(width: max(1, wide), height: .greatestFiniteMagnitude)).height
        let least = look.high * CGFloat(look.lines)
        let most = look.most == Int.max ? CGFloat.greatestFiniteMagnitude : look.high * CGFloat(look.most)
        let scrolls = fitted > most + 1
        if uiView.isScrollEnabled != scrolls { uiView.isScrollEnabled = scrolls }
        let offered = take == nil || !draft.text.isEmpty ? 0 : min(
            (look.hint as NSString).boundingRect(with: CGSize(width: wide, height: .greatestFiniteMagnitude), options: .usesLineFragmentOrigin, attributes: attributes, context: nil).height + look.gap,
            look.high * CGFloat(look.hintLines)
        )
        return CGSize(width: wide, height: min(max(fitted, least, offered), most))
    }
}

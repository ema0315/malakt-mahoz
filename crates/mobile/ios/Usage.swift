import SwiftUI

private let RING: CGFloat = 2.5

@MainActor final class Usage: ObservableObject {
    private unowned let m: Mobile
    private unowned let talk: Talk
    @Published private(set) var shown: Record?
    @Published private(set) var busy = false
    private var turn = 0

    init(_ m: Mobile, _ talk: Talk) {
        self.m = m
        self.talk = talk
    }

    var place: String {
        let served = talk.served()
        return "\(m.profile).\(talk.id).\(served.id).\(served.model).\(served.ready).\(served.own.token.hashValue).\(talk.running).\(m.stamp)"
    }

    private func values() -> Record {
        if m.mirrored { return [:] }
        let served = talk.served()
        guard let config = served.config else { return ["model": served.model] }
        return talk.fields(served, config)
    }

    private func ask(_ how: String) async -> Record? {
        turn += 1
        let now = turn
        var said: Record?
        do {
            said = try await m.send(native("usage", ["bot": talk.bot, "chat": talk.id, "how": how, "values": values()])).maybe("usage")
        } catch {
            if error is CancellationError || error is Away { return nil }
            said = shown?.with(["fault": error.localizedDescription, "loading": false])
        }
        if now == turn { shown = said }
        return said
    }

    func follow() async {
        var said = await ask("now")
        while let now = said, !Task.isCancelled {
            let loading = now.flag("loading")
            let wait = loading ? 0 : now.int("again")
            guard loading || wait > 0 else { return }
            do { try await Task.sleep(nanoseconds: UInt64(wait) * 1_000_000_000) } catch { return }
            said = await ask("see")
            if said?.flag("loading") == true { return }
        }
    }

    func look(_ how: String) {
        guard !busy else { return }
        busy = how == "retry"
        Task {
            _ = await ask(how)
            busy = false
        }
    }
}

struct Meter: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    @ObservedObject var usage: Usage
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            if let shown = usage.shown { face(shown) } else { Color.clear.frame(width: 0, height: 0) }
        }
        .task(id: usage.place) { await usage.follow() }
    }

    private func face(_ shown: Record) -> some View {
        let face = shown.obj("face")
        let quiet = !shown.has("head")
        return HStack(spacing: s(1.5)) {
            if face.has("ring") { Ring(percent: face.num("ring"), color: C.tone(face.text("tone"))) }
            if !face.text("text").isEmpty {
                Txt(face.text("text"), size: quiet ? Size.XS : Size.SM, color: quiet ? C.mutedText : C.secondaryText, mono: quiet, lines: 1, leading: 1.25)
            }
        }
        .padding(.horizontal, Capped.words(u(28)))
        .frame(minHeight: TOUCH)
        .press("usage", label: shown.text("label"), active: C.pressed, corner: TOUCH / 2) { rect in
            usage.look("open")
            dismissKeyboard()
            m.layers.popup(rect, .bottomLeft) { layer in UsagePanel(m: m, usage: usage) { m.layers.close(layer) } }
        }
        .pane(u(14), thick: .menu, inset: false)
    }
}

private struct Ring: View {
    let percent: Double
    let color: Color
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            Circle().stroke(C.muted, lineWidth: RING)
            Circle().trim(from: 0, to: min(percent, 100) / 100).stroke(color, lineWidth: RING).rotationEffect(.degrees(-90))
        }
        .padding(RING / 2)
        .frame(width: u(16), height: u(16))
    }
}

private struct UsagePanel: View {
    let m: Mobile
    @ObservedObject var usage: Usage
    let close: () -> Void
    @State private var asked = false
    @State private var copied = false
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let shown = usage.shown ?? [:]
        let head = shown.maybe("head")
        let context = shown.maybe("context")
        let shell = shown.text("shell")
        Popover(width: u(300), pad: 0) {
            if let head { bill(shown, head) } else {
                HStack {
                    Spacer(minLength: 0)
                    closer
                }
                .padding(.horizontal, s(4)).padding(.top, s(3))
            }
            if head != nil && (context != nil || !shell.isEmpty) { rule }
            if context != nil || !shell.isEmpty {
                VStack(alignment: .leading, spacing: s(3)) {
                    if let context { ContextGauge(context: context) }
                    if !shell.isEmpty { Figure(label: tr("シェル"), text: shell, mono: false) }
                }
                .padding(.horizontal, s(4)).padding(.vertical, s(3))
            }
        }
    }

    private var rule: some View { C.border.frame(height: 1) }

    private var closer: some View { Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "usage-close", run: close) }

    private func bill(_ shown: Record, _ head: Record) -> some View {
        let rows = shown.rows("rows")
        let models = rows.filter { $0.text("kind") == "model" }
        return VStack(alignment: .leading, spacing: s(3)) {
            HStack(spacing: s(1)) {
                Txt(head.text("name"), lines: 1)
                if let mark = Badged(head) { Mark(mark) }
                if !head.text("sub").isEmpty { Quiet(head.text("sub"), size: Size.SM, lines: 1) }
                Spacer(minLength: 0)
                if !head.text("page").isEmpty {
                    Btn(icon: "external-link", fill: .ghost, size: .s, tip: tr("使用量のページ"), tag: "usage-page") { m.browse(head.text("page")) }
                }
                closer
            }
            if shown.flag("waiting") { Quiet("…", size: Size.SM) }
            UsageRows(rows: rows.filter { $0.text("kind") != "model" }, gap: s(3))
            if !models.isEmpty {
                rule
                UsageRows(rows: models, gap: s(1.5))
            }
            if !shown.text("fault").isEmpty {
                fault(shown)
                if asked, let help = shown.maybe("help") { setUp(help) }
            }
        }
        .padding(.horizontal, s(4)).padding(.vertical, s(3))
    }

    private func fault(_ shown: Record) -> some View {
        HStack(alignment: .top, spacing: s(2)) {
            Icon("circle-alert", size: u(14), tint: C.mutedText).padding(.top, u(3))
            VStack(alignment: .leading, spacing: s(1)) {
                HStack(spacing: s(1)) {
                    Quiet(shown.text("fault"), size: Size.SM)
                    if shown.has("help") {
                        Btn(icon: "circle-question-mark", fill: .ghost, size: .s, tip: tr("取得できない理由"), tag: "usage-help") {
                            asked.toggle()
                            copied = false
                        }
                    }
                }
                if !shown.text("note").isEmpty { Quiet(shown.text("note")) }
            }
            .wide()
            Btn(icon: "rotate-cw", fill: .ghost, size: .s, tip: tr("再読み込み"), tag: "usage-retry", busy: usage.busy) { usage.look("retry") }
        }
    }
}

extension UsagePanel {
    private func setUp(_ help: Record) -> some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Quiet(help.text("why"))
            HStack(spacing: s(2)) {
                Txt(tr("AI に送るプロンプト"), lines: 1).wide()
                Btn(tr("コピー"), copied ? "check" : "copy", tag: "usage-copy") {
                    UIPasteboard.general.string = help.text("prompt")
                    copied = true
                }
                .fixedSize()
            }
            Txt(help.text("prompt"), size: Size.XS)
        }
    }
}

private struct Figure: View {
    let label: String
    let text: String
    var before = ""
    var mono = true
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(label, lines: 1).wide()
            if !before.isEmpty { Quiet(before, lines: 1).fixedSize() }
            Txt(text, size: Size.XS, color: C.foreground, mono: mono, lines: 1).fixedSize()
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(label) \(text)")
    }
}

private struct UsageRows: View {
    let rows: [Record]
    let gap: CGFloat
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: gap) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                VStack(alignment: .leading, spacing: s(1.5)) {
                    Figure(label: row.text("label"), text: row.text("text"), before: row.text("reset"))
                    if row.text("kind") == "window" {
                        Bars(fills: row.num("percent") > 0 ? [(row.num("percent") / 100, C.tone(row.text("tone")))] : [], gap: 0)
                    }
                }
            }
        }
    }
}

private struct Bars: View {
    let fills: [(Double, Color)]
    let gap: CGFloat
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        GeometryReader { space in
            let room = max(0, space.size.width - gap * CGFloat(fills.count))
            ZStack(alignment: .leading) {
                if gap == 0 { Capsule().fill(C.muted) }
                HStack(spacing: gap) {
                    ForEach(Array(fills.enumerated()), id: \.offset) { _, fill in
                        Capsule().fill(fill.1).frame(width: max(gap, room * CGFloat(fill.0)))
                    }
                    if gap > 0 { Capsule().fill(C.muted) }
                }
            }
        }
        .frame(height: u(6))
    }
}

private struct ContextGauge: View {
    let context: Record
    @Environment(\.look) private var look

    private func color(_ part: Record) -> Color {
        let colors = part.strings("colors")
        return colors.count < 2 ? C.mutedText : hex(colors[Look.dark ? 1 : 0])
    }

    var body: some View {
        let _ = look
        let parts = context.rows("parts")
        VStack(alignment: .leading, spacing: s(2)) {
            Figure(label: context.text("label"), text: context.text("text"))
            Bars(fills: parts.map { ($0.num("share"), color($0)) }, gap: u(2))
            VStack(alignment: .leading, spacing: s(1)) {
                ForEach(Array(parts.enumerated()), id: \.offset) { _, part in
                    HStack(spacing: s(2)) {
                        RoundedRectangle(cornerRadius: u(2)).fill(color(part)).frame(width: u(8), height: u(8))
                        Txt(part.text("label"), size: Size.XS, lines: 1).wide()
                        Txt(part.text("count"), size: Size.XS, mono: true, lines: 1).fixedSize()
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("\(part.text("label")) \(part.text("count"))")
                }
            }
        }
    }
}

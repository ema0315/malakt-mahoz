import SwiftUI
import UIKit

extension Mobile {
    var tutorial: Record { base.obj("tutorial") }

    func startTutorial() {
        tutorialOffered = false
        tutorialAim = true
        act("tutorial", ["step": "start"])
        window.menu = false
        window.go(Place("list", "all"))
    }

    func closeTutorial() {
        tutorialOffered = false
        tutorialAim = false
        act("tutorial", ["step": "close"])
    }

    func tutorialSent() {
        if !tutorial.text("bot").isEmpty { act("tutorial", ["step": "sent"]) }
    }
}

struct TutorialCard: View {
    @ObservedObject var m: Mobile
    @State private var typing = false
    @Environment(\.look) private var look

    private var shown: Bool { m.tutorialOffered && m.tutorial.flag("offered") && !m.locked && !m.mirrored && !typing }

    var body: some View {
        let _ = look
        ZStack {
            if shown { card }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in typing = true }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in typing = false }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: s(3)) {
            HStack(spacing: s(2.5)) {
                AppFace(icon: Look.mark.text("appIcon"), color: Look.mark.text("appTint"), side: u(34))
                Txt(tr("チュートリアル"), size: Size.BASE, bold: true).wide()
                Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "tutorial-card-x", run: { m.closeTutorial() })
            }
            HStack(spacing: s(2)) {
                Btn(tr("閉じる"), fill: .ghost, tag: "tutorial-dismiss", run: { m.closeTutorial() }).fixedSize()
                Btn(tr("チュートリアルを始める"), fill: .primary, tag: "tutorial-start", wide: true, whole: true, run: { m.startTutorial() })
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(s(3.5))
        .pane(Round.lg * 1.5, thick: .menu)
        .padding(.horizontal, 21)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tutorial-card")
    }
}

struct TutorialHint: View {
    @ObservedObject var m: Mobile
    let tag: String
    let text: String
    var guide = ""
    @Environment(\.openURL) private var openURL
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(3)) {
            Txt(text, color: C.primaryText, bold: true).accessibilityIdentifier(tag)
            if let url = URL(string: guide), !guide.isEmpty {
                Txt(tr("手順"), color: C.primaryText, bold: true)
                    .press("tutorial-guide", label: tr("手順"), active: C.primaryPressed, corner: Round.md) { openURL(url) }
            }
            Icon("x", size: s(4), tint: C.primaryText)
                .padding(s(1.5))
                .press("tutorial-hint-close", label: tr("閉じる"), active: C.primaryPressed, corner: Round.md) { m.closeTutorial() }
        }
        .padding(.leading, s(3)).padding(.trailing, s(1.5)).padding(.vertical, s(1))
        .pane(Round.lg, tint: C.primaryFill, inset: false)
    }
}

struct TutorialTalk: View {
    @ObservedObject var m: Mobile
    @ObservedObject var talk: Talk
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let step = m.tutorial.text("bot")
        let served = Seat(m: m, talk: talk).served()
        let answered = talk.history.contains { $0.text("kind") == "bot" }
        let failing = !talk.fault.isEmpty && m.tutorial.flag("on") && (!step.isEmpty || !answered)
        let guide = failing ? m.tutorial.obj("guides").text(served.id) : ""
        if !guide.isEmpty {
            TutorialHint(m: m, tag: "tutorial-trouble", text: tr("接続できないときは"), guide: guide)
        } else if step == "choose" && !served.ready {
            TutorialHint(m: m, tag: "tutorial-choose", text: tr("下の欄からサービスを選ぶ"))
        } else if !step.isEmpty {
            TutorialHint(m: m, tag: "tutorial-send", text: tr("何か送ってみる"))
        }
    }
}

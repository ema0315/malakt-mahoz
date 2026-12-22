import SwiftUI
import UIKit

private let asking = try? NSRegularExpression(pattern: "(^|[\\s（(、。])[@＠]([^\\s@＠]*)$")

extension Draft {
    var asked: String? {
        let head = before
        guard let found = asking?.firstMatch(in: head, range: NSRange(location: 0, length: (head as NSString).length)) else { return nil }
        return (head as NSString).substring(with: found.range(at: 2))
    }

    func mention(_ name: String) -> Draft {
        let head = before as NSString
        let from = head.length - ((asked ?? "") as NSString).length - 1
        let lead = head.substring(to: max(0, from)) + "@\(name) "
        return Draft(lead + after, NSRange(location: (lead as NSString).length, length: 0))
    }
}

struct Mentions: View {
    let field: Draft
    let people: [Record]
    let pick: (Draft) -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        if let asked = field.asked {
            let found = people.filter { asked.isEmpty || $0.text("name").localizedCaseInsensitiveContains(asked) }
            if !found.isEmpty {
                Side {
                    HStack(spacing: s(1)) {
                        ForEach(Array(found.indices), id: \.self) { index in row(found[index]) }
                    }
                }
            }
        }
    }

    private func row(_ person: Record) -> some View {
        let name = person.text("name")
        return HStack(spacing: s(1.5)) {
            Speaker(person, u(18))
            Txt(name, lines: 1)
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: 34)
        .press("mention:\(name)", base: C.popover, active: C.accent, corner: Round.md) { pick(field.mention(name)) }
        .overlay(Frame(color: C.border, corner: Round.md))
    }
}

struct Composer<First: View>: View {
    @ObservedObject private var m: Mobile
    @ObservedObject private var drafts: Drafts
    private let key: String
    private let mentions: [Record]
    private let task: String
    private let hint: String
    private let focus: Focus?
    private let start: String
    private let lines: Int
    private let written: (String) -> Void
    private let first: First
    @State private var preview = false
    @State private var field: Draft
    @Environment(\.look) private var look

    init(
        _ m: Mobile, _ key: String, _ mentions: [Record], _ task: String, hint: String = "", focus: Focus? = nil, start: String = "", lines: Int = 4,
        written: @escaping (String) -> Void = { _ in }, @ViewBuilder first: () -> First
    ) {
        self.m = m
        drafts = m.drafts
        self.key = key
        self.mentions = mentions
        self.task = task
        self.hint = hint
        self.focus = focus
        self.start = start
        self.lines = lines
        self.written = written
        self.first = first()
        let kept = m.drafts[key]
        _field = State(initialValue: Draft(kept.isEmpty ? start : kept))
    }

    private var now: Draft {
        let kept = drafts[key]
        return kept == field.text || (kept.isEmpty && field.text == start) ? field : Draft(kept)
    }

    private func put(_ next: Draft) {
        let changed = next.text != now.text
        field = next
        drafts[key] = next.text
        if changed { written(next.text) }
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(2)) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .bottom, spacing: 0) {
                    Sheeted(name: "書く", on: !preview) { preview = false }
                    Sheeted(name: "プレビュー", on: preview) { preview = true }
                }
                if preview { shown } else { Field(now, hint: hint, tag: "composer", focus: focus, lines: lines, change: put) }
            }
            if !preview { Mentions(field: now, people: mentions, pick: put) }
            Wrap {
                first
                if !task.isEmpty { Btn("ファイルを添付", "paperclip", size: .xs, run: attach) }
            }
        }
        .wide()
    }

    private var shown: some View {
        ZStack(alignment: .topLeading) {
            if now.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { Quiet("本文がありません", size: Size.SM) } else {
                Reading(m, screen("prose", ["text": now.text])) { Prose(m, $0.rows("blocks")) }
            }
        }
        .padding(s(3))
        .frame(maxWidth: .infinity, minHeight: rem(6), alignment: .topLeading)
        .overlay(Frame(color: C.input, corner: Round.md))
    }

    private func attach() {
        Picker.files(m, many: true) { urls in
            m.run {
                for url in urls {
                    let added = try await m.staged(url) { try await m.send(native("attach", ["id": task, "path": $0.path, "schedule": false])) }
                    put(now.line(added.text("text")))
                }
                try await m.load()
            }
        }
    }
}

extension Composer where First == EmptyView {
    init(
        _ m: Mobile, _ key: String, _ mentions: [Record], _ task: String, hint: String = "", focus: Focus? = nil, start: String = "", lines: Int = 4,
        written: @escaping (String) -> Void = { _ in }
    ) {
        self.init(m, key, mentions, task, hint: hint, focus: focus, start: start, lines: lines, written: written) { EmptyView() }
    }
}

private struct Sheeted: View {
    let name: String
    let on: Bool
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Txt(name, color: on ? C.accentText : nil, bold: true, lines: 1)
            .padding(.horizontal, s(3)).padding(.vertical, s(1))
            .frame(minHeight: 34)
            .marked(on)
            .press(name, label: name, base: on ? C.accent : .clear, active: C.pressed, corner: Round.md, on: on, run: run)
            .overlay { if on { Corners(Round.md, Round.md, 0, 0).stroke(C.border, lineWidth: 1).allowsHitTesting(false) } }
    }
}

struct Dot: View {
    private let on: Bool
    private let tip: String
    private let tag: String
    private let run: () -> Void
    @Environment(\.look) private var look

    init(_ on: Bool, _ tip: String, _ tag: String, run: @escaping () -> Void) {
        self.on = on
        self.tip = tip
        self.tag = tag
        self.run = run
    }

    var body: some View {
        let _ = look
        ZStack { if on { Icon("check", size: s(3.5), tint: C.successText) } }
            .frame(width: s(5), height: s(5))
            .press(tag, label: tip, base: on ? C.success : C.background, active: C.success.opacity(0.3), corner: 99, on: on, run: run)
            .overlay(Circle().strokeBorder(on ? C.success : C.mutedText.opacity(0.6), lineWidth: 1).allowsHitTesting(false))
    }
}

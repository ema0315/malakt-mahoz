import SwiftUI

struct HomePage: View {
    @ObservedObject var m: Mobile
    @ObservedObject var window: Window
    @State private var mine = false

    var body: some View {
        Reading(m, screen("home", ["mine": mine])) { home in
            Scroll(fill: true) {
                VStack(alignment: .leading, spacing: s(3)) {
                    HStack(spacing: s(3)) {
                        Txt("期限が近いタスク", size: Size.LG, bold: true, lines: 1).wide()
                        HStack(spacing: s(2)) {
                            Tick(mine)
                            Txt("自分の担当だけ", lines: 1)
                        }
                        .frame(minHeight: 32)
                        .press("due-mine", corner: Round.md, on: mine) { mine.toggle() }
                    }
                    due(home)
                    Txt("ワークスペース", size: Size.LG, bold: true).padding(.top, s(6))
                    ForEach(home.rows("spaces"), id: \.selfID) { space in
                        SpaceCard(space: space) { window.go(Place("list", space.selfID)) }
                    }
                }
                .padding(s(6))
            }
            .accessibilityIdentifier("home")
        }
    }

    @ViewBuilder private func due(_ home: Record) -> some View {
        let rows = home.rows("due")
        if rows.isEmpty {
            Quiet(home.text("empty"), size: Size.SM).wide().padding(s(4)).dashed(C.border, Round.lg)
        } else {
            let list = VStack(spacing: 0) {
                ForEach(rows, id: \.selfID) { task in DueRow(window: window, task: task, line: task.selfID != rows.last?.selfID) }
            }
            Group { if rows.count > 8 { Scroll(fill: true) { list }.frame(height: ROW * 8) } else { list } }
                .panel(glass(C.popover), C.border, Round.lg)
        }
    }
}

private struct DueRow: View {
    @ObservedObject var window: Window
    let task: Record
    let line: Bool

    var body: some View {
        let due = task.obj("due")
        HStack(spacing: s(3)) {
            VStack(alignment: .leading, spacing: s(0.5)) {
                HStack(spacing: s(1.5)) {
                    Txt(task.text("title"), size: Size.BASE, lines: 1)
                    if task.flag("readonly") { Icon("lock", size: u(12), tint: C.mutedText) }
                }
                Txt(due.text("text"), color: C.tone(due.text("tone")), lines: 1)
            }
            .wide()
            StatusBadge(task.obj("status"), width: u(76))
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(1))
        .frame(minHeight: line ? ROW - 1 : ROW)
        .bottomLine(nil, line)
        .press("due:\(task.selfID)", active: C.listHover) { window.task = task.selfID }
    }
}

private struct SpaceCard: View {
    let space: Record
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2.5)) {
            Icon(space.text("icon"), size: u(32), tint: hue(space.text("tint"), C.foreground))
                .frame(width: u(44), height: u(44))
                .background(C.muted)
                .clipShape(RoundedRectangle(cornerRadius: Round.md, style: .circular))
                .allowsHitTesting(false)
            VStack(alignment: .leading, spacing: 0) {
                Txt(space.text("name"), size: Size.BASE, bold: true, lines: 1)
                if !space.text("date").isEmpty { Quiet(space.text("date"), size: Size.SM, lines: 1) }
            }
            .wide()
            Icon("chevron-right", size: rem(0.875), tint: C.mutedText)
        }
        .padding(.leading, s(2) + 1).padding(.vertical, s(2) + 1).padding(.trailing, s(3) + 1)
        .frame(width: u(248))
        .press("card:\(space.selfID)", base: glass(C.popover), corner: Round.lg, run: run)
        .overlay(Frame(color: C.border, corner: Round.lg))
        .rise(.low, Round.lg, Look.scene.isEmpty)
    }
}

import SwiftUI

struct FeelBar: View {
    @ObservedObject var m: Mobile
    let feel: Record
    @State private var writing = false
    @State private var note = ""

    var body: some View {
        VStack(alignment: .trailing, spacing: u(4)) {
            if writing { Entry(note, hint: tr("一言"), tag: "feel-note") { note = $0 } }
            HStack(spacing: u(4)) {
                choice(false)
                choice(true)
                Txt(feel.text("name"), lines: 1).frame(maxWidth: .infinity, alignment: .leading)
                Btn(icon: "pencil", fill: .ghost, size: .s, tip: tr("一言"), tag: "feel-write") { writing.toggle() }
                Btn(tr("こっち"), size: .s, tag: "feel-pick") { m.act("feel_pick", ["note": note]) }
                Btn(icon: "x", fill: .ghost, size: .s, tip: tr("閉じる"), tag: "feel-close") { m.act("feel_close") }
            }
        }
        .padding(u(8))
        .pane(BAR / 2, thick: .menu, inset: false)
        .padding(.horizontal, u(12))
    }

    private func choice(_ second: Bool) -> some View {
        Btn(second ? "2" : "1", fill: feel.flag("second") == second ? .primary : .ghost, size: .s, tag: second ? "feel-2" : "feel-1") {
            m.act("feel_show", ["second": second])
        }
    }
}

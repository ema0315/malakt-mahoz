import SwiftUI

private let signs = "abcdefghijklmnopqrstuvwxyz0123456789,./[];-=".map(String.init)

extension Mobile {
    func keys() { layers.dialog(tr("キー操作")) { [self] _ in KeyList(m: self) } }
}

private struct KeyList: View {
    @ObservedObject var m: Mobile

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            ForEach(defaultKeys.map { $0.0 }, id: \.self) { name in
                HStack(spacing: s(2)) {
                    Txt(tr(name), lines: 1).wide()
                    Btn("⌘ \(m.keyText(name).uppercased())", size: .s, tip: tr("「{name}」のキー", ["name": tr(name)]), tag: "shortcut:\(name)", place: { pick($0, name) })
                }
            }
            if !m.shortcuts.isEmpty {
                Foot { Btn(tr("すべて標準に戻す"), "rotate-ccw", fill: .ghost, size: .s, tag: "shortcut-reset") { m.bind("", "") } }
            }
        }
    }

    private func pick(_ rect: CGRect, _ name: String) {
        let taken = Set(defaultKeys.map { $0.0 }.filter { $0 != name }.map { m.keyText($0) })
        let now = m.keyText(name)
        m.layers.menu(rect, signs.filter { !taken.contains($0) }.map { sign in Choice("⌘ \(sign.uppercased())", "", sign == now) { m.bind(name, sign) } })
    }
}

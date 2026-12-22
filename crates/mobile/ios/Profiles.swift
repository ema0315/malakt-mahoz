import SwiftUI
import UIKit

extension Mobile {
    func profileMenu(_ rect: CGRect) {
        layers.popup(rect, .topRight, edge: u(8)) { [self] layer in ProfilePanel(m: self, layer: layer) }
    }
}

private struct ProfilePanel: View {
    @ObservedObject var m: Mobile
    let layer: MenuLayer
    @State private var naming: String?
    @State private var text = ""
    @State private var focus = Focus()
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Popover(width: u(280)) {
            VStack(alignment: .leading, spacing: s(0.5)) {
                ForEach(m.orderedProfiles, id: \.self) { key in if naming == key { field("user") } else { row(key) } }
            }
            Rule().padding(.horizontal, s(1)).padding(.vertical, s(1))
            if naming == "" { field("plus") } else { add }
        }
    }

    private func row(_ key: String) -> some View {
        let here = key == m.profile
        let name = m.profiles[key] ?? ""
        return HStack(spacing: s(2)) {
            Icon("user", size: rem(1))
            Txt(name, lines: 1).wide()
            if here { Icon("check", size: rem(0.875), tint: C.mutedText) }
            Btn(icon: "pencil", fill: .ghost, size: .xs, tip: "名前を変更", tag: "profile-rename:\(key)") { rename(key, name) }
        }
        .padding(.leading, s(2)).padding(.trailing, s(1))
        .frame(minHeight: rem(2))
        .press("profile:\(key)", label: name, base: here ? C.accent : .clear, active: C.secondaryHover, corner: Round.md, on: here) {
            dismissKeyboard()
            if here { m.layers.close(layer) } else { m.selectProfile(key) }
        }
    }

    private var add: some View {
        HStack(spacing: s(2)) {
            Icon("plus", size: rem(1), tint: C.mutedText)
            Txt("プロファイルを追加", lines: 1).wide()
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: rem(2))
        .press("profile-add", label: "プロファイルを追加", active: C.secondaryHover, corner: Round.md) { rename("", "") }
    }

    private func field(_ icon: String) -> some View {
        HStack(spacing: s(2)) {
            Icon(icon, size: rem(1), tint: icon == "plus" ? C.mutedText : C.accentText)
            Entry(text, tip: "プロファイルの名前", tag: "profile-name", small: true, focus: focus, all: true, leave: save, done: save) { text = $0 }
        }
        .padding(.leading, s(2)).padding(.trailing, s(1))
        .frame(minHeight: rem(2))
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.accent))
    }

    private func rename(_ key: String, _ name: String) {
        dismissKeyboard()
        text = name
        naming = key
        focus.request()
    }

    private func save() {
        guard let key = naming else { return }
        naming = nil
        let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        if key.isEmpty { m.selectProfile(UUID().uuidString, name) } else { m.nameProfile(key, name) }
    }
}

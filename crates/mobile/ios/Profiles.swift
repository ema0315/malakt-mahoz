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
            if naming == "" { field("plus") } else {
                add
                link("profile-sync", "refresh-cw", tr("デバイス間同期")) {
                    m.layers.close(layer)
                    m.addPc()
                }
            }
        }
    }

    private func row(_ key: String) -> some View {
        let here = key == m.profile
        let name = m.profiles[key] ?? ""
        let told = here && Mobile.mirrors(key) ? m.far.text("told") : ""
        return HStack(spacing: s(2)) {
            Icon(Mobile.mirrors(key) ? "monitor" : "user", size: rem(1))
            VStack(alignment: .leading, spacing: 0) {
                Txt(name, lines: 1).wide()
                if !told.isEmpty { Quiet(told).accessibilityIdentifier("profile-state") }
            }
            .padding(.vertical, told.isEmpty ? 0 : s(1))
            if !told.isEmpty { SyncMark(signal: m.signal, size: rem(1)) }
            if here { Icon("check", size: rem(0.875), tint: C.mutedText) }
            if Mobile.mirrors(key) {
                Btn(icon: "ellipsis", fill: .ghost, size: .xs, tip: tr("デバイス間同期"), tag: "profile-more:\(key)") {
                    m.layers.close(layer)
                    m.syncSheet(key)
                }
            } else {
                if here {
                    Btn(icon: "monitor-up", fill: .ghost, size: .xs, tip: tr("PC に移譲"), tag: "profile-hand:\(key)") {
                        m.layers.close(layer)
                        m.handSheet()
                    }
                }
                Btn(icon: "pencil", fill: .ghost, size: .xs, tip: tr("名前を変更"), tag: "profile-rename:\(key)") { rename(key, name) }
            }
        }
        .padding(.leading, s(2)).padding(.trailing, s(1))
        .frame(minHeight: rem(2))
        .press("profile:\(key)", label: name, base: here ? C.accent : .clear, active: C.secondaryHover, corner: Round.md, on: here) {
            dismissKeyboard()
            if here { m.layers.close(layer) } else { m.selectProfile(key) }
        }
    }

    private var add: some View { link("profile-add", "plus", tr("プロファイルを追加")) { rename("", "") } }

    private func link(_ tag: String, _ icon: String, _ name: String, _ run: @escaping () -> Void) -> some View {
        HStack(spacing: s(2)) {
            Icon(icon, size: rem(1), tint: C.mutedText)
            Txt(name, lines: 1).wide()
        }
        .padding(.horizontal, s(2))
        .frame(minHeight: rem(2))
        .press(tag, label: name, active: C.secondaryHover, corner: Round.md, run: run)
    }

    private func field(_ icon: String) -> some View {
        HStack(spacing: s(2)) {
            Icon(icon, size: rem(1), tint: icon == "plus" ? C.mutedText : C.accentText)
            Entry(text, tip: tr("プロファイルの名前"), tag: "profile-name", small: true, focus: focus, all: true, leave: save, done: save) { text = $0 }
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

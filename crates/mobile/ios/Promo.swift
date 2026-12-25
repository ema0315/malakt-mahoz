import SwiftUI

extension Mobile {
    func offerAi() {
        promoting = true
        promoteAi()
    }

    func promoteAi() {
        guard promoting, !locked, !base.isEmpty, layers.stack.isEmpty else { return }
        promoting = false
        do { _ = try connections.read(profile) } catch { return }
        guard !mirrored, !base.flag("aiPromoHidden"), window.place.kind != "bot", !Seat(m: self).served().ready else { return }
        layers.dialog("あなただけのボットです") { [self] layer in Promo(m: self, layer: layer) }
    }
}

private struct Promo: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(4)) {
            HStack(spacing: s(3)) {
                Icon("bot", size: s(8), tint: C.primary)
                Quiet("ボットがタスクの追加・管理・更新をしてくれます。", size: Size.SM)
            }
            if let local = m.services().first(where: { $0.selfID == "local" }) {
                PickRow(tag: "ai-promo-local", label: m.called(local), on: picked, badge: local.text("badge"), mark: local.text("mark")) { Seat(m: m).service("local") }
            }
            Foot {
                Btn("二度と表示しない", tag: "ai-promo-never") {
                    m.act("hide_ai_promo", ["on": true])
                    m.layers.close(layer)
                }
                Btn("キャンセル", tag: "ai-promo-cancel") { m.layers.close(layer) }
                Btn("botsを開く", "bot", fill: .primary, tag: "ai-promo-open") {
                    let local = picked
                    m.layers.close(layer)
                    m.openChat("")
                    if local { Seat(m: m, talk: m.talk(m.base.text("mainBotId"))).service("local") }
                }
            }
        }
    }

    private var picked: Bool { Seat(m: m).served().id == "local" }
}

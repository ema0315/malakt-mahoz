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
        layers.dialog("AI で楽々タスク管理") { [self] layer in Promo(m: self, layer: layer) }
    }
}

private struct Promo: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let hidden = m.base.flag("aiPromoHidden")
        VStack(alignment: .leading, spacing: s(4)) {
            HStack(spacing: s(3)) {
                Icon("bot", size: s(8), tint: C.primary)
                Quiet("頼むだけで、AI がタスクの追加・整理・更新をします。", size: Size.SM)
            }
            HStack(spacing: s(2)) {
                Tick(hidden)
                Txt("今後は表示しない")
            }
            .press("ai-promo-never", label: "今後は表示しない", active: .clear, on: hidden) { m.act("hide_ai_promo", ["on": !hidden]) }
            Foot {
                Btn("キャンセル", tag: "ai-promo-cancel") { m.layers.close(layer) }
                Btn("ローカル AI を使う", "server", tag: "ai-promo-local") {
                    m.layers.close(layer)
                    Seat(m: m).service("local")
                    m.openChat("")
                    Seat(m: m, talk: m.talk(m.base.text("mainBotId"))).service("local")
                }
                Btn("bots を開く", "bot", fill: .primary, tag: "ai-promo-open") {
                    m.layers.close(layer)
                    m.openChat("")
                }
            }
        }
    }
}

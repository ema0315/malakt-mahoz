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
        layers.dialog(tr("あなただけのボットです")) { [self] layer in Promo(m: self, layer: layer) }
    }
}

extension Mobile {
    func offerLook() {
        dressing = true
        showLook()
    }

    func showLook() {
        guard dressing, !promoting, !locked, !base.isEmpty, layers.stack.isEmpty else { return }
        dressing = false
        guard !mirrored else { return }
        layers.dialog(tr("見た目を選びましょう"), width: 680, bare: true) { [self] layer in FirstLook(m: self, layer: layer) }
    }
}

private struct FirstLook: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @Environment(\.look) private var look
    @State private var row = Record()

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(4)) {
            Scroll { Themes(m: m, row: row, saves: false).wide().padding(.horizontal, s(4)) }
            Foot { Btn(tr("始める"), fill: .primary, tag: "first-look-done") { m.layers.close(layer) } }.padding(.horizontal, s(4))
        }
        .task(id: m.stamp) {
            do {
                let shown = try await m.read(screen("settings", ["q": ""]))
                row = settingRow(shown, "Themes") ?? [:]
            } catch { if !Task.isCancelled { m.fail(error) } }
        }
    }
}

private struct Promo: View {
    @ObservedObject var m: Mobile
    let layer: DialogLayer
    @Environment(\.look) private var look
    @State private var agents: [String] = []

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(4)) {
            HStack(spacing: s(3)) {
                Icon("bot", size: s(8), tint: C.primary)
                Quiet(tr("ボットがタスクの追加・管理・更新をしてくれます。"), size: Size.SM)
            }
            ForEach(offered, id: \.selfID) { row in
                PickRow(tag: "ai-promo-\(row.selfID)", label: m.called(row), on: picked == row.selfID, mark: Badged(row)) { Seat(m: m).service(row.selfID) }
            }
            Foot {
                Btn(tr("二度と表示しない"), tag: "ai-promo-never") {
                    m.act("hide_ai_promo", ["on": true])
                    m.layers.close(layer)
                }
                Btn(tr("キャンセル"), tag: "ai-promo-cancel") { m.layers.close(layer) }
                Btn(tr("botsを開く"), "bot", fill: .primary, tag: "ai-promo-open") {
                    let chosen = picked
                    m.layers.close(layer)
                    m.openChat("")
                    let seat = Seat(m: m, talk: m.talk(m.base.text("mainBotId")))
                    if chosen == "local" || agents.contains(chosen) && seat.served().id != chosen { seat.service(chosen) }
                }
            }
        }
        .task { await find() }
        .onDisappear { Task { m.showLook() } }
    }

    private var picked: String { Seat(m: m).served().id }

    private var offered: [Record] {
        let services = m.services()
        return (agents + ["local"]).compactMap { id in services.first { $0.selfID == id } }
    }

    private func find() async {
        guard let said = try? await m.send(native("agents_here", ["values": ["pcSecret": m.pcSecret()] as Record])), !Task.isCancelled else { return }
        agents = said["agents"] as? [String] ?? []
        let untouched = m.standard.isEmpty && m.wanted.isEmpty && m.base.obj("seats").obj("bots").isEmpty
        if untouched, let first = agents.first { Seat(m: m).service(first) }
    }
}

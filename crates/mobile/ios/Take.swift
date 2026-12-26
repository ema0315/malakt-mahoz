import SwiftUI

func taking(_ what: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["take": what]) }

extension Mobile {
    func heardOffer() {
        let turn = far.obj("offer").int("turn")
        if turn > 0, turn != offered, writes {
            offered = turn
            takeSheet(turn, far.obj("offer").text("name"))
        } else if turn == 0, !taker.busy {
            offered = 0
            if let layer = taker.layer { layers.close(layer) }
            taker.layer = nil
        }
        if !far.flag("open") {
            triedTaking = 0
        } else if far.flag("taking"), taker.layer == nil, !taker.busy, triedTaking != far.int("opened") {
            triedTaking = far.int("opened")
            taker.finish()
        }
    }

    private func takeSheet(_ turn: Int, _ name: String) {
        taker.fault = ""
        taker.layer = layers.dialog(tr("スマホに移譲"), leave: { false }) { [self] _ in TakeSheet(m: self, taker: taker, turn: turn, name: name) }
    }

    fileprivate func took(_ said: Record) async throws {
        let mirror = profile
        for row in said.rows("connections") { try connections.write(row.text("name"), Connection(row)) }
        for row in said.rows("secrets") { try connections.keepSecret(row.text("name"), row.text("text")) }
        try await passed(said)
        _ = try await send(taking("done"), mirror)
    }
}

@MainActor final class Taker: ObservableObject {
    private unowned let m: Mobile
    var layer: DialogLayer?
    @Published private(set) var busy = false
    @Published private(set) var now: Record = [:]
    @Published fileprivate(set) var fault = ""

    init(_ m: Mobile) { self.m = m }

    func watch() async {
        while busy, !Task.isCancelled {
            if let next = try? await m.send(taking("look")) { now = next }
            try? await Task.sleep(nanoseconds: 200_000_000)
        }
    }

    private func take(_ what: String, _ entries: [String: Any?], _ failed: @escaping (Error) -> Void) {
        guard !busy else { return }
        busy = true
        fault = ""
        now = [:]
        let target = m.profile
        Task {
            do {
                let said = try await m.hear(taking(what, entries))
                if !said.text("profile").isEmpty, target == m.profile, !m.locked {
                    try await m.took(said)
                    layer = nil
                }
                busy = false
            } catch {
                busy = false
                if error is CancellationError { return }
                failed(error)
                if !m.locked { m.heardOffer() }
            }
        }
    }

    func start(_ turn: Int) {
        take("start", ["turn": turn, "secret": m.pcSecret(), "lock": m.lockEnabled]) { self.fault = $0.localizedDescription }
    }

    func finish() {
        take("finish", ["secret": m.pcSecret()]) { self.m.fail($0) }
    }

    func refuse() {
        if let layer { m.layers.close(layer) }
        layer = nil
        m.run { [self] in _ = try await m.send(taking("refuse")) }
    }

    func stop() { m.run { [self] in _ = try await m.send(taking("stop")) } }
}

private struct TakeSheet: View {
    @ObservedObject var m: Mobile
    @ObservedObject var taker: Taker
    let turn: Int
    let name: String
    @Environment(\.look) private var look

    private var state: String {
        if taker.now.isNull("got") { return tr("接続しています") }
        let got = taker.now.int("got")
        return got < 100 ? tr("受信中 {n}%", ["n": got]) : tr("照合しています")
    }

    var body: some View {
        let _ = look
        VStack(spacing: s(3)) {
            Icon("smartphone", size: rem(3), tint: C.mutedText)
            Txt(name, size: Size.LG, align: .center).accessibilityIdentifier("take-profile")
            if taker.busy {
                HStack(spacing: s(2)) {
                    Spinner()
                    Txt(state).accessibilityIdentifier("take-state")
                }
                .task { await taker.watch() }
                Btn(tr("中止", of: "button"), tag: "take-stop") { taker.stop() }
            } else {
                if !taker.fault.isEmpty { Txt(taker.fault, color: C.danger, align: .center).accessibilityIdentifier("fault") }
                Txt(tr("このスマホに移譲しますか？"), align: .center)
                HStack(spacing: s(2)) {
                    Btn(tr("いいえ"), tag: "take-no") { taker.refuse() }
                    Btn(tr("はい"), fill: .primary, tag: "take-yes") { taker.start(turn) }
                }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, s(6))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("take-sheet")
    }
}

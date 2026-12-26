import SwiftUI

func passing(_ what: String, _ entries: [String: Any?] = [:]) -> Record { json(entries).with(["hand": what]) }

extension Mobile {
    func handSheet() {
        let hand = Handing(self)
        layers.dialog(tr("PC に移譲"), leave: { !hand.busy }) { [self] layer in HandSheet(m: self, hand: hand) { [self] in layers.close(layer) } }
    }

    func finishHand() {
        let target = profile
        run { [self] in
            do {
                let said = try await hear(passing("finish", ["secret": pcSecret()]))
                if target == profile, !locked { try await passed(said) }
            } catch {
                if finishing == target { finishing = "" }
                throw error
            }
        }
    }
}

@MainActor private final class Handing: ObservableObject {
    private unowned let m: Mobile
    @Published private(set) var pcs: [Record]?
    @Published private(set) var busy = false
    @Published private(set) var now: Record = [:]
    @Published private(set) var fault = ""

    init(_ m: Mobile) { self.m = m }

    func look() async {
        do { pcs = try await m.send(passing("pcs")).rows("pcs") } catch { if !(error is CancellationError) { m.fail(error) } }
    }

    func watch() async {
        while busy, !Task.isCancelled {
            if let next = try? await m.send(passing("look")) { now = next }
            try? await Task.sleep(nanoseconds: 200_000_000)
        }
    }

    func start(_ pc: String) {
        guard !busy else { return }
        busy = true
        fault = ""
        now = [:]
        let target = m.profile
        Task {
            defer { busy = false }
            do {
                let keys = try m.connections.handed(target, m.services())
                let said = try await m.hear(passing("start", ["to": pc, "name": m.profiles[target] ?? "", "secret": m.pcSecret(), "lock": m.lockEnabled, "keys": keys]))
                if target == m.profile, !m.locked { try await m.passed(said) }
            } catch { if !(error is CancellationError) { fault = error.localizedDescription } }
        }
    }

    func stop() { m.run { [self] in _ = try await m.send(passing("stop")) } }
}

private struct HandSheet: View {
    @ObservedObject var m: Mobile
    @ObservedObject var hand: Handing
    let close: () -> Void
    @Environment(\.look) private var look

    private var state: String {
        if hand.now.flag("asking") { return tr("PC で「はい」を押してください") }
        if hand.now.isNull("got") { return tr("接続しています") }
        let got = hand.now.int("got")
        return got < 100 ? tr("送信中 {n}%", ["n": got]) : tr("照合しています")
    }

    var body: some View {
        let _ = look
        if !m.lockEnabled { NeedsLock(m: m).frame(maxWidth: .infinity).padding(.vertical, s(6)) }
        else if hand.busy { sending.task { await hand.watch() } }
        else {
            VStack(alignment: .leading, spacing: s(2)) {
                if !hand.fault.isEmpty { Txt(hand.fault, color: C.danger).accessibilityIdentifier("fault") }
                if let pcs = hand.pcs {
                    ForEach(pcs, id: \.selfID) { pc in
                        Btn(pc.text("name"), "monitor", tag: "hand-to:\(pc.text("name"))", wide: true) { hand.start(pc.selfID) }
                    }
                    if pcs.isEmpty {
                        Plain(tr("デバイス間同期"), "refresh-cw", tag: "hand-add") { _ in
                            close()
                            m.addPc()
                        }
                    }
                } else { Spinner().frame(maxWidth: .infinity).padding(.vertical, s(6)) }
            }
            .task { await hand.look() }
        }
    }

    private var sending: some View {
        VStack(spacing: s(3)) {
            Icon("monitor-up", size: rem(3), tint: C.mutedText)
            Txt(m.profiles[m.profile] ?? "", size: Size.LG, align: .center)
            HStack(spacing: s(2)) {
                Spinner()
                Txt(state).accessibilityIdentifier("hand-state")
            }
            Btn(tr("中止", of: "button"), tag: "hand-stop") { hand.stop() }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, s(8))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("hand-busy")
    }
}

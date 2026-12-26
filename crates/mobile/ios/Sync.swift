import SwiftUI

@MainActor final class Sync: ObservableObject {
    private unowned let m: Mobile
    @Published var part = "tasks"
    @Published var endpoint = ""
    @Published private(set) var addresses: [String] = []
    @Published private(set) var phase = ""
    @Published private(set) var code = ""
    @Published private(set) var address = ""
    @Published private(set) var changes: [Record] = []
    @Published var choices: [Int: Bool] = [:]
    private var session = 0
    private var poller: Task<Void, Never>?

    init(_ m: Mobile) { self.m = m }

    var conflicts: [Int] { changes.indices.filter { changes[$0].flag("conflict") } }

    var told: String { ["listening": tr("接続を待っています"), "opening": tr("接続しています"), "approving": tr("相手の承認を待っています")][phase] ?? "" }

    func listen() {
        m.run { [self] in
            let turn = session
            let found = try await m.send(pair("addresses")).strings("addresses")
            guard turn == session else { return }
            guard let first = found.first else { throw Failure(tr("Wi-Fi または有線 LAN に接続していません")) }
            if found.count == 1 { try await connect("\(first):0", true) } else { addresses = found }
        }
    }

    func start(_ host: String, _ listen: Bool) { m.run { [self] in try await connect(host, listen) } }

    private func connect(_ host: String, _ listen: Bool) async throws {
        session += 1
        let turn = session
        addresses = []
        phase = listen ? "listening" : "opening"
        let info: Record
        do { info = try await m.send(pair("start", ["selection": part, "address": host, "listen": listen])) } catch {
            if turn == session { cancel() }
            throw error
        }
        guard turn == session else { return }
        address = info.text("address")
        poller = Task {
            do {
                while turn == session {
                    try await Task.sleep(nanoseconds: 300_000_000)
                    let event = try await m.send(pair("poll"))
                    guard turn == session else { break }
                    if event.has("code") {
                        code = event.text("code")
                        phase = "compare"
                    }
                    if event.has("changes") {
                        changes = event.rows("changes")
                        phase = "check"
                        break
                    }
                }
            } catch {
                guard session == turn, !(error is CancellationError) else { return }
                cancel()
                m.fail(error.localizedDescription)
            }
        }
    }

    func approve() {
        m.run { [self] in
            let turn = session
            _ = try await m.send(pair("approve", ["code": code]))
            if turn == session && phase == "compare" { phase = "approving" }
        }
    }

    func apply() {
        m.run { [self] in
            let turn = session
            let picks = conflicts.compactMap { choices[$0] }
            guard picks.count == conflicts.count else { return }
            _ = try await m.send(pair("apply", ["choices": picks]))
            guard turn == session else { return }
            cancel()
            try await m.load()
            m.say(tr("同期しました"))
        }
    }

    func cancel() {
        let running = !phase.isEmpty || !addresses.isEmpty
        session += 1
        poller?.cancel()
        addresses = []
        code = ""
        phase = ""
        address = ""
        changes = []
        choices = [:]
        if running {
            let target = m.profile
            Task { _ = try? await m.send(pair("cancel"), target) }
        }
    }
}

import SwiftUI
import UniformTypeIdentifiers

struct Delayed {
    let n: Int
    let origin: String
    let text: String
    let answer: (String) -> Void
}

func sends(_ text: String) -> Bool { (try? parsed(text))?.text("name") == "fetch" }

@MainActor final class Traffic: ObservableObject {
    unowned let m: Mobile
    private let artifact: String
    private let profile: String
    private let far: Bool
    @Published private(set) var told: Record?
    @Published private(set) var log: [Record] = []
    @Published private(set) var waits: [Delayed] = []

    init(_ m: Mobile, _ artifact: String) {
        self.m = m
        self.artifact = artifact
        profile = m.profile
        far = m.mirrored
    }

    var hosts: [Record] { told?.rows("hosts") ?? [] }
    var certs: [Record] { told?.rows("certs") ?? [] }
    var shown: Bool { !log.isEmpty || !hosts.isEmpty }
    var busy: Bool { log.contains { $0.flag("busy") } }

    func named(_ cert: String) -> String { certs.first { $0.selfID == cert }?.text("name") ?? tr("証明書なし") }
    private func kept(_ cert: String) -> String { "cert.\(profile).\(cert)" }

    private func ask(_ command: String, _ more: Record = [:]) async throws -> Record {
        try await m.send(native("page_net", more.with(["command": command, "artifact": artifact])), profile)
    }

    func look() async throws { told = try await ask("look") }

    func hear(_ text: String, _ answer: @escaping (String) -> Void) async throws { try await go(nil, text, answer) }

    private func go(_ at: Int?, _ text: String, _ answer: @escaping (String) -> Void) async throws {
        let said = try await ask("ask", ["text": text])
        guard said.has("row") else { return answer(said.text("script")) }
        let n = at ?? log.count
        if at == nil { log.append(said.obj("row")) } else { log[n] = said.obj("row") }
        let origin = said.text("origin")
        if !origin.isEmpty {
            waits.append(Delayed(n: n, origin: origin, text: text, answer: answer))
            return
        }
        if said.has("script") { return answer(said.text("script")) }
        let cert = said.text("cert")
        let password = cert.isEmpty || far ? nil : try m.connections.secret(kept(cert))
        let done = try await ask("fetch", json(["text": text, "password": password]))
        log[n] = done.obj("row")
        answer(done.text("script"))
    }

    func decide(_ origin: String, _ allowed: Bool, _ cert: String, only: String? = nil) async throws {
        told = try await ask("decide", json(["origin": origin, "allowed": allowed, "cert": cert.isEmpty ? nil : cert, "only": only]))
        let ready = waits.filter { $0.origin == origin }
        waits.removeAll { $0.origin == origin }
        for wait in ready { m.run { [self] in try await go(wait.n, wait.text, wait.answer) } }
    }

    func forget(_ origin: String) { m.run { [self] in told = try await ask("forget", ["origin": origin]) } }

    func add(_ url: URL, _ password: String) async throws -> String {
        try await m.staged(url) { [self] file in
            let id = try await ask("add_cert", ["path": file.path, "password": password]).selfID
            if !far { try m.connections.keepSecret(kept(id), password) }
            try await look()
            return id
        }
    }

    func remove(_ cert: String) {
        m.run { [self] in
            _ = try await ask("remove_cert", ["cert": cert])
            if !far { try m.connections.keepSecret(kept(cert), nil) }
            try await look()
        }
    }
}

struct TrafficButton: View {
    let m: Mobile
    @ObservedObject var traffic: Traffic

    var body: some View {
        if traffic.shown {
            Btn(icon: "arrow-up-down", fill: .ghost, size: .s, tip: traffic.log.isEmpty ? tr("通信") : tr("通信 {n} 件", ["n": traffic.log.count]), tag: "open-net") {
                m.layers.dialog(tr("通信"), width: u(560)) { _ in Panel(m: m, traffic: traffic) }
            }
            .overlay(alignment: .bottom) { if traffic.busy { Moving().padding(.bottom, 3) } }
        }
    }
}

private struct Moving: View {
    @State private var far = false

    var body: some View {
        Capsule().fill(C.muted).frame(width: s(4), height: 2)
            .overlay(alignment: Look.still ? .center : far ? .trailing : .leading) { Capsule().fill(C.primary).frame(width: s(1.5), height: 2) }
            .clipShape(Capsule())
            .onAppear { if !Look.still { withAnimation(.linear(duration: 0.8).repeatForever(autoreverses: true)) { far = true } } }
            .allowsHitTesting(false)
            .accessibilityIdentifier("net-busy")
    }
}

private struct CertButton: View {
    let m: Mobile
    @ObservedObject var traffic: Traffic
    let chosen: String
    let tag: String
    let add: () -> Void
    let pick: (String) -> Void

    var body: some View {
        Btn(traffic.named(chosen), "file-key", fill: .ghost, size: .s, tip: tr("クライアント証明書"), tag: tag, enabled: m.writes, place: menu)
            .frame(maxWidth: u(180), alignment: .trailing)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func menu(_ at: CGRect) {
        let none = Choice(tr("証明書なし"), "", chosen.isEmpty) { pick("") }
        let rows = traffic.certs.map { cert in Choice(cert.text("name"), "", cert.selfID == chosen) { pick(cert.selfID) } }
        m.layers.menu(at, [none] + rows + [.line, Choice(tr("p12 を追加"), "plus", run: add)])
    }
}

private struct Adding: View {
    @ObservedObject var traffic: Traffic
    let file: URL
    let close: () -> Void
    let done: (String) -> Void
    @State private var password = ""
    @State private var fault = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: s(1)) {
            HStack(spacing: s(2)) {
                Icon("file-key", size: s(4), tint: C.mutedText)
                Txt(file.lastPathComponent, lines: 1).wide()
                RemoveX(tr("やめる", of: "cancel"), tag: "net-cert-cancel", run: close)
            }
            HStack(spacing: s(2)) {
                Entry(password, hint: tr("パスワード"), tag: "net-cert-password", small: true, secret: true, enabled: !busy, done: add) { password = $0 }
                Btn(tr("追加"), fill: .primary, size: .s, tag: "net-cert-add", busy: busy, run: add)
            }
            if !fault.isEmpty { Txt(fault, size: Size.XS, color: C.danger).accessibilityIdentifier("net-cert-error") }
        }
    }

    private func add() {
        guard !busy else { return }
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do { done(try await traffic.add(file, password)) } catch { fault = error.localizedDescription }
        }
    }
}

struct AskBar: View {
    let m: Mobile
    @ObservedObject var traffic: Traffic

    var body: some View {
        if let origin = traffic.waits.first?.origin { Asking(m: m, traffic: traffic, origin: origin).id(origin) }
    }
}

private struct Asking: View {
    let m: Mobile
    @ObservedObject var traffic: Traffic
    let origin: String
    @State private var cert = ""
    @State private var file: URL?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(1)) {
            HStack(spacing: s(2)) {
                Icon("globe-lock", size: s(4))
                Txt(tr("{origin} と通信", ["origin": origin])).wide()
            }
            if let file {
                Adding(traffic: traffic, file: file, close: { self.file = nil }) {
                    cert = $0
                    self.file = nil
                }
            }
            HStack(spacing: s(2)) {
                Spacer(minLength: 0)
                if file == nil { CertButton(m: m, traffic: traffic, chosen: cert, tag: "net-ask-cert", add: pick) { cert = $0 } }
                Btn(tr("許可"), fill: .primary, size: .s, tag: "net-ask-allow", enabled: m.writes) { decide(true) }
                Btn(tr("拒否"), fill: .ghost, size: .s, tag: "net-ask-deny", enabled: m.writes) { decide(false) }
            }
        }
        .padding(.horizontal, s(3)).padding(.vertical, s(1.5))
        .pane(Round.md)
        .padding(s(1))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("net-ask")
    }

    private func pick() { Picker.files(m) { file = $0.first } }
    private func decide(_ allowed: Bool) { m.run { try await traffic.decide(origin, allowed, allowed ? cert : "") } }
}

private struct Panel: View {
    let m: Mobile
    @ObservedObject var traffic: Traffic
    @State private var file: URL?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Limit(high: u(480)) {
            Scroll {
                VStack(alignment: .leading, spacing: s(2)) {
                    Quiet(tr("送り先"))
                    ForEach(traffic.hosts, id: \.selfID) { host($0) }
                    HStack(spacing: 0) {
                        Quiet(tr("証明書")).wide()
                        Btn(icon: "plus", fill: .ghost, size: .s, tip: tr("p12 を追加"), tag: "net-cert-pick", enabled: m.writes) { pick() }
                    }
                    if let file { Adding(traffic: traffic, file: file, close: { self.file = nil }) { _ in self.file = nil } }
                    ForEach(traffic.certs, id: \.selfID) { cert($0) }
                    Quiet(tr("記録"))
                    ForEach(Array(traffic.log.indices.reversed()), id: \.self) { Sent(row: traffic.log[$0], n: $0) }
                }
                .wide()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("net")
    }

    private func pick() { Picker.files(m) { file = $0.first } }

    private func host(_ host: Record) -> some View {
        let origin = host.selfID
        let open = host.flag("allowed")
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Txt(origin).wide()
                if m.writes { RemoveX(tr("許可を取り消す"), tag: "net-forget:\(origin)") { traffic.forget(origin) } }
            }
            HStack(spacing: s(2)) {
                Spacer(minLength: 0)
                CertButton(m: m, traffic: traffic, chosen: host.text("cert"), tag: "net-cert:\(origin)", add: pick) { decide(origin, open, $0, only: "cert") }
                Btn(
                    open ? tr("許可", of: "state") : tr("拒否", of: "state"), fill: .ghost, size: .s, tip: open ? tr("拒否にする") : tr("許可にする"), tag: "net-state:\(origin)", enabled: m.writes,
                    tint: open ? nil : C.danger
                ) { decide(origin, !open, host.text("cert"), only: "allowed") }
            }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .pane(Round.md)
    }

    private func decide(_ origin: String, _ allowed: Bool, _ cert: String, only: String) {
        m.run { try await traffic.decide(origin, allowed, cert, only: only) }
    }

    private func cert(_ cert: Record) -> some View {
        HStack(spacing: s(2)) {
            Icon("file-key", size: s(4), tint: C.mutedText)
            Txt(cert.text("name"), lines: 1).wide()
            if m.writes { RemoveX(tr("証明書を外す"), tag: "net-cert-remove:\(cert.text("name"))") { traffic.remove(cert.selfID) } }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .pane(Round.md)
    }
}

private struct Sent: View {
    let row: Record
    let n: Int
    @State private var open = false
    @Environment(\.look) private var look

    private var lines: [String] {
        let cert = row.text("cert")
        return [row.text("url")] + (cert.isEmpty ? [] : [tr("証明書: {name}", ["name": cert])]) + row.strings("heads")
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: s(2)) {
                Txt(row.text("time"), size: Size.XS, color: C.mutedText, mono: true)
                Txt(row.text("method"), size: Size.XS, mono: true)
                Txt(row.text("url"), lines: 1).wide()
                if !row.text("cert").isEmpty { Icon("file-key", size: rem(0.875), tint: C.mutedText) }
                Txt(row.text("state"), size: Size.XS, color: row.flag("bad") ? C.danger : C.mutedText, mono: true)
            }
            Unfold(open) {
                VStack(alignment: .leading, spacing: s(0.5)) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { Txt($0.element, size: Size.XS, mono: true) }
                    if !row.text("body").isEmpty { Txt(row.text("body"), size: Size.XS, mono: true).padding(s(1)).wide().pane(Round.md) }
                    if !row.text("fault").isEmpty { Txt(row.text("fault"), size: Size.XS, color: C.danger, mono: true) }
                }
                .padding(.top, s(0.5))
            }
        }
        .padding(.horizontal, s(2)).padding(.vertical, s(1))
        .press("net-sent:\(n)", label: "\(row.text("method")) \(row.text("url")) \(row.text("state"))", active: C.secondaryHover, corner: Round.md) { withAnimation(quint(0.2)) { open.toggle() } }
        .pane(Round.md)
    }
}

import UIKit
import WebKit

@MainActor final class Cookies: NSObject, WKHTTPCookieStoreObserver {
    static let shared = Cookies()
    private var running: Task<Void, Never>?
    private var waiting: Task<Void, Never>?
    private var watched: Set<ObjectIdentifier> = []
    private let launch = Int.random(in: 1...Int(Int32.max))

    static func store(_ profile: String) -> WKWebsiteDataStore {
        let hex = Array(profile.dropFirst(3))
        guard #available(iOS 17.0, *), Mobile.mirrors(profile), hex.count == 32 else { return .default() }
        let bytes = stride(from: 0, to: 32, by: 2).compactMap { UInt8(String(hex[$0...$0 + 1]), radix: 16) }
        guard bytes.count == 16 else { return .default() }
        let id = bytes.withUnsafeBytes { UUID(uuid: $0.load(as: uuid_t.self)) }
        return WKWebsiteDataStore(forIdentifier: id)
    }

    func watch(_ store: WKWebsiteDataStore) {
        if watched.isEmpty {
            NotificationCenter.default.addObserver(self, selector: #selector(soon), name: UIApplication.didBecomeActiveNotification, object: nil)
        }
        guard watched.insert(ObjectIdentifier(store)).inserted else { return }
        store.httpCookieStore.add(self)
    }

    nonisolated func cookiesDidChange(in cookieStore: WKHTTPCookieStore) {
        Task { @MainActor in self.soon() }
    }

    @objc private func soon() {
        waiting?.cancel()
        waiting = Task {
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            if !Task.isCancelled { await sync() }
        }
    }

    func sync() async {
        let before = running
        let next = Task {
            await before?.value
            let m = Mobile.shared
            do { try await swap(m) } catch {
                if !(error is CancellationError) && !(error is Away) { m.fail(error) }
            }
        }
        running = next
        await next.value
    }

    private func swap(_ m: Mobile) async throws {
        let target = m.profile
        func ready() -> Bool { m.profile == target && m.mirrored && m.writes && !m.locked && m.far.flag("open") }
        guard #available(iOS 17.0, *), ready() else { return }
        let data = Cookies.store(target)
        _ = await data.dataRecords(ofTypes: [WKWebsiteDataTypeCookies])
        let store = data.httpCookieStore
        let before = await store.allCookies()
        let here = before.map(row)
        guard ready() else { return }
        let said = try await m.send(distant("cookies", ["cookies": here, "run": launch]), target)
        guard ready() else { return }
        let current = await store.allCookies()
        func untouched(_ row: Record) -> Bool { state(before, row) == state(current, row) }
        for gone in said.rows("delete") where untouched(gone) {
            for cookie in current where same(cookie, gone) { await store.deleteCookie(cookie) }
        }
        let set = said.rows("set").filter(untouched)
        for one in set {
            if let cookie = made(one) { await store.setCookie(cookie) }
        }
        let now = await store.allCookies()
        let lost = set.filter { one in !now.contains { same($0, one) && $0.value == one.text("value") } }
        var base = said.obj("base")
        base["marks"] = base.rows("marks").filter { mark in !lost.contains { key($0) == key(mark) } }
        guard ready() else { return }
        let applied = now.filter { held in set.contains { same(held, $0) } }.map(row)
        _ = try await m.send(distant("cookies_kept", ["base": base, "applied": applied]), target)
    }

    private func key(_ row: Record) -> [String] { [row.text("domain"), row.text("path"), row.text("name")] }

    private func same(_ cookie: HTTPCookie, _ row: Record) -> Bool { [cookie.domain, cookie.path, cookie.name] == key(row) }

    private func state(_ cookies: [HTTPCookie], _ row: Record) -> [String]? {
        cookies.first { same($0, row) }.map {
            [$0.value, "\($0.expiresDate?.timeIntervalSince1970 ?? -1)", "\($0.isSecure)", "\($0.isHTTPOnly)", $0.sameSitePolicy?.rawValue ?? ""]
        }
    }

    private func row(_ cookie: HTTPCookie) -> Record {
        let policy = cookie.sameSitePolicy?.rawValue.lowercased() ?? ""
        return json([
            "name": cookie.name, "value": cookie.value, "domain": cookie.domain, "path": cookie.path,
            "expires": cookie.expiresDate.map { Int($0.timeIntervalSince1970) }, "secure": cookie.isSecure, "http": cookie.isHTTPOnly, "same": policy,
        ])
    }

    private func made(_ row: Record) -> HTTPCookie? {
        var parts: [HTTPCookiePropertyKey: Any] = [.name: row.text("name"), .value: row.text("value"), .domain: row.text("domain"), .path: row.text("path")]
        if !row.isNull("expires") { parts[.expires] = Date(timeIntervalSince1970: row.num("expires")) }
        if row.flag("secure") { parts[.secure] = "TRUE" }
        if row.flag("http") { parts[HTTPCookiePropertyKey("HttpOnly")] = "TRUE" }
        if row.text("same") == "lax" { parts[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteLax }
        if row.text("same") == "strict" { parts[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteStrict }
        return HTTPCookie(properties: parts)
    }
}

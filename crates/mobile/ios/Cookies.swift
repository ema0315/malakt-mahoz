import WebKit

@MainActor enum Cookies {
    static func store(_ profile: String) -> WKWebsiteDataStore {
        let hex = Array(profile.dropFirst(3))
        guard #available(iOS 17.0, *), Mobile.mirrors(profile), hex.count == 32 else { return .default() }
        let bytes = stride(from: 0, to: 32, by: 2).compactMap { UInt8(String(hex[$0...$0 + 1]), radix: 16) }
        guard bytes.count == 16 else { return .default() }
        let id = bytes.withUnsafeBytes { UUID(uuid: $0.load(as: uuid_t.self)) }
        return WKWebsiteDataStore(forIdentifier: id)
    }
}

import Foundation

enum Rust {
    static func call(_ path: String, _ request: Record) throws -> Record {
        let input = line(request)
        guard let raw = malakt_call(path, input) else { throw Failure("データを開けません") }
        defer { malakt_free(raw) }
        let answer = try parsed(String(cString: raw))
        if answer.has("error") { throw Failure(answer.text("error")) }
        return answer
    }

    static func later(_ path: String, _ request: Record) async throws -> Record {
        try await withCheckedThrowingContinuation { (next: CheckedContinuation<Record, Error>) in
            DispatchQueue.global(qos: .userInitiated).async { next.resume(with: Result { try call(path, request) }) }
        }
    }

    static func stopHttp() { malakt_stop_http() }
    static func holdHttp(_ on: Bool) { malakt_hold_http(on) }
}

enum Folder {
    static var documents: URL { FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0] }
    static var support: URL { FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0] }
    static var cache: URL { FileManager.default.temporaryDirectory }

    static func fresh() throws -> URL {
        let made = cache.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: made, withIntermediateDirectories: true)
        return made
    }

    static func remove(_ url: URL) { try? FileManager.default.removeItem(at: url) }
}

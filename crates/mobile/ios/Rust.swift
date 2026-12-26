import Foundation

enum Rust {
    static func call(_ path: String, _ request: Record) throws -> Record {
        let input = line(request)
        guard let raw = malakt_call(path, input) else { throw Failure(tr("データを開けません")) }
        defer { malakt_free(raw) }
        let answer = try parsed(String(cString: raw))
        if answer.has("error") {
            let why = answer.text("error")
            if answer.flag("away") { throw Away(message: why) }
            throw Failure(why)
        }
        return answer
    }

    static func later(_ path: String, _ request: Record) async throws -> Record {
        try await withCheckedThrowingContinuation { (next: CheckedContinuation<Record, Error>) in
            DispatchQueue.global(qos: .userInitiated).async { next.resume(with: Result { try told(path, request) }) }
        }
    }

    private static func told(_ path: String, _ request: Record) throws -> Record {
        let said = try call(path, request)
        if !path.isEmpty { Art.gather(path, said) }
        return said
    }

    static func hear(_ path: String, _ request: Record) async throws -> Record {
        let ear = Ear()
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { next in
                ear.wait(next)
                DispatchQueue.global(qos: .userInitiated).async { ear.end(Result { try told(path, request) }) }
            }
        } onCancel: { ear.end(.failure(CancellationError())) }
    }

    static func stopHttp() { malakt_stop_http() }
    static func holdHttp(_ on: Bool) { malakt_hold_http(on) }
}

private final class Ear: @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: CheckedContinuation<Record, Error>?
    private var ended = false

    func wait(_ next: CheckedContinuation<Record, Error>) {
        lock.lock()
        let late = ended
        if !late { waiting = next }
        lock.unlock()
        if late { next.resume(throwing: CancellationError()) }
    }

    func end(_ result: Result<Record, Error>) {
        lock.lock()
        let next = waiting
        waiting = nil
        ended = true
        lock.unlock()
        next?.resume(with: result)
    }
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

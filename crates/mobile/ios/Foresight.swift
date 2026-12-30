import SwiftUI
#if canImport(FoundationModels)
import FoundationModels
#endif

struct Talked: Equatable {
    struct Line: Equatable {
        let id: String
        let mine: Bool
        let text: String
    }

    var thread = ""
    var lines: [Line] = []
}

@MainActor final class Foresight: ObservableObject {
    @Published private(set) var text = ""
    @Published private(set) var lines: [Talked.Line] = []
    private var done = ""

    #if NAVIGATION_TEST
    static var stand = ProcessInfo.processInfo.environment["MALAKT_FINGER_NEXT"]
    #endif

    func forget() {
        done = ""
        text = ""
        lines = []
    }

    func look(_ rows: [Record]) async {
        let numbered = rows.filter { ["me", "bot"].contains($0.text("kind")) }.enumerated().suffix(8)
        let heard = numbered.map { place, row in
            Talked.Line(id: row.has("at") ? "\(row.int("at", -1))" : "new\(place)", mine: row.text("kind") == "me", text: row.text("text"))
        }.filter { !$0.text.isEmpty }
        if lines != heard { lines = heard }
        let latest = numbered.map(\.element)
        let said = latest.map { json(["kind": $0.text("kind"), "text": $0.text("text")]) }
        let ask = (try? Rust.call("", json(["suggest": "next", "rows": Array(said)]))) ?? [:]
        let prompt = ask.text("prompt")
        if prompt == done { return }
        done = ""
        text = ""
        guard !prompt.isEmpty, let written = await Foresight.write(ask.text("instructions"), prompt), !Task.isCancelled else { return }
        done = prompt
        text = (try? Rust.call("", json(["suggest": "offered", "text": written])))?.text("next") ?? ""
    }

    private static func write(_ instructions: String, _ prompt: String) async -> String? {
        #if NAVIGATION_TEST
        return stand
        #else
        #if canImport(FoundationModels)
        if #available(iOS 26.0, *) {
            let model = SystemLanguageModel.default
            guard model.isAvailable, model.supportsLocale(Locale.current) else { return nil }
            let session = LanguageModelSession(instructions: instructions)
            return try? await session.respond(to: prompt).content
        }
        #endif
        return nil
        #endif
    }
}

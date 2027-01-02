import AppKit
import NaturalLanguage
import SwiftUI
// https://developer.apple.com/documentation/translation/translationsession
// https://developer.apple.com/documentation/swiftui/view/translationtask(_:action:)
import Translation

public typealias Answered = @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> Void

private struct Asked: Decodable {
    let texts: [String]
    let to: String
}

private func answer(_ context: UnsafeMutableRawPointer, _ done: Answered, _ object: [String: Any]) {
    let data = (try? JSONSerialization.data(withJSONObject: object)) ?? Data("{}".utf8)
    String(decoding: data, as: UTF8.self).withCString { done(context, $0) }
}

@available(macOS 15.0, *)
private struct Translator: View {
    let texts: [String]
    let configuration: TranslationSession.Configuration
    let finish: @MainActor (Result<[String], Error>) -> Void

    var body: some View {
        Color.clear.frame(width: 1, height: 1).translationTask(configuration) { session in
            do {
                let done = try await session.translations(from: texts.map { TranslationSession.Request(sourceText: $0) })
                await finish(.success(done.map(\.targetText)))
            } catch {
                await finish(.failure(error))
            }
        }
    }
}

@available(macOS 15.0, *)
@MainActor private func translate(_ asked: Asked, _ context: UnsafeMutableRawPointer, _ done: Answered) {
    guard let content = (NSApp.keyWindow ?? NSApp.mainWindow)?.contentView else {
        return answer(context, done, ["error": "no window"])
    }
    let recognizer = NLLanguageRecognizer()
    recognizer.processString(asked.texts.joined(separator: "\n"))
    let from = recognizer.dominantLanguage.map { Locale.Language(identifier: $0.rawValue) }
    let configuration = TranslationSession.Configuration(source: from, target: Locale.Language(identifier: asked.to))
    let host = NSHostingView(rootView: AnyView(EmptyView()))
    host.frame = NSRect(x: 0, y: 0, width: 1, height: 1)
    var answered = false
    host.rootView = AnyView(Translator(texts: asked.texts, configuration: configuration) { result in
        guard !answered else { return }
        answered = true
        switch result {
        case .success(let texts): answer(context, done, ["texts": texts])
        case .failure(let error): answer(context, done, ["error": error.localizedDescription])
        }
        DispatchQueue.main.async {
            host.rootView = AnyView(EmptyView())
            host.removeFromSuperview()
        }
    })
    content.addSubview(host)
}

@_cdecl("malakt_translate_available")
public func translateAvailable() -> Bool {
    if #available(macOS 15.0, *) { return true }
    return false
}

@_cdecl("malakt_translate")
public func translateTexts(_ request: UnsafePointer<CChar>, _ context: UnsafeMutableRawPointer, _ done: Answered) {
    let data = Data(String(cString: request).utf8)
    guard #available(macOS 15.0, *), let asked = try? JSONDecoder().decode(Asked.self, from: data) else {
        return answer(context, done, ["error": "bad request"])
    }
    MainActor.assumeIsolated { translate(asked, context, done) }
}

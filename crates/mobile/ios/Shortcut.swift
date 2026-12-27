import AppIntents
import SwiftUI
import UIKit

private var noPc: String { tr("PC につながっていません。PC で Malakt Mahoz を開いてから、もう一度実行してください") }
private var shut: String { tr("ロック中です。Malakt Mahoz を開いてロックを解除してください") }

extension Failure: CustomLocalizedStringResourceConvertible {
    var localizedStringResource: LocalizedStringResource { "\(message)" }
}

struct BotChoice: AppEntity {
    static var typeDisplayRepresentation: TypeDisplayRepresentation = "bot"
    static var defaultQuery = BotChoices()

    let id: String
    let name: String

    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

struct BotChoices: EntityQuery {
    @MainActor func entities(for identifiers: [String]) async throws -> [BotChoice] {
        let known = (try? await Mobile.shared.choices()) ?? []
        return identifiers.map { id in known.first { $0.id == id } ?? BotChoice(id: id, name: "bot") }
    }

    @MainActor func suggestedEntities() async throws -> [BotChoice] { try await Mobile.shared.choices() }
}

@available(iOS 16.4, *)
struct AskBot: AppIntent {
    static var title: LocalizedStringResource = "bot に送る"
    static var description = IntentDescription("bot に文を送り、返事を受け取ります。")
    static var authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @available(iOS 26.0, *)
    static let supportedModes: IntentModes = [.background, .foreground(.dynamic)]

    @Parameter(title: "bot") var bot: BotChoice
    @Parameter(title: "文") var text: String

    static var parameterSummary: some ParameterSummary { Summary("\(\.$bot) に \(\.$text) を送る") }

    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<String> {
        let reply = try await Mobile.shared.errand(bot.id, text) { why in
            let dialog = IntentDialog(stringLiteral: why)
            if #available(iOS 26.0, *) { try await continueInForeground(dialog, alwaysConfirm: false) } else {
                try await requestToContinueInForeground(dialog)
            }
        }
        return .result(value: reply)
    }
}

@available(iOS 16.4, *)
extension AskBot: ForegroundContinuableIntent {}

extension Mobile {
    static let shared = Mobile()

    func choices() async throws -> [BotChoice] {
        lockIfIdle()
        guard !locked else { throw Failure(shut) }
        if shell.isEmpty { try await load() }
        return shell.rows("bots").map { BotChoice(id: $0.selfID, name: $0.text("name")) }
    }

    func errand(_ bot: String, _ text: String, within seconds: Double = 22, front: (String) async throws -> Void) async throws -> String {
        let until = Date().addingTimeInterval(seconds)
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { throw Failure(tr("送る文がありません")) }
        lockIfIdle()
        if locked { try await unlocked(front) }
        if mirrored { try await joinedPc() }
        guard try await choices().contains(where: { $0.id == bot }) else { throw Failure(tr("bot が見つかりません。ショートカットで bot を選び直してください")) }
        let talk = Talk(self, bot)
        let key = "shortcut-\(UUID().uuidString).\(bot)"
        talks[key] = talk
        talk.deliver(text)
        while talk.running, talk.asks == nil, Date() < until { try? await Task.sleep(nanoseconds: 100_000_000) }
        if talk.running {
            let why = talk.asks == nil ? tr("返事に時間がかかっています。アプリで続けます") : tr("bot が許可を待っています。アプリで確認してください")
            do { try await front(why) } catch {
                leave(talk, key, text)
                throw Failure(talk.asks == nil ? tr("返事に時間がかかっています。アプリの会話で確認してください") : why)
            }
            while talk.running, talk.id.isEmpty { try await Task.sleep(nanoseconds: 100_000_000) }
            if !locked, !talk.id.isEmpty {
                if talks["\(window.key).\(bot)"]?.running == true { addWindow() }
                openChat(bot, talk.id)
            }
            while talk.running { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        return try answered(talk, key)
    }

    private func unlocked(_ front: (String) async throws -> Void) async throws {
        do { try await front(tr("ロックを解除して続けます")) } catch { throw Failure(shut) }
        let until = Date().addingTimeInterval(60)
        while locked, Date() < until { try await Task.sleep(nanoseconds: 100_000_000) }
        if locked { throw Failure(shut) }
    }

    private func joinedPc() async throws {
        let target = profile
        let until = Date().addingTimeInterval(10)
        var news = try await send(distant("open", ["secret": pcSecret(), "lock": true]), target)
        while !news.flag("open"), news.text("state") != "refused", Date() < until {
            try await Task.sleep(nanoseconds: 200_000_000)
            news = try await send(distant("info"), target)
        }
        guard news.flag("open") else { throw Failure(news.text("why").isEmpty ? noPc : news.text("why")) }
    }

    private func answered(_ talk: Talk, _ key: String) throws -> String {
        guard talk.fault.isEmpty else { throw Failure(talk.fault) }
        if talks[key] === talk { talks[key] = nil }
        guard talk.failed.isEmpty else { throw Failure(talk.failed) }
        guard let reply = talk.history.last(where: { $0.text("kind") == "bot" }) else { throw Failure(mirrored ? noPc : tr("返事がありません")) }
        return reply.text("text")
    }

    private func leave(_ talk: Talk, _ key: String, _ text: String) {
        talk.keepDraft(text)
        keep()
        let app = UIApplication.shared
        var more = UIBackgroundTaskIdentifier.invalid
        more = app.beginBackgroundTask {
            app.endBackgroundTask(more)
            more = .invalid
        }
        Task {
            while talk.running { try? await Task.sleep(nanoseconds: 100_000_000) }
            if talk.fault.isEmpty, !talk.history.isEmpty {
                talk.dropDraft()
                keep()
                if talks[key] === talk { talks[key] = nil }
            }
            app.endBackgroundTask(more)
            more = .invalid
        }
    }
}

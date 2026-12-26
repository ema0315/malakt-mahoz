import Foundation

struct Answer: Equatable {
    let task: String
    let comment: String
    let bot: String
}

extension Mobile {
    func answering(_ id: String) -> [Record] {
        let own = answers.filter { $0.task == id }.map(\.bot)
        let there = mirrored ? far.obj("autos").rows("answering").filter { $0.text("task") == id }.map { $0.text("bot") } : []
        return (own + there).compactMap { bot($0) }
    }

    func said(_ id: String, _ done: Record) {
        arrange(id, comment: true)
        for bot in done.strings("calls") { answer(Answer(task: id, comment: done.selfID, bot: bot)) }
    }

    func answer(_ one: Answer) {
        guard !answers.contains(one) else { return }
        let target = profile
        answers.append(one)
        Task {
            defer { if target == profile { answers.removeAll { $0 == one } } }
            do {
                let talk = talk(one.bot)
                let served = talk.served()
                guard let config = served.config else { throw Failure(tr("{name} の接続を設定してください", ["name": served.name])) }
                _ = try await send(native("answer", ["comment": one.comment, "bot": one.bot, "values": talk.fields(served, config)]), target)
                guard target == profile, !locked else { return }
                try await load()
            } catch {
                if target == profile && !(error is CancellationError) { fail(error) }
            }
        }
    }
}

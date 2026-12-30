import ActivityKit
import AVFoundation
import SwiftUI
import UIKit

@available(iOS 17.0, *)
@MainActor final class Live {
    static let shared = Live()

    private struct Shown {
        let talk: Talk
        let activity: Activity<BotActivity>
        var said: BotActivity.ContentState
        var renews: Date
    }

    private var shows: [Shown] = []
    private var loop: Task<Void, Never>?
    private var player: AVAudioPlayer?

    func follow(_ talk: Talk, _ face: Record, fail: (Error) -> Void) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled, UIApplication.shared.applicationState == .active,
              !shows.contains(where: { $0.talk === talk })
        else { return }
        let attributes = BotActivity(name: face.text("name"), face: picture(face), stopped: tr("更新停止"), reopen: tr("アプリを開くと更新"))
        let first = state(talk)
        do {
            let activity = try Activity.request(attributes: attributes, content: content(first))
            shows.append(Shown(talk: talk, activity: activity, said: first, renews: Date().addingTimeInterval(20)))
            try stayAwake()
        } catch { fail(error) }
        watch()
    }

    func renew() {
        for at in shows.indices { shows[at].renews = .distantPast }
        Task { await turn() }
    }

    func tidy() {
        let kept = Set(shows.map(\.activity.id))
        for activity in Activity<BotActivity>.activities where !kept.contains(activity.id) {
            Task { await activity.end(nil, dismissalPolicy: .immediate) }
        }
    }

    private func watch() {
        guard loop == nil else { return }
        loop = Task {
            while !shows.isEmpty {
                await turn()
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
            player?.stop()
            player = nil
            loop = nil
        }
    }

    private func turn() async {
        for shown in shows {
            let next = state(shown.talk)
            let away = UIApplication.shared.applicationState != .active
            let told = away && next.phase != shown.said.phase && next.phase != .running
            let alert = told ? AlertConfiguration(title: text(shown.activity.attributes.name), body: text(next.line), sound: .default) : nil
            if !next.phase.working {
                if let alert { await shown.activity.update(content(next), alertConfiguration: alert) }
                await shown.activity.end(content(next), dismissalPolicy: away ? .default : .immediate)
                shows.removeAll { $0.activity.id == shown.activity.id }
            } else if shown.activity.activityState == .dismissed {
                shows.removeAll { $0.activity.id == shown.activity.id }
            } else if next != shown.said || Date() >= shown.renews {
                await shown.activity.update(content(next), alertConfiguration: alert)
                if let at = shows.firstIndex(where: { $0.activity.id == shown.activity.id }) {
                    shows[at].said = next
                    shows[at].renews = Date().addingTimeInterval(20)
                }
            }
        }
        if !shows.isEmpty, player?.isPlaying == false { player?.play() }
    }

    private func text(_ words: String) -> LocalizedStringResource { LocalizedStringResource(String.LocalizationValue(words)) }

    private func content(_ state: BotActivity.ContentState) -> ActivityContent<BotActivity.ContentState> {
        ActivityContent(state: state, staleDate: state.phase.working ? Date().addingTimeInterval(60) : nil)
    }

    private func state(_ talk: Talk) -> BotActivity.ContentState {
        let phase: BotActivity.Phase = talk.working ? (talk.asks == nil ? .running : .asking) : (talk.fault.isEmpty && talk.failed.isEmpty ? .done : .failed)
        let label: String
        let line: String
        switch phase {
        case .running:
            label = tr("作業中")
            let doing = talk.doing.components(separatedBy: ": ")[0]
            line = doing.isEmpty ? tr("考え中") : doing
        case .asking: (label, line) = (tr("確認待ち"), tr("確認が必要"))
        case .done: (label, line) = (tr("完了"), tr("返事があります"))
        case .failed: (label, line) = (tr("失敗"), tr("アプリを開いて確認"))
        }
        let seconds = phase.working ? 0 : max(0, Int(Date().timeIntervalSince(talk.since)))
        return BotActivity.ContentState(phase: phase, label: label, line: line, since: talk.since, took: String(format: "%d:%02d", seconds / 60, seconds % 60))
    }

    private func picture(_ face: Record) -> Data {
        let renderer = ImageRenderer(content: Face(face.merged(["main": false]), 44))
        let photo = face.text("icon").hasPrefix("custom")
        for (scale, quality) in [(2.0, 0.6), (1.5, 0.6), (1.0, 0.5)] {
            renderer.scale = scale
            let data = photo ? renderer.uiImage?.jpegData(compressionQuality: quality) : renderer.uiImage?.pngData()
            if let data, data.count <= 2400 { return data }
        }
        return Data()
    }

    private func stayAwake() throws {
        if player == nil {
            try AVAudioSession.sharedInstance().setCategory(.playback, options: [.mixWithOthers])
            let next = try AVAudioPlayer(data: Live.silence)
            next.numberOfLoops = -1
            player = next
        }
        player?.play()
    }

    private static let silence: Data = {
        let samples = 8000
        var data = Data()
        func put(_ text: String) { data.append(contentsOf: text.utf8) }
        func number<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        put("RIFF")
        number(UInt32(36 + samples * 2))
        put("WAVEfmt ")
        number(UInt32(16))
        number(UInt16(1))
        number(UInt16(1))
        number(UInt32(samples))
        number(UInt32(samples * 2))
        number(UInt16(2))
        number(UInt16(16))
        put("data")
        number(UInt32(samples * 2))
        data.append(Data(count: samples * 2))
        return data
    }()
}

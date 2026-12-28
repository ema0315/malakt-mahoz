import AVFoundation
import Foundation
import UserNotifications

final class Bell: NSObject, UNUserNotificationCenterDelegate {
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notice: UNNotification, withCompletionHandler show: @escaping (UNNotificationPresentationOptions) -> Void
    ) { show(Alerts.presents(notice.request.identifier)) }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive answer: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void
    ) {
        let at = Alerts.told(answer.notification.request.identifier)
        Task { @MainActor in
            if let at { Mobile.shared.opens(at.profile, at.id) }
            done()
        }
    }
}

enum Alerts {
    static func presents(_ id: String) -> UNNotificationPresentationOptions { id.contains(".clock-") ? [] : [.banner, .list, .sound] }

    static func told(_ id: String) -> (profile: String, id: String)? {
        let parts = id.split(separator: ".").map(String.init)
        return parts.count == 3 && parts[0] == "news" ? (parts[1], parts[2]) : nil
    }

    static func tell(_ target: String, _ rows: [Record]) async throws {
        guard !rows.isEmpty, await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .authorized else { return }
        for row in rows {
            let body = UNMutableNotificationContent()
            body.title = row.text("title")
            body.body = row.text("body")
            body.sound = .default
            try await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "news.\(target).\(row.selfID)", content: body, trigger: nil))
        }
    }

    static func allow() async throws -> Bool {
        #if NAVIGATION_TEST
        return await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .authorized
        #else
        return try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
        #endif
    }

    private static func sounds() throws -> URL {
        let folder = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0].appendingPathComponent("Sounds", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    static func sound(_ target: String, _ name: String) throws -> URL { try sounds().appendingPathComponent("\(target).\(name).caf") }

    static func voice(_ target: String, _ row: Record) -> UNNotificationSound? {
        guard row.has("sound") else { return .default }
        guard !row.text("sound").isEmpty else { return nil }
        guard let file = try? sound(target, row.text("sound")), FileManager.default.fileExists(atPath: file.path) else { return .default }
        return UNNotificationSound(named: UNNotificationSoundName(file.lastPathComponent))
    }

    static func convert(_ from: URL, _ to: URL) throws {
        let source = try AVAudioFile(forReading: from)
        let format = source.processingFormat
        let made = try AVAudioFile(forWriting: to, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: format.sampleRate, AVNumberOfChannelsKey: format.channelCount,
            AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
        ])
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 65_536) else { throw CocoaError(.fileWriteUnknown) }
        var left = min(source.length, AVAudioFramePosition(format.sampleRate * 10))
        while left > 0 {
            try source.read(into: buffer, frameCount: AVAudioFrameCount(min(left, 65_536)))
            if buffer.frameLength == 0 { break }
            try made.write(from: buffer)
            left -= AVAudioFramePosition(buffer.frameLength)
        }
    }

    static func apply(_ target: String, _ rows: [Record]) async throws {
        let center = UNUserNotificationCenter.current()
        let lead = "alert.\(target)."
        let before = await center.pendingNotificationRequests().map(\.identifier).filter { $0.hasPrefix(lead) }
        var current = Set<String>()
        for row in rows {
            guard let seconds = Double(row.text("at")) else { continue }
            let date = Date(timeIntervalSince1970: seconds)
            guard date > Date() else { continue }
            let body = UNMutableNotificationContent()
            body.title = row.text("title")
            body.sound = voice(target, row)
            let parts = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: date)
            let id = lead + row.selfID
            try await center.add(UNNotificationRequest(identifier: id, content: body, trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)))
            current.insert(id)
        }
        center.removePendingNotificationRequests(withIdentifiers: before.filter { !current.contains($0) })
        let used = Set(try rows.map { try sound(target, $0.text("sound")).lastPathComponent })
        let folder = try sounds()
        for name in try FileManager.default.contentsOfDirectory(atPath: folder.path) where name.hasPrefix("\(target).") && !used.contains(name) {
            Folder.remove(folder.appendingPathComponent(name))
        }
    }
}

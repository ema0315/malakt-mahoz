import Foundation
import UserNotifications

enum Alerts {
    static func allow() async throws -> Bool {
        try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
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
            body.sound = .default
            let parts = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: date)
            let id = lead + row.selfID
            try await center.add(UNNotificationRequest(identifier: id, content: body, trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)))
            current.insert(id)
        }
        center.removePendingNotificationRequests(withIdentifiers: before.filter { !current.contains($0) })
    }
}

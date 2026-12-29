import Foundation
import UserNotifications

/// Sends a native macOS user notification using `UNUserNotificationCenter` when running
/// inside a real `.app` bundle (so macOS displays Voxi's own icon instead of Script Editor's).
/// Returns `1` if dispatched via `UNUserNotificationCenter`, or `0` to fall back to `osascript`
/// when running unbundled (e.g. `target/debug/Voxi` during `tauri dev`).
public func voxiSendNotificationImpl(
    titleRaw: UnsafePointer<CChar>?,
    bodyRaw: UnsafePointer<CChar>?
) -> Int32 {
    guard Bundle.main.bundleIdentifier != nil,
          Bundle.main.bundleURL.pathExtension == "app"
    else {
        return 0
    }
    let title = titleRaw.map { String(cString: $0) } ?? ""
    let body = bodyRaw.map { String(cString: $0) } ?? ""
    guard !title.isEmpty || !body.isEmpty else {
        return 1
    }

    let center = UNUserNotificationCenter.current()
    let deliver = {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        let req = UNNotificationRequest(
            identifier: "voxi-\(UUID().uuidString)",
            content: content,
            trigger: nil
        )
        center.add(req, withCompletionHandler: nil)
    }

    center.getNotificationSettings { settings in
        switch settings.authorizationStatus {
        case .authorized, .provisional:
            deliver()
        case .notDetermined:
            center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
                if granted {
                    deliver()
                }
            }
        default:
            break
        }
    }
    return 1
}

import EventKit
import Foundation

private final class CalendarFetchOutcome: @unchecked Sendable {
    var json: String = "[]"
    var error: String?
    var ok: Int32 = 0
}

private struct CalendarAttendeeDTO: Encodable {
    let name: String
    let email: String?
}

private struct CalendarEventDTO: Encodable {
    let uid: String
    let title: String
    let start_ms: Int64
    let end_ms: Int64
    let calendar_name: String
    let attendees: [CalendarAttendeeDTO]
    let notes_preview: String?
    let location: String?
    let is_all_day: Bool
}

public func voxiCalendarFetchEventsImpl(
    fromMs: Int64,
    toMs: Int64,
    requestAccess: Int32,
    outJson: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?,
    outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    outJson?.pointee = nil
    outError?.pointee = nil

    let store = EKEventStore()
    let status = EKEventStore.authorizationStatus(for: .event)
    let authorized: Bool
    if status == .fullAccess {
        authorized = true
    } else if status == .notDetermined && requestAccess != 0 {
        let outcome = CalendarFetchOutcome()
        let sem = DispatchSemaphore(value: 0)
        store.requestFullAccessToEvents { granted, err in
            outcome.ok = granted ? 1 : 0
            outcome.error = err?.localizedDescription
            sem.signal()
        }
        let waitRes = sem.wait(timeout: .now() + .seconds(15))
        if waitRes == .timedOut {
            outError?.pointee = strdup("Calendar permission request timed out.")
            return -3
        }
        authorized = outcome.ok == 1
        if !authorized, let errMsg = outcome.error {
            outError?.pointee = strdup(errMsg)
            return -2
        }
    } else {
        authorized = false
    }

    guard authorized else {
        outJson?.pointee = strdup("[]")
        return 0
    }

    let startDate = Date(timeIntervalSince1970: Double(fromMs) / 1000.0)
    let endDate = Date(timeIntervalSince1970: Double(toMs) / 1000.0)
    let predicate = store.predicateForEvents(withStart: startDate, end: endDate, calendars: nil)
    let events = store.events(matching: predicate)

    let dtos: [CalendarEventDTO] = events.compactMap { ev in
        guard let title = ev.title?.trimmingCharacters(in: .whitespacesAndNewlines), !title.isEmpty else {
            return nil
        }
        let uid = (ev.calendarItemExternalIdentifier ?? ev.eventIdentifier ?? "\(title)-\(Int64(ev.startDate.timeIntervalSince1970))")
        let attendees: [CalendarAttendeeDTO] = (ev.attendees ?? []).compactMap { participant in
            let urlStr = participant.url.absoluteString
            let email = urlStr.lowercased().hasPrefix("mailto:")
                ? String(urlStr.dropFirst(7)).trimmingCharacters(in: .whitespacesAndNewlines)
                : nil
            let rawName = participant.name?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let name = !rawName.isEmpty ? rawName : (email ?? "")
            guard !name.isEmpty else { return nil }
            return CalendarAttendeeDTO(name: name, email: email?.isEmpty == true ? nil : email)
        }
        let notesPreview: String? = ev.notes.flatMap { raw in
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { return nil }
            return String(trimmed.prefix(400))
        }
        let location: String? = ev.location.flatMap { raw in
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            return trimmed.isEmpty ? nil : trimmed
        }
        return CalendarEventDTO(
            uid: uid,
            title: title,
            start_ms: Int64((ev.startDate.timeIntervalSince1970 * 1000.0).rounded()),
            end_ms: Int64((ev.endDate.timeIntervalSince1970 * 1000.0).rounded()),
            calendar_name: ev.calendar?.title ?? "Calendar",
            attendees: attendees,
            notes_preview: notesPreview,
            location: location,
            is_all_day: ev.isAllDay
        )
    }

    do {
        let data = try JSONEncoder().encode(dtos)
        let jsonStr = String(data: data, encoding: .utf8) ?? "[]"
        outJson?.pointee = strdup(jsonStr)
        return 0
    } catch {
        outError?.pointee = strdup(error.localizedDescription)
        return -1
    }
}

public func voxiCalendarFreeImpl(ptr: UnsafeMutablePointer<CChar>?) {
    if let ptr { free(ptr) }
}

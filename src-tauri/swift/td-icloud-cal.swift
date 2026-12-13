import EventKit
import Foundation

struct CalInfo: Codable {
    let id: String
    let title: String
    let source: String
    let writable: Bool
}

struct EventInfo: Codable {
    let uid: String
    let eventIdentifier: String
    let calendarId: String
    let title: String
    let start: String
    let end: String
    let allDay: Bool
}

struct UpsertResult: Codable {
    let uid: String
    let eventIdentifier: String
    let calendarId: String
}

let store = EKEventStore()
let iso = ISO8601DateFormatter()
iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]

let isoFallback = ISO8601DateFormatter()
isoFallback.formatOptions = [.withInternetDateTime]

func parseDate(_ s: String) -> Date? {
    if let d = iso.date(from: s) { return d }
    if let d = isoFallback.date(from: s) { return d }
    let df = DateFormatter()
    df.locale = Locale(identifier: "en_US_POSIX")
    df.dateFormat = "yyyy-MM-dd"
    if let d = df.date(from: s) { return d }
    df.dateFormat = "yyyy-MM-dd'T'HH:mm"
    return df.date(from: s)
}

func requestAccess() -> Bool {
    let sem = DispatchSemaphore(value: 0)
    var granted = false
    if #available(macOS 14.0, *) {
        store.requestFullAccessToEvents { ok, _ in
            granted = ok
            sem.signal()
        }
    } else {
        store.requestAccess(to: .event) { ok, _ in
            granted = ok
            sem.signal()
        }
    }
    _ = sem.wait(timeout: .now() + 15)
    return granted
}

func arg(_ name: String) -> String? {
    let args = CommandLine.arguments
    if let idx = args.firstIndex(of: name), idx + 1 < args.count {
        return args[idx + 1]
    }
    return nil
}

func printJson<T: Encodable>(_ val: T) {
    let enc = JSONEncoder()
    enc.outputFormatting = [.sortedKeys]
    if let data = try? enc.encode(val), let str = String(data: data, encoding: .utf8) {
        print(str)
    }
}

func fail(_ msg: String) -> Never {
    fputs("{\"error\":\"\(msg.replacingOccurrences(of: "\"", with: "\\\""))\"}\n", stderr)
    exit(1)
}

guard CommandLine.arguments.count >= 2 else {
    fail("Usage: td-icloud-cal <calendars|events|upsert|delete>")
}

if !requestAccess() {
    fail("Calendar access not granted in macOS System Settings -> Privacy & Security -> Calendars")
}

let cmd = CommandLine.arguments[1]

switch cmd {
case "calendars":
    let cals = store.calendars(for: .event).map {
        CalInfo(
            id: $0.calendarIdentifier,
            title: $0.title,
            source: $0.source?.title ?? "Local",
            writable: $0.allowsContentModifications
        )
    }
    printJson(cals)

case "events":
    guard let calId = arg("--calendar"),
          let cal = store.calendar(withIdentifier: calId) else {
        fail("Calendar not found")
    }
    let now = Date()
    let fromDate = arg("--from").flatMap(parseDate) ?? now.addingTimeInterval(-30 * 86400)
    let toDate = arg("--to").flatMap(parseDate) ?? now.addingTimeInterval(90 * 86400)
    let pred = store.predicateForEvents(withStart: fromDate, end: toDate, calendars: [cal])
    let evs = store.events(matching: pred).map { ev in
        EventInfo(
            uid: ev.calendarItemExternalIdentifier ?? ev.eventIdentifier,
            eventIdentifier: ev.eventIdentifier,
            calendarId: calId,
            title: ev.title ?? "",
            start: isoFallback.string(from: ev.startDate),
            end: isoFallback.string(from: ev.endDate),
            allDay: ev.isAllDay
        )
    }
    printJson(evs)

case "upsert":
    guard let calId = arg("--calendar"),
          let cal = store.calendar(withIdentifier: calId) else {
        fail("Calendar not found")
    }
    let title = arg("--title") ?? "Untitled"
    guard let startStr = arg("--start"), let startDate = parseDate(startStr) else {
        fail("Invalid --start date")
    }
    let endDate = arg("--end").flatMap(parseDate) ?? startDate.addingTimeInterval(3600)
    let allDay = arg("--all-day") == "true"

    var targetEv: EKEvent? = nil
    if let evId = arg("--event-id"), !evId.isEmpty {
        targetEv = store.event(withIdentifier: evId)
    }
    if targetEv == nil, let uid = arg("--uid"), !uid.isEmpty {
        let pred = store.predicateForEvents(
            withStart: startDate.addingTimeInterval(-60 * 86400),
            end: startDate.addingTimeInterval(60 * 86400),
            calendars: [cal]
        )
        targetEv = store.events(matching: pred).first {
            $0.calendarItemExternalIdentifier == uid || $0.eventIdentifier == uid
        }
    }

    let ev = targetEv ?? EKEvent(eventStore: store)
    ev.calendar = cal
    ev.title = title
    ev.startDate = startDate
    ev.endDate = endDate
    ev.isAllDay = allDay
    // Intentionally do NOT modify ev.notes so private .md notes never leak to shared calendars

    do {
        try store.save(ev, span: .thisEvent, commit: true)
        printJson(UpsertResult(
            uid: ev.calendarItemExternalIdentifier ?? ev.eventIdentifier,
            eventIdentifier: ev.eventIdentifier,
            calendarId: calId
        ))
    } catch {
        fail(error.localizedDescription)
    }

case "delete":
    guard let evId = arg("--event-id"), !evId.isEmpty,
          let ev = store.event(withIdentifier: evId) else {
        print("{\"ok\":true,\"missing\":true}")
        exit(0)
    }
    do {
        try store.remove(ev, span: .thisEvent, commit: true)
        print("{\"ok\":true}")
    } catch {
        fail(error.localizedDescription)
    }

default:
    fail("Unknown command: \(cmd)")
}

use rusqlite::Connection;

use super::{
    brief::generate_pre_meeting_brief,
    ics::{parse_ics_events, unfold_ics_lines, validate_ics_url},
    CalendarAttendee, CalendarMeeting,
};
use crate::ai_types::AiSettings;

#[test]
fn unfolds_and_parses_ics_events_with_weekly_rrule() {
    let raw = concat!(
        "BEGIN:VCALENDAR\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:standup-1\r\n",
        "SUMMARY:Weekly Product\r\n",
        "  Sync\r\n",
        "DTSTART:20261229T090000Z\r\n",
        "DTEND:20261229T093000Z\r\n",
        "ATTENDEE;CN=Alice Smith:mailto:alice@example.com\r\n",
        "ATTENDEE:mailto:bob@example.com\r\n",
        "DESCRIPTION:Discuss roadmap\\, risks\\nand release date\r\n",
        "RRULE:FREQ=WEEKLY;INTERVAL=1;COUNT=3\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );

    let unfolded = unfold_ics_lines(raw);
    assert!(unfolded.iter().any(|l| l == "SUMMARY:Weekly Product Sync"));

    let from_ms = 1_798_500_000_000_i64; // ~2026-12-29
    let to_ms = from_ms + 30 * 86_400_000;
    let events = parse_ics_events(raw, "Work", from_ms, to_ms);
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].title, "Weekly Product Sync");
    assert_eq!(events[0].calendar_name, "Work");
    assert_eq!(events[0].attendees.len(), 2);
    assert_eq!(events[0].attendees[0].name, "Alice Smith");
    assert_eq!(
        events[0].attendees[0].email.as_deref(),
        Some("alice@example.com")
    );
    assert_eq!(events[0].attendees[1].name, "bob@example.com");
    assert!(events[0]
        .notes_preview
        .as_deref()
        .unwrap_or("")
        .contains("roadmap, risks\nand release date"));
    assert_eq!(events[1].start_ms - events[0].start_ms, 7 * 86_400_000);
}

#[test]
fn rejects_remote_plaintext_http_ics_urls() {
    assert!(validate_ics_url("https://calendar.example.com/feed.ics").is_ok());
    assert!(validate_ics_url("http://127.0.0.1:9000/feed.ics").is_ok());
    assert!(validate_ics_url("http://calendar.example.com/feed.ics").is_err());
    assert!(validate_ics_url("file:///tmp/feed.ics").is_err());
}

#[test]
fn generates_deterministic_fallback_brief_from_sqlite() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE recordings (id TEXT PRIMARY KEY, title TEXT, created_at_ms INTEGER NOT NULL, duration_ms INTEGER NOT NULL, status TEXT NOT NULL, storage_bytes INTEGER NOT NULL, error_message TEXT);
         CREATE TABLE analyses (conversation_id TEXT PRIMARY KEY, generated_at_ms INTEGER NOT NULL, model TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL, payload_json TEXT NOT NULL);
         CREATE TABLE screenshots (id TEXT NOT NULL, conversation_id TEXT NOT NULL, timestamp_ms INTEGER NOT NULL, end_timestamp_ms INTEGER NOT NULL, relative_path TEXT NOT NULL, filmstrip_path TEXT, width INTEGER NOT NULL, height INTEGER NOT NULL, app_name TEXT, window_title TEXT, trigger TEXT NOT NULL, status TEXT NOT NULL, score_bps INTEGER NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, caption TEXT, ocr_text TEXT, linked_turn_index INTEGER, annotations_json TEXT NOT NULL, has_redaction INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (conversation_id, id));",
    )
    .unwrap();
    crate::graph::init_graph_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
         VALUES ('c1', 'Acme Roadmap Sync', 1798000000000, 60000, 'ready', 100)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
         VALUES ('c1', 1798000000000, 'm', 'Acme Roadmap Sync', 'Agreed on Q1 milestones with Alice', '{}')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO action_items (conversation_id, item_index, owner, task, done, updated_at_ms)
         VALUES ('c1', 0, 'Alice', 'Send updated spec', 0, 1798000000000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO screenshots (id, conversation_id, timestamp_ms, end_timestamp_ms, relative_path, width, height, trigger, status, score_bps, annotations_json, caption, has_redaction)
         VALUES ('s1', 'c1', 1000, 2000, 's1.jpg', 100, 100, 'manual', 'promoted', 100, '{}', 'Secret Redacted Slide', 1)",
        [],
    )
    .unwrap();

    let meeting = CalendarMeeting {
        uid: "ev-1".to_owned(),
        title: "Acme Sync".to_owned(),
        start_ms: 1_798_500_000_000,
        end_ms: 1_798_503_600_000,
        calendar_name: "Work".to_owned(),
        attendees: vec![CalendarAttendee {
            name: "Alice".to_owned(),
            email: Some("alice@acme.test".to_owned()),
        }],
        ..Default::default()
    };

    let (brief, related) =
        generate_pre_meeting_brief(&conn, &meeting, &AiSettings::default(), "en", None).unwrap();
    assert_eq!(related, vec!["c1".to_owned()]);
    assert!(brief.contains("Agreed on Q1 milestones"));
    assert!(brief.contains("Send updated spec"));
    assert!(!brief.contains("Secret Redacted Slide"));
}

#[test]
fn skips_cancelled_applies_exdate_and_expands_weekly_byday() {
    let raw = concat!(
        "BEGIN:VCALENDAR\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:cancelled-ev\r\n",
        "SUMMARY:Should Skip\r\n",
        "STATUS:CANCELLED\r\n",
        "DTSTART:20261229T100000Z\r\n",
        "DTEND:20261229T103000Z\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:byday-ev\r\n",
        "SUMMARY:MWF Standup\r\n",
        "DTSTART:20261228T090000Z\r\n", // Monday
        "DTEND:20261228T091500Z\r\n",
        "EXDATE:20261230T090000Z\r\n", // Skip Wednesday
        "RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=4\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );
    let from_ms = 1_798_400_000_000_i64; // before 2026-12-28
    let to_ms = from_ms + 20 * 86_400_000;
    let events = parse_ics_events(raw, "Work", from_ms, to_ms);
    assert!(events.iter().all(|e| e.uid != "cancelled-ev"));
    // 4 generated occurrences: Mon Dec 28, Wed Dec 30 (excluded), Fri Jan 1, Mon Jan 4 -> 3 kept
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].title, "MWF Standup");
    assert_eq!(
        (events[1].start_ms - events[0].start_ms) / 86_400_000,
        4,
        "expected Fri after Mon when Wed is excluded"
    );
    assert_eq!(
        (events[2].start_ms - events[1].start_ms) / 86_400_000,
        3,
        "expected Mon after Fri"
    );
}

#[test]
fn ignores_nested_valarm_and_handles_old_rrule_tzid_and_utf8_datetimes() {
    let raw = concat!(
        "BEGIN:VCALENDAR\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:valarm-test\r\n",
        "SUMMARY:Architecture Review\r\n",
        "DESCRIPTION:Review Q1 scaling plan\r\n",
        "ATTENDEE;CN=Bob:mailto:bob@example.com\r\n",
        "DTSTART;TZID=Europe/Moscow:20261229T120000\r\n",
        "DTEND;TZID=Europe/Moscow:20261229T130000\r\n",
        "BEGIN:VALARM\r\n",
        "ACTION:DISPLAY\r\n",
        "SUMMARY:Alarm Reminder\r\n",
        "DESCRIPTION:This is an event reminder\r\n",
        "ATTENDEE:mailto:alarm@example.com\r\n",
        "END:VALARM\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:old-daily-standup\r\n",
        "SUMMARY:Daily Standup\r\n",
        "DTSTART:20250101T090000Z\r\n",
        "DTEND:20250101T091500Z\r\n",
        "RRULE:FREQ=DAILY;INTERVAL=1\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:malformed-utf8-dt\r\n",
        "SUMMARY:Bad Date\r\n",
        "DTSTART:202абxT000000Z\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );
    // Window covering 2026-12-29 00:00Z .. 2026-12-30 23:59Z
    let from_ms = crate::storage_io::days_from_civil(2026, 12, 29) * 86_400_000;
    let to_ms = from_ms + 2 * 86_400_000 - 1;
    let events = parse_ics_events(raw, "Work", from_ms, to_ms);

    let review = events
        .iter()
        .find(|e| e.uid == "valarm-test")
        .expect("Architecture Review should be parsed");
    assert_eq!(review.title, "Architecture Review");
    assert_eq!(
        review.notes_preview.as_deref(),
        Some("Review Q1 scaling plan")
    );
    assert_eq!(review.attendees.len(), 1);
    assert_eq!(review.attendees[0].name, "Bob");
    // 12:00 Europe/Moscow (+03:00) == 09:00 UTC
    assert_eq!(review.start_ms, from_ms + 9 * 3_600_000);

    // Daily standup started nearly 2 years ago (>700 occurrences) must still appear in window.
    let standups: Vec<_> = events
        .iter()
        .filter(|e| e.uid == "old-daily-standup")
        .collect();
    assert_eq!(standups.len(), 2);
    assert_eq!(standups[0].start_ms, from_ms + 9 * 3_600_000);
    // Malformed UTF-8 datetime must be skipped cleanly without panicking.
    assert!(events.iter().all(|e| e.uid != "malformed-utf8-dt"));
}

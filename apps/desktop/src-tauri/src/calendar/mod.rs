pub mod brief;
pub mod ics;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::settings_store::CalendarSettings;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CalendarAttendee {
    pub name: String,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CalendarMeeting {
    pub uid: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub calendar_name: String,
    #[serde(default)]
    pub attendees: Vec<CalendarAttendee>,
    #[serde(default)]
    pub notes_preview: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub is_all_day: bool,
    #[serde(default)]
    pub brief_markdown: Option<String>,
}

pub fn load_cached_brief(conn: &Connection, event_uid: &str) -> Option<String> {
    conn.query_row(
        "SELECT brief_markdown FROM calendar_briefs WHERE event_uid = ?1",
        params![event_uid],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .filter(|s| !s.trim().is_empty())
}

pub fn attach_cached_briefs(conn: &Connection, meetings: &mut [CalendarMeeting]) {
    for meeting in meetings {
        meeting.brief_markdown = load_cached_brief(conn, &meeting.uid);
    }
}

pub fn fetch_upcoming_meetings_unlocked(
    settings: &CalendarSettings,
    from_ms: i64,
    to_ms: i64,
    request_access: bool,
) -> Result<Vec<CalendarMeeting>, String> {
    if !settings.enabled {
        return Ok(Vec::new());
    }
    let mut merged: Vec<CalendarMeeting> = Vec::new();
    let mut first_err: Option<String> = None;

    #[cfg(target_os = "macos")]
    if settings.use_macos_eventkit {
        match voxi_capture_macos::fetch_calendar_events(from_ms, to_ms, request_access) {
            Ok(json_str) => {
                if let Ok(events) = serde_json::from_str::<Vec<CalendarMeeting>>(&json_str) {
                    merged.extend(events);
                }
            }
            Err(err) => {
                first_err = Some(err);
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = request_access;

    for source in &settings.ics_sources {
        if !source.enabled {
            continue;
        }
        match ics::load_ics_source_events(source, from_ms, to_ms) {
            Ok(events) => merged.extend(events),
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
    }

    if !settings.selected_calendars.is_empty() {
        let allowed: HashSet<String> = settings
            .selected_calendars
            .iter()
            .map(|c| c.trim().to_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        if !allowed.is_empty() {
            merged.retain(|m| allowed.contains(&m.calendar_name.trim().to_lowercase()));
        }
    }

    let mut seen: HashSet<(String, i64)> = HashSet::new();
    merged.retain(|m| seen.insert((m.uid.clone(), m.start_ms)));
    merged.sort_by_key(|m| m.start_ms);

    if merged.is_empty() {
        if let Some(err) = first_err {
            return Err(err);
        }
    }
    Ok(merged)
}

use std::{collections::HashMap, fs, io::Read, path::Path, time::Duration};

use super::{CalendarAttendee, CalendarMeeting};
use crate::{
    ai::http::{build_client, validate_https_or_local_url},
    settings_store::CalendarIcsSource,
    storage_io::{civil_from_days, days_from_civil, days_in_month},
};

const MAX_ICS_BYTES: usize = 2 * 1024 * 1024;
const MAX_RRULE_OCCURRENCES: usize = 128;
const MAX_RRULE_COUNT_SCAN: usize = 4_096;

pub fn load_ics_source_events(
    source: &CalendarIcsSource,
    from_ms: i64,
    to_ms: i64,
) -> Result<Vec<CalendarMeeting>, String> {
    let target = source.url_or_path.trim();
    if target.is_empty() {
        return Ok(Vec::new());
    }
    let raw = if target.starts_with("http://") || target.starts_with("https://") {
        fetch_remote_ics(target)?
    } else {
        read_local_ics(Path::new(target))?
    };
    let name = if source.name.trim().is_empty() {
        "ICS"
    } else {
        source.name.trim()
    };
    Ok(parse_ics_events(&raw, name, from_ms, to_ms))
}

pub(crate) fn validate_ics_url(raw: &str) -> Result<reqwest::Url, String> {
    validate_https_or_local_url(raw, "Remote ICS", true)
}

fn fetch_remote_ics(raw_url: &str) -> Result<String, String> {
    let url = validate_ics_url(raw_url)?;
    let client = build_client(Duration::from_secs(12))?;
    let resp = client
        .get(url)
        .header("accept", "text/calendar, text/plain;q=0.8")
        .send()
        .map_err(|e| format!("ICS fetch failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("ICS feed returned HTTP {}", resp.status()));
    }
    let mut buf = Vec::new();
    let mut limited = resp.take((MAX_ICS_BYTES as u64) + 1);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("Read ICS body: {e}"))?;
    if buf.len() > MAX_ICS_BYTES {
        return Err("ICS feed exceeds 2 MiB limit".to_owned());
    }
    String::from_utf8(buf).map_err(|e| format!("ICS feed is not valid UTF-8: {e}"))
}

fn read_local_ics(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("ICS file error: {e}"))?;
    if meta.len() > MAX_ICS_BYTES as u64 {
        return Err("ICS file exceeds 2 MiB limit".to_owned());
    }
    fs::read_to_string(path).map_err(|e| format!("Read ICS file: {e}"))
}

/// Unfolds RFC 5545 folded content lines (`CRLF/LF` followed by single space or tab).
pub(crate) fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        out.push(line.to_owned());
    }
    out
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn extract_tzid_param(params: &str) -> Option<&str> {
    for part in params.split(';') {
        if let Some(raw) = part
            .strip_prefix("TZID=")
            .or_else(|| part.strip_prefix("tzid="))
        {
            let cleaned = raw.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

/// Parses RFC 5545 `TZOFFSETTO` values like `+0300`, `-0500`, `+0530` into milliseconds.
fn parse_ics_offset_ms(raw: &str) -> Option<i64> {
    let v = raw.trim();
    if !v.is_ascii() || (v.len() != 5 && v.len() != 7) {
        return None;
    }
    let sign = match v.as_bytes()[0] {
        b'+' => 1_i64,
        b'-' => -1_i64,
        _ => return None,
    };
    let hh: i64 = v[1..3].parse().ok()?;
    let mm: i64 = v[3..5].parse().ok()?;
    let ss: i64 = if v.len() == 7 {
        v[5..7].parse().ok()?
    } else {
        0
    };
    if hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60 + ss) * 1000)
}

/// Standard UTC offset fallback (in minutes) for common IANA & Windows `TZID` names
/// when a feed omits `VTIMEZONE` definitions.
fn known_tzid_offset_ms(tzid: &str) -> Option<i64> {
    let trimmed = tzid.trim().trim_start_matches('/');
    // Handle explicit UTC+HH:MM / GMT-HH / Etc/GMT+N forms.
    let upper = trimmed.to_ascii_uppercase();
    if matches!(upper.as_str(), "UTC" | "GMT" | "Z" | "ETC/UTC" | "ETC/GMT") {
        return Some(0);
    }
    if let Some(rest) = upper
        .strip_prefix("UTC")
        .or_else(|| upper.strip_prefix("GMT"))
    {
        if rest.len() >= 2 && (rest.starts_with('+') || rest.starts_with('-')) {
            let sign = if rest.starts_with('+') { 1_i64 } else { -1_i64 };
            let body = &rest[1..];
            let (hh, mm) = if let Some((h, m)) = body.split_once(':') {
                (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
            } else if body.len() == 4 {
                (
                    body[0..2].parse::<i64>().ok()?,
                    body[2..4].parse::<i64>().ok()?,
                )
            } else {
                (body.parse::<i64>().ok()?, 0)
            };
            if hh <= 14 && mm < 60 {
                return Some(sign * (hh * 60 + mm) * 60_000);
            }
        }
    }
    let mins: i64 = match trimmed.to_ascii_lowercase().as_str() {
        "europe/london" | "gmt standard time" => 0,
        "europe/berlin"
        | "europe/paris"
        | "europe/amsterdam"
        | "europe/madrid"
        | "europe/rome"
        | "europe/warsaw"
        | "europe/prague"
        | "europe/vienna"
        | "europe/zurich"
        | "central european standard time"
        | "w. europe standard time" => 60,
        "europe/kyiv" | "europe/kiev" | "europe/helsinki" | "europe/bucharest"
        | "europe/athens" | "asia/jerusalem" | "fle standard time" | "gtb standard time" => 120,
        "europe/moscow"
        | "europe/minsk"
        | "europe/istanbul"
        | "asia/riyadh"
        | "russian standard time"
        | "turkey standard time" => 180,
        "asia/dubai" | "asia/tbilisi" | "asia/yerevan" | "asia/baku" | "arabian standard time" => {
            240
        }
        "asia/almaty" | "asia/tashkent" | "asia/yekaterinburg" | "asia/karachi" => 300,
        "asia/kolkata" | "asia/calcutta" | "india standard time" => 330,
        "asia/bangkok" | "asia/novosibirsk" | "asia/jakarta" => 420,
        "asia/singapore"
        | "asia/shanghai"
        | "asia/hong_kong"
        | "asia/taipei"
        | "china standard time" => 480,
        "asia/tokyo" | "asia/seoul" | "tokyo standard time" => 540,
        "australia/sydney" | "aus eastern standard time" => 600,
        "america/new_york" | "america/toronto" | "eastern standard time" => -300,
        "america/chicago" | "central standard time" => -360,
        "america/denver" | "mountain standard time" => -420,
        "america/los_angeles" | "america/vancouver" | "pacific standard time" => -480,
        "america/sao_paulo" | "america/buenos_aires" => -180,
        _ => return None,
    };
    Some(mins * 60_000)
}

/// Converts a local civil datetime to UTC epoch ms using SQLite's OS-backed `'utc'` modifier.
fn local_civil_to_utc_ms(y: i64, m: u32, d: u32, hh: i64, mm: i64, ss: i64) -> Option<i64> {
    let conn = rusqlite::Connection::open_in_memory().ok()?;
    let formatted = format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}");
    let utc_secs: i64 = conn
        .query_row(
            "SELECT CAST(strftime('%s', ?1, 'utc') AS INTEGER)",
            rusqlite::params![formatted],
            |row| row.get(0),
        )
        .ok()?;
    Some(utc_secs.saturating_mul(1000))
}

/// Parses `YYYYMMDD` or `YYYYMMDDTHHMMSS[Z]` into Unix epoch ms and `is_all_day`.
fn parse_ics_datetime(
    value: &str,
    tzid: Option<&str>,
    vtimezones: &HashMap<String, i64>,
) -> Option<(i64, bool)> {
    let v = value.trim();
    if !v.is_ascii() {
        return None;
    }
    if v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()) {
        let y: i64 = v[0..4].parse().ok()?;
        let m: u32 = v[4..6].parse().ok()?;
        let d: u32 = v[6..8].parse().ok()?;
        if !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
            return None;
        }
        return Some((days_from_civil(y, m, d).saturating_mul(86_400_000), true));
    }
    if v.len() >= 15 && v.as_bytes()[8] == b'T' {
        let y: i64 = v[0..4].parse().ok()?;
        let m: u32 = v[4..6].parse().ok()?;
        let d: u32 = v[6..8].parse().ok()?;
        let hh: i64 = v[9..11].parse().ok()?;
        let mm: i64 = v[11..13].parse().ok()?;
        let ss: i64 = v[13..15].parse().ok()?;
        if !(1..=12).contains(&m)
            || !(1..=days_in_month(y, m)).contains(&d)
            || hh > 23
            || mm > 59
            || ss > 59
        {
            return None;
        }
        let days = days_from_civil(y, m, d);
        let wall_ms = (days.saturating_mul(86_400) + hh * 3600 + mm * 60 + ss).saturating_mul(1000);
        if v.ends_with('Z') || v.ends_with('z') {
            return Some((wall_ms, false));
        }
        if let Some(tz) = tzid {
            if let Some(&offset_ms) = vtimezones
                .get(&tz.to_ascii_lowercase())
                .or_else(|| vtimezones.get(tz))
            {
                return Some((wall_ms.saturating_sub(offset_ms), false));
            }
            if let Some(offset_ms) = known_tzid_offset_ms(tz) {
                return Some((wall_ms.saturating_sub(offset_ms), false));
            }
        }
        if let Some(utc_ms) = local_civil_to_utc_ms(y, m, d, hh, mm, ss) {
            return Some((utc_ms, false));
        }
        return Some((wall_ms, false));
    }
    None
}

fn parse_attendee(params: &str, value: &str) -> Option<CalendarAttendee> {
    let mut cn: Option<String> = None;
    for part in params.split(';') {
        if let Some(raw_cn) = part
            .strip_prefix("CN=")
            .or_else(|| part.strip_prefix("cn="))
        {
            let cleaned = raw_cn.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                cn = Some(cleaned.to_owned());
            }
        }
    }
    let val = value.trim();
    let email = val
        .strip_prefix("mailto:")
        .or_else(|| val.strip_prefix("MAILTO:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let name = cn
        .or_else(|| email.clone())
        .unwrap_or_default()
        .trim()
        .to_owned();
    if name.is_empty() {
        return None;
    }
    Some(CalendarAttendee { name, email })
}

fn parse_byday_token(raw: &str) -> Option<i64> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "SU" => Some(0),
        "MO" => Some(1),
        "TU" => Some(2),
        "WE" => Some(3),
        "TH" => Some(4),
        "FR" => Some(5),
        "SA" => Some(6),
        _ => None,
    }
}

struct RawEvent {
    uid: String,
    title: String,
    start_ms: i64,
    end_ms: i64,
    is_all_day: bool,
    attendees: Vec<CalendarAttendee>,
    notes_preview: Option<String>,
    location: Option<String>,
    rrule: Option<String>,
    exdates: Vec<i64>,
    cancelled: bool,
}

fn expand_rrule(
    ev: &RawEvent,
    calendar_name: &str,
    from_ms: i64,
    to_ms: i64,
    vtimezones: &HashMap<String, i64>,
) -> Vec<CalendarMeeting> {
    if ev.cancelled {
        return Vec::new();
    }
    let duration = (ev.end_ms - ev.start_ms).max(0);
    let is_excluded = |ts: i64| -> bool {
        ev.exdates.iter().any(|&ex| {
            ex == ts || (ev.is_all_day && ex.div_euclid(86_400_000) == ts.div_euclid(86_400_000))
        })
    };
    let make_meeting = |start: i64| CalendarMeeting {
        uid: ev.uid.clone(),
        title: ev.title.clone(),
        start_ms: start,
        end_ms: start.saturating_add(duration),
        calendar_name: calendar_name.to_owned(),
        attendees: ev.attendees.clone(),
        notes_preview: ev.notes_preview.clone(),
        location: ev.location.clone(),
        is_all_day: ev.is_all_day,
        brief_markdown: None,
    };

    let Some(rule) = ev.rrule.as_deref() else {
        return if !is_excluded(ev.start_ms) && ev.end_ms >= from_ms && ev.start_ms <= to_ms {
            vec![make_meeting(ev.start_ms)]
        } else {
            Vec::new()
        };
    };

    let mut freq: Option<&str> = None;
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until_ms: Option<i64> = None;
    let mut by_days: Vec<i64> = Vec::new();
    for kv in rule.split(';') {
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => freq = Some(v.trim()),
            "INTERVAL" => {
                if let Ok(n) = v.trim().parse::<i64>() {
                    interval = n.clamp(1, 365);
                }
            }
            "COUNT" => {
                if let Ok(n) = v.trim().parse::<usize>() {
                    count = Some(n.min(MAX_RRULE_COUNT_SCAN));
                }
            }
            "UNTIL" => {
                until_ms = parse_ics_datetime(v, None, vtimezones).map(|(ms, _)| ms);
            }
            "BYDAY" => {
                by_days = v.split(',').filter_map(parse_byday_token).collect();
                by_days.sort_unstable();
                by_days.dedup();
            }
            _ => {}
        }
    }

    let mut out = Vec::new();

    match freq.map(|s| s.to_ascii_uppercase()).as_deref() {
        Some("WEEKLY") if !by_days.is_empty() => {
            let start_day = ev.start_ms.div_euclid(86_400_000);
            let time_of_day = ev.start_ms.rem_euclid(86_400_000);
            let start_wd = (start_day + 4).rem_euclid(7);
            let week_anchor = start_day - start_wd;
            let week_step_days = interval.saturating_mul(7);

            // When COUNT is absent, fast-forward directly to the week covering `from_ms`.
            let start_week_idx =
                if count.is_none() && ev.start_ms.saturating_add(duration) < from_ms {
                    let target_day = from_ms.saturating_sub(duration).div_euclid(86_400_000);
                    ((target_day - week_anchor) / week_step_days)
                        .saturating_sub(1)
                        .max(0)
                } else {
                    0
                };
            let max_weeks = if count.is_some() {
                MAX_RRULE_COUNT_SCAN as i64
            } else {
                MAX_RRULE_OCCURRENCES as i64
            };
            let mut week_idx = start_week_idx;
            let mut seen_count = 0usize;
            while week_idx < start_week_idx.saturating_add(max_weeks)
                && out.len() < MAX_RRULE_OCCURRENCES
            {
                let base_day = week_anchor.saturating_add(week_idx.saturating_mul(week_step_days));
                for &wd in &by_days {
                    let cur = base_day
                        .saturating_add(wd)
                        .saturating_mul(86_400_000)
                        .saturating_add(time_of_day);
                    if cur < ev.start_ms {
                        continue;
                    }
                    if let Some(until) = until_ms {
                        if cur > until {
                            return out;
                        }
                    }
                    if cur > to_ms {
                        return out;
                    }
                    if let Some(max_c) = count {
                        if seen_count >= max_c {
                            return out;
                        }
                    }
                    seen_count += 1;
                    if !is_excluded(cur) && cur.saturating_add(duration) >= from_ms {
                        out.push(make_meeting(cur));
                        if out.len() >= MAX_RRULE_OCCURRENCES {
                            return out;
                        }
                    }
                }
                week_idx += 1;
            }
            out
        }
        Some("MONTHLY") => {
            let start_day = ev.start_ms.div_euclid(86_400_000);
            let time_of_day = ev.start_ms.rem_euclid(86_400_000);
            let (base_y, base_m, base_d) = civil_from_days(start_day);
            let start_step: i64 =
                if count.is_none() && ev.start_ms.saturating_add(duration) < from_ms {
                    let (fy, fm, _) =
                        civil_from_days(from_ms.saturating_sub(duration).div_euclid(86_400_000));
                    let months_diff = (fy - base_y) * 12 + (fm as i64 - base_m as i64);
                    (months_diff / interval).saturating_sub(1).max(0)
                } else {
                    0
                };
            let max_steps = count.unwrap_or(MAX_RRULE_OCCURRENCES) as i64;
            for step in start_step..start_step.saturating_add(max_steps) {
                let total_months = (base_m as i64 - 1) + step.saturating_mul(interval);
                let y = base_y + total_months.div_euclid(12);
                let m = (total_months.rem_euclid(12) + 1) as u32;
                let d = base_d.min(days_in_month(y, m));
                let cur = days_from_civil(y, m, d)
                    .saturating_mul(86_400_000)
                    .saturating_add(time_of_day);
                if let Some(until) = until_ms {
                    if cur > until {
                        break;
                    }
                }
                if cur > to_ms {
                    break;
                }
                if !is_excluded(cur) && cur.saturating_add(duration) >= from_ms {
                    out.push(make_meeting(cur));
                    if out.len() >= MAX_RRULE_OCCURRENCES {
                        break;
                    }
                }
            }
            out
        }
        Some("DAILY") | Some("WEEKLY") => {
            let step_days = if freq.is_some_and(|s| s.eq_ignore_ascii_case("WEEKLY")) {
                interval.saturating_mul(7)
            } else {
                interval
            };
            let step_ms = step_days.saturating_mul(86_400_000);
            let mut cur = ev.start_ms;
            let max_steps = if let Some(c) = count {
                c
            } else {
                if ev.start_ms.saturating_add(duration) < from_ms && step_ms > 0 {
                    let delta = from_ms.saturating_sub(ev.start_ms.saturating_add(duration));
                    let skip = delta / step_ms;
                    if let Some(jumped) = ev.start_ms.checked_add(skip.saturating_mul(step_ms)) {
                        cur = jumped;
                    }
                }
                MAX_RRULE_OCCURRENCES
            };
            for _ in 0..max_steps {
                if let Some(until) = until_ms {
                    if cur > until {
                        break;
                    }
                }
                if cur > to_ms {
                    break;
                }
                if !is_excluded(cur) && cur.saturating_add(duration) >= from_ms {
                    out.push(make_meeting(cur));
                    if out.len() >= MAX_RRULE_OCCURRENCES {
                        break;
                    }
                }
                cur = match cur.checked_add(step_ms) {
                    Some(next) => next,
                    None => break,
                };
            }
            out
        }
        _ => {
            if !is_excluded(ev.start_ms) && ev.end_ms >= from_ms && ev.start_ms <= to_ms {
                vec![make_meeting(ev.start_ms)]
            } else {
                Vec::new()
            }
        }
    }
}

fn collect_vtimezone_offsets(lines: &[String]) -> HashMap<String, i64> {
    let mut offsets = HashMap::new();
    let mut in_tz = false;
    let mut cur_tzid: Option<String> = None;
    let mut cur_offset: Option<i64> = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VTIMEZONE") {
            in_tz = true;
            cur_tzid = None;
            cur_offset = None;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VTIMEZONE") {
            if let (Some(tzid), Some(off)) = (cur_tzid.take(), cur_offset.take()) {
                offsets.insert(tzid.to_ascii_lowercase(), off);
            }
            in_tz = false;
            continue;
        }
        if !in_tz {
            continue;
        }
        let Some((lhs, value)) = line.split_once(':') else {
            continue;
        };
        let prop = lhs.split(';').next().unwrap_or("").trim();
        if prop.eq_ignore_ascii_case("TZID") {
            let cleaned = value.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                cur_tzid = Some(cleaned.to_owned());
            }
        } else if prop.eq_ignore_ascii_case("TZOFFSETTO") {
            if let Some(ms) = parse_ics_offset_ms(value) {
                cur_offset = Some(ms);
            }
        }
    }
    offsets
}

pub fn parse_ics_events(
    raw: &str,
    calendar_name: &str,
    from_ms: i64,
    to_ms: i64,
) -> Vec<CalendarMeeting> {
    let lines = unfold_ics_lines(raw);
    let vtimezones = collect_vtimezone_offsets(&lines);
    let mut in_event = false;
    let mut subcomponent_depth = 0usize;
    let mut uid = String::new();
    let mut title = String::new();
    let mut start_ms: Option<i64> = None;
    let mut end_ms: Option<i64> = None;
    let mut is_all_day = false;
    let mut attendees: Vec<CalendarAttendee> = Vec::new();
    let mut notes_preview: Option<String> = None;
    let mut location: Option<String> = None;
    let mut rrule: Option<String> = None;
    let mut exdates: Vec<i64> = Vec::new();
    let mut cancelled = false;
    let mut results = Vec::new();

    for line in &lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            subcomponent_depth = 0;
            uid.clear();
            title.clear();
            start_ms = None;
            end_ms = None;
            is_all_day = false;
            attendees.clear();
            notes_preview = None;
            location = None;
            rrule = None;
            exdates.clear();
            cancelled = false;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if in_event {
                if let Some(s_ms) = start_ms {
                    let clean_title = if title.trim().is_empty() {
                        "Meeting".to_owned()
                    } else {
                        title.trim().to_owned()
                    };
                    let final_uid = if uid.trim().is_empty() {
                        format!("{clean_title}-{s_ms}")
                    } else {
                        uid.trim().to_owned()
                    };
                    let e_ms = end_ms.unwrap_or_else(|| {
                        if is_all_day {
                            s_ms.saturating_add(86_400_000)
                        } else {
                            s_ms.saturating_add(3_600_000)
                        }
                    });
                    let ev = RawEvent {
                        uid: final_uid,
                        title: clean_title,
                        start_ms: s_ms,
                        end_ms: e_ms,
                        is_all_day,
                        attendees: std::mem::take(&mut attendees),
                        notes_preview: notes_preview.take(),
                        location: location.take(),
                        rrule: rrule.take(),
                        exdates: std::mem::take(&mut exdates),
                        cancelled,
                    };
                    results.extend(expand_rrule(
                        &ev,
                        calendar_name,
                        from_ms,
                        to_ms,
                        &vtimezones,
                    ));
                }
            }
            in_event = false;
            subcomponent_depth = 0;
            continue;
        }
        if !in_event {
            continue;
        }
        // Ignore nested sub-components (e.g. BEGIN:VALARM ... END:VALARM) inside VEVENT.
        if trimmed.len() >= 6 && trimmed[..6].eq_ignore_ascii_case("BEGIN:") {
            subcomponent_depth = subcomponent_depth.saturating_add(1);
            continue;
        }
        if trimmed.len() >= 4 && trimmed[..4].eq_ignore_ascii_case("END:") {
            subcomponent_depth = subcomponent_depth.saturating_sub(1);
            continue;
        }
        if subcomponent_depth > 0 {
            continue;
        }
        let Some((lhs, value)) = line.split_once(':') else {
            continue;
        };
        let (prop_name, params) = match lhs.split_once(';') {
            Some((n, p)) => (n.trim().to_ascii_uppercase(), p),
            None => (lhs.trim().to_ascii_uppercase(), ""),
        };
        match prop_name.as_str() {
            "UID" => uid = value.trim().to_owned(),
            "SUMMARY" => title = unescape_ics_text(value),
            "DTSTART" => {
                let tzid = extract_tzid_param(params);
                if let Some((ms, all_day)) = parse_ics_datetime(value, tzid, &vtimezones) {
                    start_ms = Some(ms);
                    is_all_day = all_day;
                }
            }
            "DTEND" => {
                let tzid = extract_tzid_param(params);
                if let Some((ms, _)) = parse_ics_datetime(value, tzid, &vtimezones) {
                    end_ms = Some(ms);
                }
            }
            "ATTENDEE" => {
                if let Some(att) = parse_attendee(params, value) {
                    attendees.push(att);
                }
            }
            "DESCRIPTION" => {
                let text = unescape_ics_text(value).trim().to_owned();
                if !text.is_empty() {
                    notes_preview = Some(text.chars().take(400).collect());
                }
            }
            "LOCATION" => {
                let loc = unescape_ics_text(value).trim().to_owned();
                if !loc.is_empty() {
                    location = Some(loc);
                }
            }
            "RRULE" => rrule = Some(value.trim().to_owned()),
            "EXDATE" => {
                let tzid = extract_tzid_param(params);
                for raw_dt in value.split(',') {
                    if let Some((ms, _)) = parse_ics_datetime(raw_dt, tzid, &vtimezones) {
                        exdates.push(ms);
                    }
                }
            }
            "STATUS" if value.trim().eq_ignore_ascii_case("CANCELLED") => {
                cancelled = true;
            }
            _ => {}
        }
    }
    results
}

use std::{fs, io::Read, path::Path, time::Duration};

use super::{CalendarAttendee, CalendarMeeting};
use crate::{ai::http::build_client, ai_types::is_local_url, settings_store::CalendarIcsSource};

const MAX_ICS_BYTES: usize = 2 * 1024 * 1024;
const MAX_RRULE_OCCURRENCES: usize = 128;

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
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|e| format!("Invalid ICS URL: {e}"))?;
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if is_local_url(raw) => Ok(parsed),
        "http" => Err(
            "Remote ICS feeds must use https:// (http:// is allowed only for localhost)".to_owned(),
        ),
        other => Err(format!("Unsupported ICS URL scheme: {other}")),
    }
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

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = y - i64::from(m <= 2);
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u64;
    let m_u64 = u64::from(m);
    let d_u64 = u64::from(d);
    let doy = (153 * (if m_u64 > 2 { m_u64 - 3 } else { m_u64 + 9 }) + 2) / 5 + d_u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Parses `YYYYMMDD` or `YYYYMMDDTHHMMSS[Z]` into Unix epoch ms and `is_all_day`.
fn parse_ics_datetime(value: &str) -> Option<(i64, bool)> {
    let v = value.trim();
    if v.len() == 8 && v.chars().all(|c| c.is_ascii_digit()) {
        let y: i64 = v[0..4].parse().ok()?;
        let m: u32 = v[4..6].parse().ok()?;
        let d: u32 = v[6..8].parse().ok()?;
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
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
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
            return None;
        }
        let days = days_from_civil(y, m, d);
        let secs = days.saturating_mul(86_400) + hh * 3600 + mm * 60 + ss;
        return Some((secs.saturating_mul(1000), false));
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

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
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
                    count = Some(n.min(MAX_RRULE_OCCURRENCES));
                }
            }
            "UNTIL" => {
                until_ms = parse_ics_datetime(v).map(|(ms, _)| ms);
            }
            "BYDAY" => {
                by_days = v.split(',').filter_map(parse_byday_token).collect();
                by_days.sort_unstable();
                by_days.dedup();
            }
            _ => {}
        }
    }

    let max_n = count.unwrap_or(MAX_RRULE_OCCURRENCES);
    let mut out = Vec::new();
    let mut emitted = 0usize;

    match freq.map(|s| s.to_ascii_uppercase()).as_deref() {
        Some("WEEKLY") if !by_days.is_empty() => {
            let start_day = ev.start_ms.div_euclid(86_400_000);
            let time_of_day = ev.start_ms.rem_euclid(86_400_000);
            let start_wd = (start_day + 4).rem_euclid(7);
            let week_anchor = start_day - start_wd;
            let mut week_idx = 0_i64;
            while emitted < max_n && week_idx < MAX_RRULE_OCCURRENCES as i64 {
                let base_day = week_anchor + week_idx * interval * 7;
                for &wd in &by_days {
                    let cur = (base_day + wd).saturating_mul(86_400_000) + time_of_day;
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
                    if emitted >= max_n {
                        return out;
                    }
                    if !is_excluded(cur) && cur.saturating_add(duration) >= from_ms {
                        out.push(make_meeting(cur));
                    }
                    emitted += 1;
                }
                week_idx += 1;
            }
            out
        }
        Some("MONTHLY") => {
            let start_day = ev.start_ms.div_euclid(86_400_000);
            let time_of_day = ev.start_ms.rem_euclid(86_400_000);
            let (base_y, base_m, base_d) = civil_from_days(start_day);
            for step in 0..max_n {
                let total_months = (base_m as i64 - 1) + (step as i64) * interval;
                let y = base_y + total_months.div_euclid(12);
                let m = (total_months.rem_euclid(12) + 1) as u32;
                let d = base_d.min(days_in_month(y, m));
                let cur = days_from_civil(y, m, d).saturating_mul(86_400_000) + time_of_day;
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
                }
            }
            out
        }
        Some("DAILY") | Some("WEEKLY") => {
            let step_days = if freq.is_some_and(|s| s.eq_ignore_ascii_case("WEEKLY")) {
                interval * 7
            } else {
                interval
            };
            let step_ms = step_days.saturating_mul(86_400_000);
            let mut cur = ev.start_ms;
            for _ in 0..max_n {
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

pub fn parse_ics_events(
    raw: &str,
    calendar_name: &str,
    from_ms: i64,
    to_ms: i64,
) -> Vec<CalendarMeeting> {
    let lines = unfold_ics_lines(raw);
    let mut in_event = false;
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

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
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
                    results.extend(expand_rrule(&ev, calendar_name, from_ms, to_ms));
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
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
                if let Some((ms, all_day)) = parse_ics_datetime(value) {
                    start_ms = Some(ms);
                    is_all_day = all_day;
                }
            }
            "DTEND" => {
                if let Some((ms, _)) = parse_ics_datetime(value) {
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
                for raw_dt in value.split(',') {
                    if let Some((ms, _)) = parse_ics_datetime(raw_dt) {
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

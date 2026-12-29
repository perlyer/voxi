use std::{collections::HashSet, path::Path, time::Duration};

use rusqlite::{params, Connection};
use serde_json::json;

use super::CalendarMeeting;
use crate::{
    ai::{completion::chat_completion_messages_with_budget, http::build_async_client},
    ai_types::{
        is_local_url, resolve_ai_runtime, AiProvider, AiSettings, APPLE_INTELLIGENCE_SENTINEL,
    },
    storage_io::format_date_iso,
};

struct RelatedMeetingHit {
    id: String,
    title: String,
    date: String,
    summary: String,
    open_tasks: Vec<String>,
    screen_hints: Vec<String>,
}

fn meeting_keywords(meeting: &CalendarMeeting) -> Vec<String> {
    const STOP: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "sync",
        "call",
        "meeting",
        "weekly",
        "daily",
        "status",
        "1:1",
        "one",
        "on",
        "встреча",
        "созвон",
        "синк",
        "для",
        "или",
        "это",
        "про",
        "еженедельный",
    ];
    let mut seen = HashSet::new();
    let mut tokens = Vec::new();
    for raw in meeting
        .title
        .split(|c: char| !c.is_alphanumeric() && c != '-')
    {
        let low = raw.trim().to_lowercase();
        if low.len() >= 3 && !STOP.contains(&low.as_str()) && seen.insert(low.clone()) {
            tokens.push(low);
        }
    }
    for att in &meeting.attendees {
        for raw in att.name.split(|c: char| !c.is_alphanumeric()) {
            let low = raw.trim().to_lowercase();
            if low.len() >= 3 && seen.insert(low.clone()) {
                tokens.push(low);
            }
        }
        if let Some(email) = att.email.as_deref() {
            if let Some((local, _)) = email.split_once('@') {
                let low = local.trim().to_lowercase();
                if low.len() >= 3 && seen.insert(low.clone()) {
                    tokens.push(low);
                }
            }
        }
    }
    tokens.truncate(12);
    tokens
}

fn find_related_calls(conn: &Connection, meeting: &CalendarMeeting) -> Vec<RelatedMeetingHit> {
    let keywords = meeting_keywords(meeting);
    let mut candidate_ids: Vec<(String, String, i64, String)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT r.id, COALESCE(r.title, 'Запись'), r.created_at_ms, COALESCE(a.summary, '')
         FROM recordings r
         LEFT JOIN analyses a ON a.conversation_id = r.id
         ORDER BY r.created_at_ms DESC
         LIMIT 60",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        }) {
            for row in rows.flatten() {
                candidate_ids.push(row);
            }
        }
    }

    let mut scored: Vec<(usize, String, String, i64, String)> = Vec::new();
    for (id, title, created_ms, summary) in candidate_ids {
        let mut hay = format!("{title} {summary}").to_lowercase();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT e.name FROM conversation_entities ce
             JOIN entities e ON e.id = ce.entity_id
             WHERE ce.conversation_id = ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![&id], |r| r.get::<_, String>(0)) {
                for name in rows.flatten() {
                    hay.push(' ');
                    hay.push_str(&name.to_lowercase());
                }
            }
        }
        let mut score = 0usize;
        for kw in &keywords {
            if hay.contains(kw) {
                score += 1;
            }
        }
        if score > 0 {
            scored.push((score, id, title, created_ms, summary));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.3.cmp(&a.3)));
    scored.truncate(5);

    let mut hits = Vec::with_capacity(scored.len());
    for (_, id, title, created_ms, summary) in scored {
        let mut open_tasks = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT owner, task FROM action_items WHERE conversation_id = ?1 AND done = 0 LIMIT 8",
        ) {
            if let Ok(rows) = stmt.query_map(params![&id], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
            }) {
                for (owner, task) in rows.flatten() {
                    if let Some(o) = owner.filter(|s| !s.trim().is_empty()) {
                        open_tasks.push(format!("**{o}:** {task}"));
                    } else {
                        open_tasks.push(task);
                    }
                }
            }
        }
        let mut screen_hints = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT COALESCE(caption, ''), COALESCE(window_title, ''), COALESCE(ocr_text, '')
             FROM screenshots
             WHERE conversation_id = ?1 AND has_redaction = 0 AND status != 'dismissed'
             ORDER BY pinned DESC, score_bps DESC
             LIMIT 3",
        ) {
            if let Ok(rows) = stmt.query_map(params![&id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (caption, win, ocr) in rows.flatten() {
                    let snippet = if !caption.trim().is_empty() {
                        caption.trim().to_owned()
                    } else if !ocr.trim().is_empty() {
                        ocr.split_whitespace()
                            .take(18)
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        win.trim().to_owned()
                    };
                    if !snippet.is_empty() {
                        screen_hints.push(snippet);
                    }
                }
            }
        }
        hits.push(RelatedMeetingHit {
            id,
            title,
            date: format_date_iso(created_ms),
            summary,
            open_tasks,
            screen_hints,
        });
    }
    hits
}

fn build_fallback_brief(
    meeting: &CalendarMeeting,
    hits: &[RelatedMeetingHit],
    is_en: bool,
) -> String {
    let mut lines = Vec::new();
    lines.push(if is_en {
        format!("## Pre-Meeting Brief: {}", meeting.title)
    } else {
        format!("## Бриф перед встречей: {}", meeting.title)
    });
    if !meeting.attendees.is_empty() {
        let names = meeting
            .attendees
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(if is_en {
            format!("**Participants:** {names}")
        } else {
            format!("**Участники:** {names}")
        });
    }
    if hits.is_empty() {
        lines.push(if is_en {
            "\nNo matching past meetings found in your local library yet.".to_owned()
        } else {
            "\nПохожих прошлых встреч в локальной библиотеке пока не найдено.".to_owned()
        });
        return lines.join("\n");
    }
    lines.push(if is_en {
        "\n### 1. Context from Previous Meetings".to_owned()
    } else {
        "\n### 1. Контекст прошлых встреч".to_owned()
    });
    for hit in hits {
        let short_sum: String = hit.summary.trim().chars().take(260).collect();
        if short_sum.is_empty() {
            lines.push(format!("- **{} · {}**", hit.date, hit.title));
        } else {
            lines.push(format!("- **{} · {}** — {short_sum}", hit.date, hit.title));
        }
    }
    let tasks: Vec<&String> = hits
        .iter()
        .flat_map(|h| h.open_tasks.iter())
        .take(10)
        .collect();
    if !tasks.is_empty() {
        lines.push(if is_en {
            "\n### 2. Open Action Items & Promises".to_owned()
        } else {
            "\n### 2. Открытые задачи и обещания".to_owned()
        });
        for t in tasks {
            lines.push(format!("- [ ] {t}"));
        }
    }
    let screens: Vec<&String> = hits
        .iter()
        .flat_map(|h| h.screen_hints.iter())
        .take(4)
        .collect();
    if !screens.is_empty() {
        lines.push(if is_en {
            "\n### 3. Reference Screen Context".to_owned()
        } else {
            "\n### 3. Контекст с экрана".to_owned()
        });
        for s in screens {
            lines.push(format!("- {s}"));
        }
    }
    lines.join("\n")
}

pub struct PreMeetingBriefContext {
    hits: Vec<RelatedMeetingHit>,
    pub related_ids: Vec<String>,
}

pub fn collect_brief_context(
    conn: &Connection,
    meeting: &CalendarMeeting,
) -> PreMeetingBriefContext {
    let hits = find_related_calls(conn, meeting);
    let related_ids = hits.iter().map(|h| h.id.clone()).collect();
    PreMeetingBriefContext { hits, related_ids }
}

pub fn render_pre_meeting_brief(
    meeting: &CalendarMeeting,
    ctx: &PreMeetingBriefContext,
    ai_settings: &AiSettings,
    ui_language: &str,
    log_path: Option<&Path>,
) -> Result<String, String> {
    let is_en = ui_language.eq_ignore_ascii_case("en");
    let hits = &ctx.hits;

    let brief = if ai_settings.provider != AiProvider::Disabled && !hits.is_empty() {
        let fallback = build_fallback_brief(meeting, hits, is_en);
        match resolve_ai_runtime(ai_settings, true, true) {
            Ok(runtime) => {
                let is_local = runtime.base_url == APPLE_INTELLIGENCE_SENTINEL
                    || is_local_url(&runtime.base_url);
                let client =
                    build_async_client(Duration::from_secs(if is_local { 90 } else { 45 }))?;
                let mut prompt_ctx = String::new();
                for hit in hits {
                    prompt_ctx
                        .push_str(&format!("CALL date={} title=\"{}\"\n", hit.date, hit.title));
                    if !hit.summary.trim().is_empty() {
                        prompt_ctx.push_str(&format!("Summary: {}\n", hit.summary.trim()));
                    }
                    for t in &hit.open_tasks {
                        prompt_ctx.push_str(&format!("Open task: {t}\n"));
                    }
                    for sc in &hit.screen_hints {
                        prompt_ctx.push_str(&format!("Screen: {sc}\n"));
                    }
                    prompt_ctx.push('\n');
                }
                let system = if is_en {
                    "Create a crisp 1-screen pre-meeting brief in Markdown with 3 sections: 1) Last meeting context, 2) Open promises/tasks, 3) Suggested questions for today. Stick strictly to facts provided."
                } else {
                    "Составь лаконичный бриф на один экран в Markdown с 3 разделами: 1) Контекст последней встречи, 2) Открытые обещания и задачи, 3) Что стоит уточнить сегодня. Используй только факты из контекста."
                };
                let user = format!(
                    "Upcoming meeting: {}\nAttendees: {}\n\nPast calls:\n{prompt_ctx}",
                    meeting.title,
                    meeting
                        .attendees
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                let msgs = vec![json!({ "role": "user", "content": user })];
                chat_completion_messages_with_budget(
                    &client,
                    &runtime.base_url,
                    &runtime.api_key,
                    &runtime.model,
                    system,
                    &msgs,
                    false,
                    1200,
                    None,
                    log_path,
                )
                .map(|raw| {
                    let no_think = crate::ai::strip_think_tags_preserving_edges(&raw);
                    let cleaned = crate::ai::strip_markdown_outer_fence(&no_think);
                    if cleaned.is_empty() {
                        fallback.clone()
                    } else {
                        cleaned
                    }
                })
                .unwrap_or(fallback)
            }
            Err(_) => fallback,
        }
    } else {
        build_fallback_brief(meeting, hits, is_en)
    };
    Ok(brief)
}

pub fn save_cached_brief(
    conn: &Connection,
    meeting: &CalendarMeeting,
    brief: &str,
    related_ids: &[String],
) -> Result<(), String> {
    let related_json = serde_json::to_string(related_ids).unwrap_or_else(|_| "[]".to_owned());
    let now_ms = crate::storage_io::now_unix_ms();
    conn.execute(
        "INSERT OR REPLACE INTO calendar_briefs (event_uid, event_title, start_ms, brief_markdown, related_ids_json, generated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            meeting.uid,
            meeting.title,
            meeting.start_ms,
            brief,
            related_json,
            now_ms
        ],
    )
    .map_err(|e| format!("Save calendar brief: {e}"))?;
    Ok(())
}

#[cfg(test)]
pub fn generate_pre_meeting_brief(
    conn: &Connection,
    meeting: &CalendarMeeting,
    ai_settings: &AiSettings,
    ui_language: &str,
    log_path: Option<&Path>,
) -> Result<(String, Vec<String>), String> {
    let ctx = collect_brief_context(conn, meeting);
    let brief = render_pre_meeting_brief(meeting, &ctx, ai_settings, ui_language, log_path)?;
    save_cached_brief(conn, meeting, &brief, &ctx.related_ids)?;
    Ok((brief, ctx.related_ids))
}

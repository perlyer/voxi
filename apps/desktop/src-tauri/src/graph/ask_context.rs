use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use rusqlite::{params, Connection, OptionalExtension};
use voxi_domain::{AnalysisNotesV1, AnalysisV1, ConversationId, TranscriptTurn};
use voxi_whisper::format_timestamp_mm_ss;

use super::{
    query::{build_fts_or_query, extract_search_tokens},
    schema::{default_untitled, load_entity_names_for_conversation},
};
use crate::{
    ai_types::{
        AiProjectRule, AskCallContext, AskCitation, AskMessageRecord, AskScope, AskSessionDetail,
        AskSessionSummary,
    },
    storage_io::{format_date_iso, NOTES_FILE},
};

const MAX_OVERVIEW_CALLS: usize = 24;
const MAX_DEEP_EXCERPT_CALLS: usize = 8;

fn format_local_date(conn: &Connection, ms: i64) -> String {
    conn.query_row(
        "SELECT strftime('%Y-%m-%d', ?1 / 1000.0, 'unixepoch', 'localtime')",
        params![ms],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .filter(|s| s.len() == 10)
    .unwrap_or_else(|| format_date_iso(ms))
}

fn load_notes_fallback_summary(recordings_root: &Path, conversation_id: &str) -> String {
    let notes_path = recordings_root.join(conversation_id).join(NOTES_FILE);
    let Ok(bytes) = fs::read(notes_path) else {
        return String::new();
    };
    let Ok(doc) = serde_json::from_slice::<AnalysisNotesV1>(&bytes) else {
        return String::new();
    };
    let Some(first) = doc.items.first() else {
        return String::new();
    };
    first
        .markdown
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(500)
        .collect()
}

fn load_user_notes_text(
    conn: &Connection,
    recordings_root: &Path,
    conversation_id: &str,
) -> String {
    let from_db: Option<String> = conn
        .query_row(
            "SELECT user_notes FROM recordings WHERE id = ?1",
            params![conversation_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    if let Some(text) = from_db {
        if !text.trim().is_empty() {
            return text;
        }
    }
    let memo_path = recordings_root.join(conversation_id).join("memo.md");
    fs::read_to_string(memo_path).unwrap_or_default()
}

fn select_ask_excerpts(
    turns: &[TranscriptTurn],
    tokens: &[String],
    max_turns: usize,
    max_chars: usize,
) -> Vec<String> {
    if turns.is_empty() || max_turns == 0 {
        return Vec::new();
    }

    let mut chosen: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut total_chars = 0usize;

    let format_turn = |idx: usize| -> Option<(usize, String)> {
        let turn = &turns[idx];
        let text: String = turn
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(360)
            .collect();
        if text.is_empty() {
            return None;
        }
        let line = format!(
            "[{}] {}: {}",
            format_timestamp_mm_ss(turn.start_ms),
            turn.speaker.trim(),
            text
        );
        let len = line.chars().count();
        Some((len, line))
    };

    // Prioritize high-scoring keyword hits first so matches from the end of long calls are kept.
    if !tokens.is_empty() {
        let mut scored: Vec<(usize, usize)> = turns
            .iter()
            .enumerate()
            .filter_map(|(idx, turn)| {
                let lower = turn.text.to_lowercase();
                let score = tokens
                    .iter()
                    .filter(|tok| lower.contains(tok.as_str()))
                    .count();
                (score > 0).then_some((score, idx))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (_, idx) in scored.into_iter().take(max_turns / 2 + 2) {
            if let Some((len, _)) = format_turn(idx) {
                if total_chars + len > max_chars && !chosen.is_empty() {
                    break;
                }
                if seen.insert(idx) {
                    total_chars += len;
                    chosen.push(idx);
                }
            }
        }
    }

    let step = turns.len().div_ceil(max_turns).max(1);
    for idx in (0..turns.len()).step_by(step) {
        if chosen.len() >= max_turns {
            break;
        }
        if let Some((len, _)) = format_turn(idx) {
            if total_chars + len > max_chars && !chosen.is_empty() {
                continue;
            }
            if seen.insert(idx) {
                total_chars += len;
                chosen.push(idx);
            }
        }
    }
    chosen.sort_unstable();

    chosen
        .into_iter()
        .filter_map(|idx| format_turn(idx).map(|(_, line)| line))
        .collect()
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("PRAGMA table_info({table})"))
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |row| row.get::<_, String>(1))
                .ok()
                .map(|rows| {
                    rows.filter_map(Result::ok)
                        .any(|name| name.eq_ignore_ascii_case(column))
                })
        })
        .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn load_ask_context_for_id(
    conn: &Connection,
    recordings_root: &Path,
    conversation_id: &str,
    tokens: &[String],
    include_deep_excerpts: bool,
    max_turns: usize,
    max_chars: usize,
    ui_language: &str,
) -> Option<AskCallContext> {
    let untitled = default_untitled(ui_language);
    let has_project = table_has_column(conn, "recordings", "project_id");
    let sql = if has_project {
        "SELECT COALESCE(r.title, ?2), r.created_at_ms, r.project_id, a.payload_json
         FROM recordings r
         LEFT JOIN analyses a ON a.conversation_id = r.id
         WHERE r.id = ?1"
    } else {
        "SELECT COALESCE(r.title, ?2), r.created_at_ms, NULL, a.payload_json
         FROM recordings r
         LEFT JOIN analyses a ON a.conversation_id = r.id
         WHERE r.id = ?1"
    };
    let row: (String, i64, Option<String>, Option<String>) = conn
        .query_row(sql, params![conversation_id, untitled], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()
        .ok()??;

    let (title, created_at_ms, project, payload_json) = row;
    let date = format_local_date(conn, created_at_ms);
    let analysis = payload_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<AnalysisV1>(raw).ok());
    let mut summary = analysis
        .as_ref()
        .map(|a| a.summary.clone())
        .unwrap_or_default();
    if summary.trim().is_empty() {
        summary = load_notes_fallback_summary(recordings_root, conversation_id);
    }
    let user_notes = load_user_notes_text(conn, recordings_root, conversation_id);
    let entities = load_entity_names_for_conversation(conn, conversation_id);
    let action_items = analysis
        .as_ref()
        .map(|a| {
            a.action_items
                .iter()
                .map(|item| match &item.owner {
                    Some(owner) => format!("{owner}: {}", item.task),
                    None => item.task.clone(),
                })
                .collect()
        })
        .unwrap_or_default();

    let excerpts = if include_deep_excerpts {
        let turns = crate::state::load_turns_from_dir(recordings_root, conversation_id);
        let mut ex = select_ask_excerpts(&turns, tokens, max_turns, max_chars);
        ex.extend(select_screenshot_excerpts(conn, conversation_id, tokens));
        ex
    } else {
        Vec::new()
    };

    Some(AskCallContext {
        conversation_id: conversation_id.to_owned(),
        title,
        created_at_ms,
        date,
        project,
        summary,
        user_notes,
        entities,
        action_items,
        excerpts,
    })
}

fn select_screenshot_excerpts(
    conn: &Connection,
    conversation_id: &str,
    tokens: &[String],
) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT timestamp_ms, COALESCE(window_title, app_name, ''), COALESCE(ocr_text, ''), COALESCE(caption, ''), status, pinned
         FROM screenshots
         WHERE conversation_id = ?1 AND status != 'dismissed'
         ORDER BY pinned DESC, score_bps DESC, timestamp_ms ASC
         LIMIT 24",
    ) else {
        return Vec::new();
    };
    let rows: Vec<(u64, String, String, String, String, i64)> = stmt
        .query_map(params![conversation_id], |r| {
            Ok((
                r.get::<_, i64>(0)?.max(0) as u64,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .ok()
        .map(|iter| iter.filter_map(Result::ok).collect())
        .unwrap_or_default();

    let mut scored: Vec<(usize, u64, String)> = rows
        .into_iter()
        .filter_map(|(ts, win, ocr, cap, status, pinned)| {
            let body = [cap.trim(), ocr.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" | ");
            if body.is_empty() && win.trim().is_empty() {
                return None;
            }
            let lower = format!("{win} {body}").to_lowercase();
            let token_hits = tokens.iter().filter(|t| lower.contains(t.as_str())).count();
            if token_hits == 0 && status != "promoted" && pinned == 0 {
                return None;
            }
            let snippet: String = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(240)
                .collect();
            let header = if win.trim().is_empty() {
                format!("[SCREEN {}]", format_timestamp_mm_ss(ts))
            } else {
                format!("[SCREEN {} — {}]", format_timestamp_mm_ss(ts), win.trim())
            };
            let line = if snippet.is_empty() {
                header
            } else {
                format!("{header}: {snippet}")
            };
            Some((token_hits, ts, line))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(6)
        .map(|(_, _, line)| line)
        .collect()
}

pub fn gather_ask_context(
    conn: &Connection,
    recordings_root: &Path,
    question: &str,
    scope_conversation_id: Option<&str>,
) -> Vec<AskCallContext> {
    gather_ask_context_for_lang(conn, recordings_root, question, scope_conversation_id, "ru")
}

pub fn gather_ask_context_for_lang(
    conn: &Connection,
    recordings_root: &Path,
    question: &str,
    scope_conversation_id: Option<&str>,
    ui_language: &str,
) -> Vec<AskCallContext> {
    let scope = match scope_conversation_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => AskScope {
            mode: "current".to_owned(),
            conversation_id: Some(id.to_owned()),
            ..Default::default()
        },
        None => AskScope {
            mode: "all".to_owned(),
            ..Default::default()
        },
    };
    gather_ask_context_scoped(
        conn,
        recordings_root,
        question,
        &scope,
        &[],
        ui_language,
        true,
    )
}

fn recording_matches_project(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
    project_id: Option<&str>,
    target: &str,
    rules: &[AiProjectRule],
) -> bool {
    let target_lower = target.trim().to_lowercase();
    if target_lower.is_empty() {
        return true;
    }
    if target_lower == "__none__" {
        return project_id.map_or(true, |p| p.trim().is_empty());
    }
    if let Some(pid) = project_id {
        if pid.trim().to_lowercase() == target_lower {
            return true;
        }
    }
    if let Some(rule) = rules
        .iter()
        .find(|r| r.id.to_lowercase() == target_lower || r.name.to_lowercase() == target_lower)
    {
        if project_id.is_some_and(|pid| pid == rule.id) {
            return true;
        }
        let title_lower = title.to_lowercase();
        if rule.match_keywords.iter().any(|kw| {
            let clean = kw.trim().to_lowercase();
            !clean.is_empty() && title_lower.contains(&clean)
        }) {
            return true;
        }
    }
    load_entity_names_for_conversation(conn, conversation_id)
        .iter()
        .any(|name| name.to_lowercase() == target_lower)
}

fn rank_conversations_by_fts(
    conn: &Connection,
    tokens: &[String],
    allowed: Option<&HashSet<String>>,
) -> HashMap<String, f64> {
    let mut scores: HashMap<String, f64> = HashMap::new();
    let Some(fts_query) = build_fts_or_query(tokens) else {
        return scores;
    };
    let queries = [
        (
            "SELECT f.conversation_id, bm25(conversations_fts) AS rank
             FROM conversations_fts f
             WHERE conversations_fts MATCH ?1
             ORDER BY rank ASC LIMIT 40",
            1.0_f64,
        ),
        (
            "SELECT s.conversation_id, bm25(screenshots_fts) AS rank
             FROM screenshots_fts s
             WHERE screenshots_fts MATCH ?1
             ORDER BY rank ASC LIMIT 40",
            0.9_f64,
        ),
        (
            "SELECT m.conversation_id, bm25(memos_fts) AS rank
             FROM memos_fts m
             WHERE memos_fts MATCH ?1
             ORDER BY rank ASC LIMIT 40",
            1.2_f64,
        ),
    ];
    for (sql, weight) in queries {
        if let Ok(mut stmt) = conn.prepare(sql) {
            if let Ok(rows) = stmt.query_map(params![fts_query], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
            }) {
                for (id, bm25) in rows.flatten() {
                    if let Some(filter) = allowed {
                        if !filter.contains(&id) {
                            continue;
                        }
                    }
                    let relevance = (-bm25).max(0.1) * weight;
                    let entry = scores.entry(id).or_insert(0.0);
                    *entry += relevance;
                }
            }
        }
    }
    scores
}

/// 2-tier scoped retrieval for Ask Voxi 2.0:
/// - Tier A (overview): up to 24 calls in chronological order (`created_at_ms ASC`) with date, summary, user memo, and action items.
/// - Tier B (deep excerpts): top 8 most relevant calls get transcript + screenshot OCR excerpts.
pub fn gather_ask_context_scoped(
    conn: &Connection,
    recordings_root: &Path,
    question: &str,
    scope: &AskScope,
    project_rules: &[AiProjectRule],
    ui_language: &str,
    is_local_model: bool,
) -> Vec<AskCallContext> {
    let tokens = extract_search_tokens(question, 12);
    let mode = scope.mode.trim().to_ascii_lowercase();

    if mode == "current" {
        if let Some(conv_id) = scope
            .conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let max_chars = if is_local_model { 11_000 } else { 22_000 };
            return load_ask_context_for_id(
                conn,
                recordings_root,
                conv_id,
                &tokens,
                true,
                50,
                max_chars,
                ui_language,
            )
            .into_iter()
            .collect();
        }
    }

    let mut candidates: Vec<(String, i64)> = Vec::new();
    let mut allowed_set: HashSet<String> = HashSet::new();

    if mode == "selected" && !scope.conversation_ids.is_empty() {
        for raw_id in &scope.conversation_ids {
            let trimmed = raw_id.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(Some((id, ts))) = conn
                .query_row(
                    "SELECT id, created_at_ms FROM recordings WHERE id = ?1",
                    params![trimmed],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()
            {
                if allowed_set.insert(id.clone()) {
                    candidates.push((id, ts));
                }
            }
        }
    } else {
        let has_project = table_has_column(conn, "recordings", "project_id");
        let sql = if has_project {
            "SELECT id, COALESCE(title, ''), created_at_ms, project_id, status
             FROM recordings
             WHERE (?1 IS NULL OR created_at_ms >= ?1)
               AND (?2 IS NULL OR created_at_ms <= ?2)
             ORDER BY created_at_ms DESC
             LIMIT 200"
        } else {
            "SELECT id, COALESCE(title, ''), created_at_ms, NULL, status
             FROM recordings
             WHERE (?1 IS NULL OR created_at_ms >= ?1)
               AND (?2 IS NULL OR created_at_ms <= ?2)
             ORDER BY created_at_ms DESC
             LIMIT 200"
        };
        if let Ok(mut stmt) = conn.prepare(sql) {
            if let Ok(rows) = stmt.query_map(params![scope.date_from_ms, scope.date_to_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }) {
                let project_filter = if mode == "project" {
                    scope
                        .project
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                };
                for (id, title, ts, pid, _status) in rows.flatten() {
                    if let Some(target_proj) = project_filter {
                        if !recording_matches_project(
                            conn,
                            &id,
                            &title,
                            pid.as_deref(),
                            target_proj,
                            project_rules,
                        ) {
                            continue;
                        }
                    }
                    if allowed_set.insert(id.clone()) {
                        candidates.push((id, ts));
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    let fts_scores = rank_conversations_by_fts(conn, &tokens, Some(&allowed_set));

    let mut ranked: Vec<(String, i64, f64)> = candidates
        .into_iter()
        .map(|(id, ts)| {
            let score = fts_scores.get(&id).copied().unwrap_or(0.0);
            (id, ts, score)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
    });

    let deep_limit = if is_local_model {
        5
    } else {
        MAX_DEEP_EXCERPT_CALLS
    };
    let deep_ids: HashSet<String> = ranked
        .iter()
        .take(deep_limit)
        .map(|(id, _, _)| id.clone())
        .collect();

    let mut selected: Vec<(String, i64)> = ranked
        .into_iter()
        .take(MAX_OVERVIEW_CALLS)
        .map(|(id, ts, _)| (id, ts))
        .collect();
    selected.sort_by_key(|(_, ts)| *ts);

    let per_call_chars = if is_local_model { 2_200 } else { 4_000 };
    let per_call_turns = if is_local_model { 10 } else { 14 };

    selected
        .into_iter()
        .filter_map(|(id, _)| {
            let deep = deep_ids.contains(&id);
            load_ask_context_for_id(
                conn,
                recordings_root,
                &id,
                &tokens,
                deep,
                per_call_turns,
                per_call_chars,
                ui_language,
            )
        })
        .collect()
}

pub fn list_ask_sessions(conn: &Connection) -> Vec<AskSessionSummary> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, title, scope_json, created_at_ms, updated_at_ms
         FROM ask_sessions
         ORDER BY updated_at_ms DESC
         LIMIT 50",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], |row| {
        let scope_raw: String = row.get(2)?;
        let scope = serde_json::from_str::<AskScope>(&scope_raw).unwrap_or_default();
        Ok(AskSessionSummary {
            id: row.get(0)?,
            title: row.get(1)?,
            scope,
            created_at_ms: row.get(3)?,
            updated_at_ms: row.get(4)?,
        })
    })
    .ok()
    .map(|rows| rows.filter_map(Result::ok).collect())
    .unwrap_or_default()
}

pub fn get_ask_session(conn: &Connection, session_id: &str) -> Result<AskSessionDetail, String> {
    let session = conn
        .query_row(
            "SELECT id, title, scope_json, created_at_ms, updated_at_ms
             FROM ask_sessions WHERE id = ?1",
            params![session_id],
            |row| {
                let scope_raw: String = row.get(2)?;
                let scope = serde_json::from_str::<AskScope>(&scope_raw).unwrap_or_default();
                Ok(AskSessionSummary {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    scope,
                    created_at_ms: row.get(3)?,
                    updated_at_ms: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Ask session not found".to_owned())?;

    let mut stmt = conn
        .prepare(
            "SELECT id, role, content, citations_json, model, created_at_ms
             FROM ask_messages
             WHERE session_id = ?1
             ORDER BY created_at_ms ASC, rowid ASC",
        )
        .map_err(|e| e.to_string())?;
    let messages = stmt
        .query_map(params![session_id], |row| {
            let cit_raw: Option<String> = row.get(3)?;
            let citations = cit_raw
                .as_deref()
                .and_then(|s| serde_json::from_str::<Vec<AskCitation>>(s).ok())
                .unwrap_or_default();
            Ok(AskMessageRecord {
                id: row.get(0)?,
                role: row.get(1)?,
                content: row.get(2)?,
                citations,
                model: row.get(4)?,
                created_at_ms: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    Ok(AskSessionDetail { session, messages })
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_ask_session_turn(
    conn: &Connection,
    session_id: Option<&str>,
    scope: &AskScope,
    question: &str,
    answer: &str,
    citations: &[AskCitation],
    model: &str,
    now_ms: i64,
) -> Result<String, String> {
    let sid = match session_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) => existing.to_owned(),
        None => ConversationId::new().to_string(),
    };
    let title: String = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(72)
        .collect();
    let scope_json = serde_json::to_string(scope).unwrap_or_else(|_| "{}".to_owned());

    conn.execute(
        "INSERT INTO ask_sessions (id, title, scope_json, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(id) DO UPDATE SET scope_json = excluded.scope_json, updated_at_ms = excluded.updated_at_ms",
        params![sid, if title.is_empty() { "Chat" } else { &title }, scope_json, now_ms],
    )
    .map_err(|e| e.to_string())?;

    let user_msg_id = format!("u_{}", ConversationId::new());
    let asst_msg_id = format!("a_{}", ConversationId::new());
    let cit_json = serde_json::to_string(citations).unwrap_or_else(|_| "[]".to_owned());

    conn.execute(
        "INSERT INTO ask_messages (id, session_id, role, content, citations_json, model, created_at_ms)
         VALUES (?1, ?2, 'user', ?3, NULL, NULL, ?4)",
        params![user_msg_id, sid, question, now_ms],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO ask_messages (id, session_id, role, content, citations_json, model, created_at_ms)
         VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, ?6)",
        params![asst_msg_id, sid, answer, cit_json, model, now_ms + 1],
    )
    .map_err(|e| e.to_string())?;

    Ok(sid)
}

pub fn delete_ask_session(conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM ask_messages WHERE session_id = ?1",
        params![session_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM ask_sessions WHERE id = ?1",
        params![session_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

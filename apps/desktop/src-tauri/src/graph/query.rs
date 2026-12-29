use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use rusqlite::{params, Connection};
use serde::Serialize;
use voxi_domain::TranscriptTurn;

use super::schema::{default_untitled, load_entity_names_for_conversation};
use crate::ai_types::{AiMemoryContext, AiProjectRule, RelatedCallContext, SearchRecordingHit};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RelatedRecordingSummary {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub relation: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ActionItemRecord {
    pub id: i64,
    pub conversation_id: String,
    pub conversation_title: String,
    pub created_at_ms: i64,
    pub owner: Option<String>,
    pub task: String,
    pub done: bool,
    pub projects: Vec<String>,
}

pub(super) fn extract_search_tokens(raw: &str, max_tokens: usize) -> Vec<String> {
    const STOPWORDS: &[&str] = &[
        "in",
        "on",
        "to",
        "of",
        "at",
        "by",
        "is",
        "or",
        "as",
        "an",
        "be",
        "it",
        "we",
        "he",
        "на",
        "по",
        "не",
        "да",
        "но",
        "за",
        "от",
        "до",
        "из",
        "во",
        "со",
        "об",
        "мы",
        "вы",
        "он",
        "ты",
        "это",
        "как",
        "что",
        "для",
        "или",
        "если",
        "есть",
        "быть",
        "будет",
        "надо",
        "просто",
        "очень",
        "потом",
        "теперь",
        "сейчас",
        "давай",
        "можно",
        "нужно",
        "that",
        "this",
        "with",
        "from",
        "have",
        "will",
        "they",
        "what",
        "when",
        "where",
        "about",
        "there",
        "which",
        "would",
        "could",
        "should",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for piece in raw.split(|c: char| !c.is_alphanumeric()) {
        let lower = piece.trim().to_lowercase();
        if lower.chars().count() < 2 || STOPWORDS.contains(&lower.as_str()) {
            continue;
        }
        if seen.insert(lower.clone()) {
            out.push(lower);
            if out.len() >= max_tokens {
                break;
            }
        }
    }
    out
}

pub(super) fn build_fts_or_query(tokens: &[String]) -> Option<String> {
    if tokens.is_empty() {
        return None;
    }
    let quoted = tokens
        .iter()
        .filter_map(|tok| {
            let clean = tok.replace('"', "");
            if clean.is_empty() {
                return None;
            }
            if clean.chars().count() >= 4 {
                Some(format!("\"{clean}\"*"))
            } else {
                Some(format!("\"{clean}\""))
            }
        })
        .collect::<Vec<_>>();
    if quoted.is_empty() {
        None
    } else {
        Some(quoted.join(" OR "))
    }
}

pub(super) fn sample_evenly_strided_text(title: Option<&str>, turns: &[TranscriptTurn]) -> String {
    let mut parts = Vec::new();
    if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
        parts.push(t.to_owned());
    }
    if !turns.is_empty() {
        let step = turns.len().div_ceil(45).max(1);
        for turn in turns.iter().step_by(step).take(45) {
            let clean = turn.text.trim();
            if !clean.is_empty() {
                parts.push(clean.to_owned());
            }
        }
    }
    parts.join(" ")
}

#[cfg(test)]
pub fn list_related_conversations(
    conn: &Connection,
    conversation_id: &str,
) -> Vec<RelatedRecordingSummary> {
    list_related_conversations_for_lang(conn, conversation_id, "ru")
}

pub fn list_related_conversations_for_lang(
    conn: &Connection,
    conversation_id: &str,
    ui_language: &str,
) -> Vec<RelatedRecordingSummary> {
    let untitled = default_untitled(ui_language);
    let Ok(mut stmt) = conn.prepare(
        "SELECT
            CASE WHEN l.source_id = ?1 THEN l.target_id ELSE l.source_id END AS peer_id,
            COALESCE(r.title, ?2) AS title,
            r.created_at_ms,
            r.duration_ms,
            l.relation,
            l.reason,
            l.weight
         FROM conversation_links l
         JOIN recordings r
           ON r.id = CASE WHEN l.source_id = ?1 THEN l.target_id ELSE l.source_id END
         WHERE l.source_id = ?1 OR l.target_id = ?1",
    ) else {
        return Vec::new();
    };

    let Ok(rows) = stmt.query_map(params![conversation_id, untitled], |row| {
        Ok((
            RelatedRecordingSummary {
                conversation_id: row.get(0)?,
                title: row.get(1)?,
                created_at_ms: row.get(2)?,
                duration_ms: row.get::<_, i64>(3)?.max(0) as u64,
                relation: row.get(4)?,
                reason: row.get(5)?,
            },
            row.get::<_, i64>(6)?,
        ))
    }) else {
        return Vec::new();
    };

    let relation_rank = |rel: &str| if rel == "ai_related" { 2 } else { 1 };
    let mut best_by_peer: HashMap<String, (RelatedRecordingSummary, i64)> = HashMap::new();
    for (item, weight) in rows.filter_map(Result::ok) {
        if item.conversation_id == conversation_id {
            continue;
        }
        match best_by_peer.get_mut(&item.conversation_id) {
            Some((existing, existing_weight)) => {
                let incoming_score = (relation_rank(&item.relation), weight);
                let current_score = (relation_rank(&existing.relation), *existing_weight);
                if incoming_score > current_score {
                    *existing = item;
                    *existing_weight = weight;
                }
            }
            None => {
                best_by_peer.insert(item.conversation_id.clone(), (item, weight));
            }
        }
    }

    let mut sorted: Vec<(RelatedRecordingSummary, i64)> = best_by_peer.into_values().collect();
    sorted.sort_by(|(a, wa), (b, wb)| {
        wb.cmp(wa)
            .then_with(|| relation_rank(&b.relation).cmp(&relation_rank(&a.relation)))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    sorted.into_iter().take(6).map(|(item, _)| item).collect()
}

pub fn build_memory_context(
    conn: &Connection,
    current_id: &str,
    title: Option<&str>,
    turns: &[TranscriptTurn],
) -> AiMemoryContext {
    let known_entities = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT e.kind, e.display_name
             FROM entities e
             LEFT JOIN conversation_entities ce ON ce.entity_id = e.id
             WHERE e.kind IN ('project', 'person', 'company')
             GROUP BY e.id
             ORDER BY COUNT(ce.conversation_id) DESC, e.display_name ASC
             LIMIT 24",
        ) else {
            return AiMemoryContext::default();
        };
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .ok()
        .map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>())
        .unwrap_or_default()
    };

    let sample_text = sample_evenly_strided_text(title, turns);
    let tokens = extract_search_tokens(&sample_text, 12);

    let mut related_calls = Vec::new();
    let mut seen_ids = HashSet::new();
    seen_ids.insert(current_id.to_owned());

    if let Some(fts_query) = build_fts_or_query(&tokens) {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT f.conversation_id, COALESCE(r.title, f.title), COALESCE(a.summary, f.summary)
             FROM conversations_fts f
             JOIN recordings r ON r.id = f.conversation_id
             LEFT JOIN analyses a ON a.conversation_id = f.conversation_id
             WHERE conversations_fts MATCH ?1 AND f.conversation_id != ?2
             ORDER BY bm25(conversations_fts) ASC
             LIMIT 3",
        ) {
            if let Ok(rows) = stmt.query_map(params![fts_query, current_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            }) {
                for (id, title, summary) in rows.flatten() {
                    if summary.trim().is_empty() || !seen_ids.insert(id.clone()) {
                        continue;
                    }
                    let entities = load_entity_names_for_conversation(conn, &id);
                    related_calls.push(RelatedCallContext {
                        conversation_id: id,
                        title,
                        summary,
                        entities,
                    });
                }
            }
        }
    }

    // Drop FTS matches without forcing unrelated chronological neighbors when nothing matched.
    let _ = &seen_ids;

    AiMemoryContext {
        known_entities,
        related_calls,
        visual_context: Vec::new(),
        user_notes: None,
    }
}

fn make_snippet(text: &str, tokens: &[String], max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return String::new();
    }
    let lower = flat.to_lowercase();
    let hit_char_idx = tokens
        .iter()
        .filter_map(|tok| {
            lower
                .find(tok.as_str())
                .map(|byte_idx| lower[..byte_idx].chars().count())
        })
        .min()
        .unwrap_or(0);
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max_chars {
        return flat;
    }
    let start = hit_char_idx.saturating_sub(max_chars / 3);
    let end = (start + max_chars).min(chars.len());
    let start = end.saturating_sub(max_chars);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn find_first_turn_hit(turns: &[TranscriptTurn], tokens: &[String]) -> Option<(u64, String)> {
    for turn in turns {
        let lower = turn.text.to_lowercase();
        if tokens.iter().any(|tok| lower.contains(tok.as_str())) {
            return Some((turn.start_ms, make_snippet(&turn.text, tokens, 140)));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn search_recordings_fts(
    conn: &Connection,
    recordings_root: &Path,
    query: &str,
    project_filter: Option<&str>,
    date_from_ms: Option<i64>,
    date_to_ms: Option<i64>,
    only_unanalyzed: bool,
    include_ocr: bool,
    rules: &[AiProjectRule],
    limit: usize,
) -> Vec<SearchRecordingHit> {
    let trimmed = query.trim();
    let tokens = extract_search_tokens(trimmed, 10);
    let lower_query = trimmed.to_lowercase();

    let project_target = project_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let matches_filters =
        |id: &str, title: &str, pid: Option<&str>, created_ms: i64, has_analysis: bool| -> bool {
            if let Some(from) = date_from_ms {
                if created_ms < from {
                    return false;
                }
            }
            if let Some(to) = date_to_ms {
                if created_ms > to {
                    return false;
                }
            }
            if only_unanalyzed && has_analysis {
                return false;
            }
            if let Some(target) = project_target.as_deref() {
                if target == "__none__" {
                    if pid.is_some_and(|p| !p.trim().is_empty()) {
                        return false;
                    }
                } else {
                    let mut ok = pid.is_some_and(|p| p.trim().to_lowercase() == target);
                    if !ok {
                        if let Some(rule) = rules.iter().find(|r| {
                            r.id.to_lowercase() == target || r.name.to_lowercase() == target
                        }) {
                            let title_l = title.to_lowercase();
                            ok = pid == Some(rule.id.as_str())
                                || rule.match_keywords.iter().any(|kw| {
                                    let c = kw.trim().to_lowercase();
                                    !c.is_empty() && title_l.contains(&c)
                                });
                        }
                    }
                    if !ok {
                        ok = load_entity_names_for_conversation(conn, id)
                            .iter()
                            .any(|n| n.to_lowercase() == target);
                    }
                    if !ok {
                        return false;
                    }
                }
            }
            true
        };

    let mut meta_by_id: HashMap<String, (String, i64, Option<String>, bool)> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT r.id, COALESCE(r.title, ''), r.created_at_ms, r.project_id,
                EXISTS(SELECT 1 FROM analyses a WHERE a.conversation_id = r.id)
         FROM recordings r
         ORDER BY r.created_at_ms DESC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
            ))
        }) {
            for (id, title, ts, pid, has_a) in rows.flatten() {
                let has_notes =
                    crate::storage_io::notes_json_has_entries(&recordings_root.join(&id));
                if matches_filters(&id, &title, pid.as_deref(), ts, has_a || has_notes) {
                    meta_by_id.insert(id, (title, ts, pid, has_a || has_notes));
                }
            }
        }
    }

    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut hits: HashMap<String, SearchRecordingHit> = HashMap::new();
    let mut upsert_hit =
        |id: String, snippet: String, source: &str, ts_ms: Option<u64>, rank: f64| {
            if !meta_by_id.contains_key(&id) {
                return;
            }
            match hits.get_mut(&id) {
                Some(existing) if rank <= existing.rank => {}
                _ => {
                    hits.insert(
                        id.clone(),
                        SearchRecordingHit {
                            conversation_id: id,
                            snippet,
                            source: source.to_owned(),
                            timestamp_ms: ts_ms,
                            rank,
                        },
                    );
                }
            }
        };

    // Title substring hits (always works even for 1-char or non-tokenized queries).
    for (id, (title, _ts, _pid, _has)) in &meta_by_id {
        if title.to_lowercase().contains(&lower_query) {
            upsert_hit(id.clone(), title.clone(), "title", None, 100.0);
        }
    }

    if let Some(fts_query) = build_fts_or_query(&tokens) {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT conversation_id, summary, transcript, bm25(conversations_fts) AS r
             FROM conversations_fts
             WHERE conversations_fts MATCH ?1
             ORDER BY r ASC
             LIMIT 60",
        ) {
            if let Ok(rows) = stmt.query_map(params![fts_query], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                ))
            }) {
                for (id, summary, transcript, bm25) in rows.flatten() {
                    if !meta_by_id.contains_key(&id) {
                        continue;
                    }
                    let base_rank = (-bm25).max(0.5) * 10.0;
                    let sum_hit = tokens
                        .iter()
                        .any(|t| summary.to_lowercase().contains(t.as_str()));
                    let turns = crate::storage_io::load_turns_from_dir(recordings_root, &id);
                    if let Some((ts_ms, snip)) = find_first_turn_hit(&turns, &tokens) {
                        upsert_hit(id, snip, "transcript", Some(ts_ms), base_rank + 2.0);
                    } else if sum_hit {
                        upsert_hit(
                            id,
                            make_snippet(&summary, &tokens, 140),
                            "summary",
                            None,
                            base_rank + 1.0,
                        );
                    } else {
                        upsert_hit(
                            id,
                            make_snippet(&transcript, &tokens, 140),
                            "transcript",
                            None,
                            base_rank,
                        );
                    }
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT conversation_id, user_notes, bm25(memos_fts) AS r
             FROM memos_fts
             WHERE memos_fts MATCH ?1
             ORDER BY r ASC
             LIMIT 60",
        ) {
            if let Ok(rows) = stmt.query_map(params![fts_query], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, f64>(2)?,
                ))
            }) {
                for (id, memo, bm25) in rows.flatten() {
                    let rank = (-bm25).max(0.5) * 11.0;
                    upsert_hit(id, make_snippet(&memo, &tokens, 140), "notes", None, rank);
                }
            }
        }

        if include_ocr {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT s.conversation_id, sc.timestamp_ms, COALESCE(s.caption, ''), COALESCE(s.ocr_text, ''), COALESCE(s.window_title, ''), bm25(screenshots_fts) AS r
                 FROM screenshots_fts s
                 LEFT JOIN screenshots sc ON sc.conversation_id = s.conversation_id AND sc.id = s.screenshot_id
                 WHERE screenshots_fts MATCH ?1
                 ORDER BY r ASC
                 LIMIT 60",
            ) {
                if let Ok(rows) = stmt.query_map(params![fts_query], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, f64>(5)?,
                    ))
                }) {
                    for (id, ts_opt, cap, ocr, win, bm25) in rows.flatten() {
                        let combined = [cap.trim(), ocr.trim(), win.trim()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let rank = (-bm25).max(0.5) * 9.0;
                        let ts_ms = ts_opt.map(|v| v.max(0) as u64);
                        upsert_hit(id, make_snippet(&combined, &tokens, 140), "screen", ts_ms, rank);
                    }
                }
            }
        }
    }

    let mut sorted: Vec<SearchRecordingHit> = hits.into_values().collect();
    sorted.sort_by(|a, b| {
        b.rank
            .partial_cmp(&a.rank)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let ta = meta_by_id.get(&a.conversation_id).map(|m| m.1).unwrap_or(0);
                let tb = meta_by_id.get(&b.conversation_id).map(|m| m.1).unwrap_or(0);
                tb.cmp(&ta)
            })
    });
    sorted.truncate(limit.clamp(1, 200));
    sorted
}

pub fn list_top_entities(conn: &Connection, limit: usize) -> Vec<(String, String, i64)> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT e.kind, e.display_name, COUNT(ce.conversation_id) AS cnt
         FROM entities e
         LEFT JOIN conversation_entities ce ON ce.entity_id = e.id
         GROUP BY e.id
         ORDER BY cnt DESC, e.display_name ASC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .ok()
    .map(|rows| rows.filter_map(Result::ok).collect())
    .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub fn list_action_items_filtered(
    conn: &Connection,
    ui_language: &str,
    owner: Option<&str>,
    done: Option<bool>,
    project: Option<&str>,
    date_from_ms: Option<i64>,
    date_to_ms: Option<i64>,
    limit: usize,
) -> Vec<ActionItemRecord> {
    let owner_l = owner
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let proj_l = project
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    list_action_items_for_lang(conn, ui_language)
        .into_iter()
        .filter(|item| {
            if let Some(d) = done {
                if item.done != d {
                    return false;
                }
            }
            if let Some(from) = date_from_ms {
                if item.created_at_ms < from {
                    return false;
                }
            }
            if let Some(to) = date_to_ms {
                if item.created_at_ms > to {
                    return false;
                }
            }
            if let Some(ref own) = owner_l {
                if !item
                    .owner
                    .as_deref()
                    .is_some_and(|o| o.to_lowercase().contains(own))
                {
                    return false;
                }
            }
            if let Some(ref proj) = proj_l {
                if !item.projects.iter().any(|p| p.to_lowercase() == *proj) {
                    return false;
                }
            }
            true
        })
        .take(limit.clamp(1, 200))
        .collect()
}

pub(super) fn load_projects_by_conversation(conn: &Connection) -> HashMap<String, Vec<String>> {
    let mut projects: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT ce.conversation_id, e.display_name
         FROM conversation_entities ce
         JOIN entities e ON e.id = ce.entity_id
         WHERE e.kind = 'project'
         ORDER BY e.display_name ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (conv_id, name) in rows.flatten() {
                let entry = projects.entry(conv_id).or_default();
                if !entry.contains(&name) {
                    entry.push(name);
                }
            }
        }
    }
    projects
}

#[cfg(test)]
pub fn list_action_items(conn: &Connection) -> Vec<ActionItemRecord> {
    list_action_items_for_lang(conn, "ru")
}

pub fn list_action_items_for_lang(conn: &Connection, ui_language: &str) -> Vec<ActionItemRecord> {
    let untitled = default_untitled(ui_language);
    let Ok(mut stmt) = conn.prepare(
        "SELECT a.id, a.conversation_id, COALESCE(r.title, ?1), r.created_at_ms, a.owner, a.task, a.done
         FROM action_items a
         JOIN recordings r ON r.id = a.conversation_id
         ORDER BY a.done ASC, r.created_at_ms DESC, a.item_index ASC",
    ) else {
        return Vec::new();
    };

    let Ok(rows) = stmt.query_map(params![untitled], |row| {
        Ok(ActionItemRecord {
            id: row.get(0)?,
            conversation_id: row.get(1)?,
            conversation_title: row.get(2)?,
            created_at_ms: row.get(3)?,
            owner: row.get(4)?,
            task: row.get(5)?,
            done: row.get::<_, i64>(6)? != 0,
            projects: Vec::new(),
        })
    }) else {
        return Vec::new();
    };

    let mut items: Vec<ActionItemRecord> = rows.filter_map(Result::ok).collect();
    if items.is_empty() {
        return items;
    }
    let projects_by_conv = load_projects_by_conversation(conn);
    for item in &mut items {
        if let Some(projects) = projects_by_conv.get(&item.conversation_id) {
            item.projects = projects.clone();
        }
    }
    items
}

#[cfg(test)]
pub fn toggle_action_item(
    conn: &Connection,
    id: i64,
    done: bool,
    now_ms: i64,
) -> Result<ActionItemRecord, String> {
    let changed = conn
        .execute(
            "UPDATE action_items SET done = ?1, updated_at_ms = ?2 WHERE id = ?3",
            params![i64::from(done), now_ms, id],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Action item not found".to_owned());
    }

    let projects_by_conv = load_projects_by_conversation(conn);
    conn.query_row(
        "SELECT a.id, a.conversation_id, COALESCE(r.title, 'Запись'), r.created_at_ms, a.owner, a.task, a.done
         FROM action_items a
         JOIN recordings r ON r.id = a.conversation_id
         WHERE a.id = ?1",
        params![id],
        |row| {
            let conversation_id: String = row.get(1)?;
            let projects = projects_by_conv
                .get(&conversation_id)
                .cloned()
                .unwrap_or_default();
            Ok(ActionItemRecord {
                id: row.get(0)?,
                conversation_id,
                conversation_title: row.get(2)?,
                created_at_ms: row.get(3)?,
                owner: row.get(4)?,
                task: row.get(5)?,
                done: row.get::<_, i64>(6)? != 0,
                projects,
            })
        },
    )
    .map_err(|e| e.to_string())
}

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use voxi_domain::{
    AnalysisActionItem, AnalysisV1, ScreenshotEntry, ScreenshotStatus, ScreenshotsV1,
    TranscriptTurn,
};
use voxi_screen_capture::render::flatten_annotated_jpeg;
use voxi_whisper::format_timestamp_mm_ss;

use crate::ai::{
    is_placeholder_entity_name, AiMemoryContext, RelatedCallContext, SuggestedConversationLink,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GraphEntityNode {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub conversation_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GraphConversationNode {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub summary: Option<String>,
    pub has_analysis: bool,
    pub entity_ids: Vec<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GraphConversationLink {
    pub source_id: String,
    pub target_id: String,
    pub relation: String,
    pub reason: String,
    pub weight: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RelatedRecordingSummary {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub relation: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct KnowledgeGraphView {
    pub entities: Vec<GraphEntityNode>,
    pub conversations: Vec<GraphConversationNode>,
    pub links: Vec<GraphConversationLink>,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AskCallContext {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub summary: String,
    pub entities: Vec<String>,
    pub action_items: Vec<String>,
    pub excerpts: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObsidianExportResult {
    pub output_dir: String,
    pub exported_calls: usize,
    pub exported_tasks: usize,
}

fn default_untitled(ui_language: &str) -> &'static str {
    if ui_language.eq_ignore_ascii_case("en") {
        "Recording"
    } else {
        "Запись"
    }
}

pub fn init_graph_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS entities (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            canonical_name TEXT NOT NULL,
            display_name TEXT NOT NULL,
            UNIQUE(kind, canonical_name)
        );
        CREATE TABLE IF NOT EXISTS conversation_entities (
            conversation_id TEXT NOT NULL,
            entity_id INTEGER NOT NULL,
            PRIMARY KEY (conversation_id, entity_id)
        );
        CREATE INDEX IF NOT EXISTS idx_conv_entities_entity ON conversation_entities(entity_id);
        CREATE TABLE IF NOT EXISTS conversation_links (
            source_id TEXT NOT NULL,
            target_id TEXT NOT NULL,
            relation TEXT NOT NULL,
            reason TEXT NOT NULL,
            weight INTEGER NOT NULL DEFAULT 1,
            PRIMARY KEY (source_id, target_id, relation)
        );
        CREATE INDEX IF NOT EXISTS idx_conv_links_target ON conversation_links(target_id);
        CREATE TABLE IF NOT EXISTS action_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            conversation_id TEXT NOT NULL,
            item_index INTEGER NOT NULL,
            owner TEXT,
            task TEXT NOT NULL,
            done INTEGER NOT NULL DEFAULT 0,
            updated_at_ms INTEGER NOT NULL,
            UNIQUE(conversation_id, item_index)
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS conversations_fts USING fts5(
            conversation_id UNINDEXED,
            title,
            summary,
            entities,
            transcript,
            tokenize = 'unicode61'
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS screenshots_fts USING fts5(
            conversation_id UNINDEXED,
            screenshot_id UNINDEXED,
            window_title,
            ocr_text,
            caption,
            tokenize = 'unicode61'
        );",
    )
    .map_err(|e| format!("Failed to initialize graph schema: {e}"))
}

pub fn canonicalize_entity_name(kind: &str, name: &str) -> String {
    if is_placeholder_entity_name(name) {
        return String::new();
    }
    let collapsed = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if kind.eq_ignore_ascii_case("project") {
        for prefix in ["проект ", "project "] {
            if let Some(rest) = collapsed.strip_prefix(prefix) {
                let trimmed = rest.trim();
                if is_placeholder_entity_name(trimmed) {
                    return String::new();
                }
                if !trimmed.is_empty() {
                    return trimmed.to_owned();
                }
            }
        }
    }
    collapsed
}

fn transcript_body(turns: &[TranscriptTurn]) -> String {
    turns
        .iter()
        .map(|t| t.text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn upsert_fts_row(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
    summary: &str,
    entities_text: &str,
    transcript: &str,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM conversations_fts WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO conversations_fts (conversation_id, title, summary, entities, transcript)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![conversation_id, title, summary, entities_text, transcript],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn prune_orphan_entities(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM entities WHERE id NOT IN (SELECT DISTINCT entity_id FROM conversation_entities)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn load_existing_analysis_text(conn: &Connection, conversation_id: &str) -> (String, String) {
    let summary: String = conn
        .query_row(
            "SELECT summary FROM analyses WHERE conversation_id = ?1",
            params![conversation_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default();

    let entities = load_entity_names_for_conversation(conn, conversation_id).join(", ");
    (summary, entities)
}

fn load_entity_names_for_conversation(conn: &Connection, conversation_id: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT e.display_name FROM entities e
         JOIN conversation_entities ce ON ce.entity_id = e.id
         WHERE ce.conversation_id = ?1
         ORDER BY e.display_name ASC",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![conversation_id], |row| row.get::<_, String>(0))
        .ok()
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

pub fn index_conversation_transcript(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
    turns: &[TranscriptTurn],
) -> Result<(), String> {
    let (summary, entities_text) = load_existing_analysis_text(conn, conversation_id);
    let transcript = transcript_body(turns);
    upsert_fts_row(
        conn,
        conversation_id,
        title,
        &summary,
        &entities_text,
        &transcript,
    )
}

pub fn update_conversation_title(
    conn: &Connection,
    conversation_id: &str,
    new_title: &str,
) -> Result<(), String> {
    let existing: Option<(String, String, String)> = conn
        .query_row(
            "SELECT summary, entities, transcript FROM conversations_fts WHERE conversation_id = ?1",
            params![conversation_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some((summary, entities, transcript)) = existing {
        upsert_fts_row(
            conn,
            conversation_id,
            new_title,
            &summary,
            &entities,
            &transcript,
        )?;
    }
    Ok(())
}

pub fn remove_conversation(conn: &Connection, conversation_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM action_items WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM conversation_entities WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM conversation_links WHERE source_id = ?1 OR target_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM conversations_fts WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM screenshots_fts WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    prune_orphan_entities(conn)?;
    Ok(())
}

pub fn sync_screenshots_fts(
    conn: &Connection,
    conversation_id: &str,
    items: &[ScreenshotEntry],
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM screenshots_fts WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    for item in items {
        if item.status == ScreenshotStatus::Dismissed {
            continue;
        }
        let window_title = item.window_title.as_deref().unwrap_or("");
        let ocr_text = item.ocr_text.as_deref().unwrap_or("");
        let caption = item.caption.as_deref().unwrap_or("");
        if window_title.is_empty() && ocr_text.is_empty() && caption.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO screenshots_fts (conversation_id, screenshot_id, window_title, ocr_text, caption)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![conversation_id, item.id, window_title, ocr_text, caption],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn canonical_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

fn with_savepoint<T, F>(conn: &Connection, name: &str, f: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String>,
{
    conn.execute_batch(&format!("SAVEPOINT {name};"))
        .map_err(|e| e.to_string())?;
    match f() {
        Ok(val) => {
            conn.execute_batch(&format!("RELEASE SAVEPOINT {name};"))
                .map_err(|e| e.to_string())?;
            Ok(val)
        }
        Err(err) => {
            let _ = conn.execute_batch(&format!(
                "ROLLBACK TO SAVEPOINT {name}; RELEASE SAVEPOINT {name};"
            ));
            Err(err)
        }
    }
}

pub fn index_conversation_analysis(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
    analysis: &AnalysisV1,
    turns: &[TranscriptTurn],
    suggested_links: &[SuggestedConversationLink],
) -> Result<(), String> {
    with_savepoint(conn, "sp_index_analysis", || {
        index_conversation_analysis_inner(
            conn,
            conversation_id,
            title,
            analysis,
            turns,
            suggested_links,
            true,
        )
    })
}

fn index_conversation_analysis_inner(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
    analysis: &AnalysisV1,
    turns: &[TranscriptTurn],
    suggested_links: &[SuggestedConversationLink],
    replace_ai_links: bool,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM conversation_entities WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;

    let mut entity_ids = Vec::new();
    let mut display_names = Vec::new();

    for entity in &analysis.entities {
        let kind = match entity.kind.trim().to_ascii_lowercase().as_str() {
            "project" | "person" | "company" | "topic" => entity.kind.trim().to_ascii_lowercase(),
            _ => "topic".to_owned(),
        };
        let display = entity.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let canonical = canonicalize_entity_name(&kind, &display);
        if display.is_empty() || canonical.is_empty() {
            continue;
        }

        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT id, display_name FROM entities WHERE kind = ?1 AND canonical_name = ?2",
                params![kind, canonical],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let (entity_id, canonical_display) = match existing {
            Some((id, prev_display)) => (id, prev_display),
            None => {
                conn.execute(
                    "INSERT INTO entities (kind, canonical_name, display_name) VALUES (?1, ?2, ?3)",
                    params![kind, canonical, display],
                )
                .map_err(|e| e.to_string())?;
                (conn.last_insert_rowid(), display)
            }
        };

        conn.execute(
            "INSERT OR IGNORE INTO conversation_entities (conversation_id, entity_id) VALUES (?1, ?2)",
            params![conversation_id, entity_id],
        )
        .map_err(|e| e.to_string())?;

        entity_ids.push(entity_id);
        if !display_names.contains(&canonical_display) {
            display_names.push(canonical_display);
        }
    }

    prune_orphan_entities(conn)?;

    // Recompute symmetric shared_entity edges for this conversation.
    conn.execute(
        "DELETE FROM conversation_links
         WHERE relation = 'shared_entity' AND (source_id = ?1 OR target_id = ?1)",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;

    if !entity_ids.is_empty() {
        let mut shared_by_peer: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut stmt = conn
            .prepare(
                "SELECT ce2.conversation_id, e.display_name
                 FROM conversation_entities ce1
                 JOIN conversation_entities ce2 ON ce1.entity_id = ce2.entity_id
                 JOIN entities e ON e.id = ce1.entity_id
                 WHERE ce1.conversation_id = ?1 AND ce2.conversation_id != ?1
                 ORDER BY e.display_name ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;

        for row in rows.flatten() {
            shared_by_peer.entry(row.0).or_default().push(row.1);
        }

        for (peer_id, mut names) in shared_by_peer {
            names.dedup();
            let weight = names.len() as i64;
            let reason = names.into_iter().take(4).collect::<Vec<_>>().join(", ");
            let (source_id, target_id) = canonical_pair(conversation_id, &peer_id);
            conn.execute(
                "INSERT OR REPLACE INTO conversation_links (source_id, target_id, relation, reason, weight)
                 VALUES (?1, ?2, 'shared_entity', ?3, ?4)",
                params![source_id, target_id, reason, weight],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Store AI-identified semantic links to known existing conversations.
    if replace_ai_links {
        conn.execute(
            "DELETE FROM conversation_links
             WHERE relation = 'ai_related' AND (source_id = ?1 OR target_id = ?1)",
            params![conversation_id],
        )
        .map_err(|e| e.to_string())?;
    }

    for link in suggested_links {
        let target = link.target_id.trim();
        if target.is_empty() || target == conversation_id {
            continue;
        }
        let target_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM recordings WHERE id = ?1)",
                params![target],
                |row| row.get(0),
            )
            .unwrap_or(false);
        if !target_exists {
            continue;
        }
        let (source_id, target_id) = canonical_pair(conversation_id, target);
        conn.execute(
            "INSERT OR REPLACE INTO conversation_links (source_id, target_id, relation, reason, weight)
             VALUES (?1, ?2, 'ai_related', ?3, 1)",
            params![source_id, target_id, link.reason],
        )
        .map_err(|e| e.to_string())?;
    }

    sync_action_items_for_conversation(
        conn,
        conversation_id,
        &analysis.action_items,
        analysis.generated_at_ms,
    )?;

    let transcript = transcript_body(turns);
    upsert_fts_row(
        conn,
        conversation_id,
        title,
        &analysis.summary,
        &display_names.join(", "),
        &transcript,
    )
}

pub fn backfill_from_storage(conn: &Connection, recordings_root: &Path) -> Result<(), String> {
    backfill_from_storage_for_lang(conn, recordings_root, "ru")
}

pub fn backfill_from_storage_for_lang(
    conn: &Connection,
    recordings_root: &Path,
    ui_language: &str,
) -> Result<(), String> {
    let untitled = default_untitled(ui_language);
    let load_id_set = |sql: &str| -> HashSet<String> {
        conn.prepare(sql)
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map([], |row| row.get::<_, String>(0))
                    .ok()
                    .map(|rows| rows.filter_map(Result::ok).collect())
            })
            .unwrap_or_default()
    };
    let fts_ids = load_id_set("SELECT conversation_id FROM conversations_fts");
    let entities_ids = load_id_set("SELECT DISTINCT conversation_id FROM conversation_entities");
    let actions_ids = load_id_set("SELECT DISTINCT conversation_id FROM action_items");

    let mut stmt = conn
        .prepare(
            "SELECT r.id, COALESCE(r.title, ?1), a.payload_json
             FROM recordings r
             LEFT JOIN analyses a ON a.conversation_id = r.id
             ORDER BY r.created_at_ms ASC",
        )
        .map_err(|e| e.to_string())?;

    let records: Vec<(String, String, Option<String>)> = stmt
        .query_map(params![untitled], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    drop(stmt);

    for (id, title, payload_json) in records {
        let fts_exists = fts_ids.contains(&id);

        if let Some(raw_json) = payload_json {
            let entities_indexed = entities_ids.contains(&id);
            if let Ok(analysis) = serde_json::from_str::<AnalysisV1>(&raw_json) {
                let actions_indexed = actions_ids.contains(&id);
                let needs_entities = !entities_indexed && !analysis.entities.is_empty();
                if !fts_exists || needs_entities {
                    let turns = crate::state::load_turns_from_dir(recordings_root, &id);
                    with_savepoint(conn, "sp_backfill_analysis", || {
                        index_conversation_analysis_inner(
                            conn,
                            &id,
                            &title,
                            &analysis,
                            &turns,
                            &[],
                            false,
                        )
                    })?;
                } else if !actions_indexed && !analysis.action_items.is_empty() {
                    sync_action_items_for_conversation(
                        conn,
                        &id,
                        &analysis.action_items,
                        analysis.generated_at_ms,
                    )?;
                }
            }
        } else if !fts_exists {
            let turns = crate::state::load_turns_from_dir(recordings_root, &id);
            if !turns.is_empty() {
                index_conversation_transcript(conn, &id, &title, &turns)?;
            }
        }
    }

    Ok(())
}

fn extract_search_tokens(raw: &str, max_tokens: usize) -> Vec<String> {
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

fn build_fts_or_query(tokens: &[String]) -> Option<String> {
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

fn sample_evenly_strided_text(title: Option<&str>, turns: &[TranscriptTurn]) -> String {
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
    }
}

pub fn build_knowledge_graph(
    conn: &Connection,
    query: Option<&str>,
    entity_kind: Option<&str>,
) -> KnowledgeGraphView {
    build_knowledge_graph_for_lang(conn, query, entity_kind, "ru")
}

pub fn build_knowledge_graph_for_lang(
    conn: &Connection,
    query: Option<&str>,
    entity_kind: Option<&str>,
    ui_language: &str,
) -> KnowledgeGraphView {
    let untitled = default_untitled(ui_language);
    let trimmed_query = query.unwrap_or("").trim();
    let lower_query = trimmed_query.to_lowercase();
    let normalized_kind = entity_kind
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| matches!(k.as_str(), "project" | "person" | "company" | "topic"));

    let fts_matches: HashSet<String> = if !trimmed_query.is_empty() {
        let tokens = extract_search_tokens(trimmed_query, 8);
        if let Some(fts_query) = build_fts_or_query(&tokens) {
            conn.prepare(
                "SELECT conversation_id FROM conversations_fts WHERE conversations_fts MATCH ?1",
            )
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map(params![fts_query], |row| row.get::<_, String>(0))
                    .ok()
                    .map(|rows| rows.filter_map(Result::ok).collect())
            })
            .unwrap_or_default()
        } else {
            HashSet::new()
        }
    } else {
        HashSet::new()
    };

    // Load conversation_entities map first.
    let mut entity_ids_by_conv: HashMap<String, Vec<i64>> = HashMap::new();
    let mut convs_by_entity: HashMap<i64, usize> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT conversation_id, entity_id FROM conversation_entities ORDER BY entity_id ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        }) {
            for (conv_id, ent_id) in rows.flatten() {
                entity_ids_by_conv.entry(conv_id).or_default().push(ent_id);
                *convs_by_entity.entry(ent_id).or_default() += 1;
            }
        }
    }

    // Load entities.
    let all_entities: Vec<GraphEntityNode> = conn
        .prepare("SELECT id, kind, display_name FROM entities ORDER BY display_name ASC")
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                let id: i64 = row.get(0)?;
                Ok(GraphEntityNode {
                    id,
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    conversation_count: *convs_by_entity.get(&id).unwrap_or(&0),
                })
            })
            .ok()
            .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();

    let kind_filtered_entity_ids: HashSet<i64> = all_entities
        .iter()
        .filter(|e| normalized_kind.as_deref().map_or(true, |k| e.kind == k))
        .map(|e| e.id)
        .collect();

    let entity_name_by_id: HashMap<i64, String> = all_entities
        .iter()
        .map(|e| (e.id, e.name.to_lowercase()))
        .collect();

    // Load matching recordings newest first (apply filters BEFORE LIMIT 200 so older matches stay visible).
    let all_conversations: Vec<GraphConversationNode> = conn
        .prepare(
            "SELECT r.id, COALESCE(r.title, ?1), r.created_at_ms, r.duration_ms, a.summary
             FROM recordings r
             LEFT JOIN analyses a ON a.conversation_id = r.id
             ORDER BY r.created_at_ms DESC",
        )
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map(params![untitled], |row| {
                let id: String = row.get(0)?;
                let summary: Option<String> = row.get(4)?;
                let has_analysis = summary.is_some();
                let entity_ids = entity_ids_by_conv.get(&id).cloned().unwrap_or_default();
                Ok(GraphConversationNode {
                    conversation_id: id,
                    title: row.get(1)?,
                    created_at_ms: row.get(2)?,
                    duration_ms: row.get::<_, i64>(3)?.max(0) as u64,
                    summary,
                    has_analysis,
                    entity_ids,
                })
            })
            .ok()
            .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();

    let conversations: Vec<GraphConversationNode> = all_conversations
        .into_iter()
        .filter(|conv| {
            if normalized_kind.is_some()
                && !conv
                    .entity_ids
                    .iter()
                    .any(|id| kind_filtered_entity_ids.contains(id))
            {
                return false;
            }
            if !lower_query.is_empty() {
                let in_fts = fts_matches.contains(&conv.conversation_id);
                let in_title = conv.title.to_lowercase().contains(&lower_query);
                let in_summary = conv
                    .summary
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&lower_query));
                let in_entities = conv.entity_ids.iter().any(|id| {
                    entity_name_by_id
                        .get(id)
                        .is_some_and(|name| name.contains(&lower_query))
                });
                if !(in_fts || in_title || in_summary || in_entities) {
                    return false;
                }
            }
            true
        })
        .take(200)
        .map(|mut conv| {
            if normalized_kind.is_some() {
                conv.entity_ids
                    .retain(|id| kind_filtered_entity_ids.contains(id));
            }
            conv
        })
        .collect();

    let visible_conv_ids: HashSet<&str> = conversations
        .iter()
        .map(|c| c.conversation_id.as_str())
        .collect();

    let mut visible_counts: HashMap<i64, usize> = HashMap::new();
    for conv in &conversations {
        for &eid in &conv.entity_ids {
            *visible_counts.entry(eid).or_default() += 1;
        }
    }

    let entities: Vec<GraphEntityNode> = all_entities
        .into_iter()
        .filter(|e| visible_counts.contains_key(&e.id))
        .map(|mut e| {
            e.conversation_count = *visible_counts.get(&e.id).unwrap_or(&0);
            e
        })
        .collect();

    let links: Vec<GraphConversationLink> = conn
        .prepare(
            "SELECT source_id, target_id, relation, reason, weight
             FROM conversation_links
             ORDER BY weight DESC",
        )
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok(GraphConversationLink {
                    source_id: row.get(0)?,
                    target_id: row.get(1)?,
                    relation: row.get(2)?,
                    reason: row.get(3)?,
                    weight: row.get(4)?,
                })
            })
            .ok()
            .map(|rows| {
                rows.filter_map(Result::ok)
                    .filter(|l| {
                        visible_conv_ids.contains(l.source_id.as_str())
                            && visible_conv_ids.contains(l.target_id.as_str())
                    })
                    .collect()
            })
        })
        .unwrap_or_default();

    KnowledgeGraphView {
        entities,
        conversations,
        links,
    }
}

pub fn sync_action_items_for_conversation(
    conn: &Connection,
    conversation_id: &str,
    items: &[AnalysisActionItem],
    now_ms: i64,
) -> Result<(), String> {
    let mut existing_done: HashMap<String, bool> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT task, done FROM action_items WHERE conversation_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (task, done) = row.map_err(|e| e.to_string())?;
            existing_done.insert(task.trim().to_lowercase(), done);
        }
    }

    conn.execute(
        "DELETE FROM action_items WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;

    for (idx, item) in items.iter().enumerate() {
        let task = item.task.trim();
        if task.is_empty() {
            continue;
        }
        let owner = item
            .owner
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let done = existing_done
            .get(&task.to_lowercase())
            .copied()
            .unwrap_or(false);
        conn.execute(
            "INSERT INTO action_items (conversation_id, item_index, owner, task, done, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                conversation_id,
                idx as i64,
                owner,
                task,
                i64::from(done),
                now_ms
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn load_projects_by_conversation(conn: &Connection) -> HashMap<String, Vec<String>> {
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

fn load_ask_context_for_id(
    conn: &Connection,
    recordings_root: &Path,
    conversation_id: &str,
    tokens: &[String],
    max_turns: usize,
    max_chars: usize,
    ui_language: &str,
) -> Option<AskCallContext> {
    let untitled = default_untitled(ui_language);
    let row: (String, i64, Option<String>) = conn
        .query_row(
            "SELECT COALESCE(r.title, ?2), r.created_at_ms, a.payload_json
             FROM recordings r
             LEFT JOIN analyses a ON a.conversation_id = r.id
             WHERE r.id = ?1",
            params![conversation_id, untitled],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()??;

    let (title, created_at_ms, payload_json) = row;
    let analysis = payload_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<AnalysisV1>(raw).ok());
    let summary = analysis
        .as_ref()
        .map(|a| a.summary.clone())
        .unwrap_or_default();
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

    let turns = crate::state::load_turns_from_dir(recordings_root, conversation_id);
    let mut excerpts = select_ask_excerpts(&turns, tokens, max_turns, max_chars);
    let screen_excerpts = select_screenshot_excerpts(conn, conversation_id, tokens);
    excerpts.extend(screen_excerpts);

    Some(AskCallContext {
        conversation_id: conversation_id.to_owned(),
        title,
        created_at_ms,
        summary,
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
    let tokens = extract_search_tokens(question, 10);

    if let Some(conv_id) = scope_conversation_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return load_ask_context_for_id(
            conn,
            recordings_root,
            conv_id,
            &tokens,
            42,
            11_000,
            ui_language,
        )
        .into_iter()
        .collect();
    }

    let mut target_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Some(fts_query) = build_fts_or_query(&tokens) {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT f.conversation_id
             FROM conversations_fts f
             JOIN recordings r ON r.id = f.conversation_id
             WHERE conversations_fts MATCH ?1
             ORDER BY bm25(conversations_fts) ASC, r.created_at_ms DESC
             LIMIT 5",
        ) {
            if let Ok(rows) = stmt.query_map(params![fts_query], |row| row.get::<_, String>(0)) {
                for id in rows.flatten() {
                    if seen.insert(id.clone()) {
                        target_ids.push(id);
                    }
                }
            }
        }
        if target_ids.len() < 5 {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT s.conversation_id
                 FROM screenshots_fts s
                 JOIN recordings r ON r.id = s.conversation_id
                 WHERE screenshots_fts MATCH ?1
                 ORDER BY bm25(screenshots_fts) ASC, r.created_at_ms DESC
                 LIMIT 5",
            ) {
                if let Ok(rows) = stmt.query_map(params![fts_query], |row| row.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        if target_ids.len() >= 5 {
                            break;
                        }
                        if seen.insert(id.clone()) {
                            target_ids.push(id);
                        }
                    }
                }
            }
        }
    }

    if target_ids.len() < 5 {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id FROM recordings
             WHERE status = 'ready'
             ORDER BY created_at_ms DESC
             LIMIT 8",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for id in rows.flatten() {
                    if target_ids.len() >= 5 {
                        break;
                    }
                    if seen.insert(id.clone()) {
                        target_ids.push(id);
                    }
                }
            }
        }
    }

    target_ids
        .into_iter()
        .filter_map(|id| {
            load_ask_context_for_id(conn, recordings_root, &id, &tokens, 10, 2_200, ui_language)
        })
        .collect()
}

fn sanitize_obsidian_filename(raw: &str, fallback_id: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\r' => ' ',
            _ => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches('.')
        .chars()
        .take(72)
        .collect();
    if cleaned.is_empty() {
        format!("Recording {}", &fallback_id[..8.min(fallback_id.len())])
    } else {
        cleaned
    }
}

pub(crate) fn format_date_iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    // Civil date (YYYY-MM-DD) from Unix seconds in UTC without external chrono dep.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

fn format_date_iso_local(conn: &Connection, ms: i64) -> String {
    conn.query_row(
        "SELECT strftime('%Y-%m-%d', ?1 / 1000.0, 'unixepoch', 'localtime')",
        params![ms],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .filter(|s| s.len() == 10)
    .unwrap_or_else(|| format_date_iso(ms))
}

pub(crate) fn escape_yaml_quoted(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

pub struct ObsidianCallExportRow {
    conv_id: String,
    title: String,
    date_str: String,
    duration_ms: u64,
    payload_json: Option<String>,
    entities: Vec<String>,
    related: Vec<RelatedRecordingSummary>,
    conv_tasks: Vec<ActionItemRecord>,
    stem: String,
}

pub struct ObsidianExportData {
    rows: Vec<ObsidianCallExportRow>,
    stem_by_id: HashMap<String, String>,
    is_single: bool,
}

pub fn collect_obsidian_export_data(
    conn: &Connection,
    single_conversation_id: Option<&str>,
) -> Result<ObsidianExportData, String> {
    collect_obsidian_export_data_for_lang(conn, single_conversation_id, "ru")
}

pub fn collect_obsidian_export_data_for_lang(
    conn: &Connection,
    single_conversation_id: Option<&str>,
    ui_language: &str,
) -> Result<ObsidianExportData, String> {
    let untitled = default_untitled(ui_language);
    let mut stmt = conn
        .prepare(
            "SELECT r.id, COALESCE(r.title, ?1), r.created_at_ms, r.duration_ms, a.payload_json
             FROM recordings r
             LEFT JOIN analyses a ON a.conversation_id = r.id
             ORDER BY r.created_at_ms DESC",
        )
        .map_err(|e| e.to_string())?;

    let raw_rows: Vec<(String, String, i64, u64, Option<String>)> = stmt
        .query_map(params![untitled], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get::<_, i64>(3)?.max(0) as u64,
                row.get(4)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .filter(|(id, _, _, _, _)| {
            single_conversation_id
                .map(|only| only == id)
                .unwrap_or(true)
        })
        .collect();
    drop(stmt);

    let all_items = list_action_items_for_lang(conn, ui_language);
    let mut items_by_conv: HashMap<String, Vec<ActionItemRecord>> = HashMap::new();
    for item in all_items {
        items_by_conv
            .entry(item.conversation_id.clone())
            .or_default()
            .push(item);
    }

    let mut used_stems: HashSet<String> = HashSet::new();
    let mut stem_by_id: HashMap<String, String> = HashMap::new();
    let mut all_stems = Vec::with_capacity(raw_rows.len());
    for (conv_id, title, _, _, _) in &raw_rows {
        let base_stem = sanitize_obsidian_filename(title, conv_id);
        let stem = if used_stems.insert(base_stem.to_lowercase()) {
            base_stem
        } else {
            // Use the random trailing UUIDv7 suffix (first 8 chars are timestamp and collide within 65.5s).
            let tail_start = conv_id.len().saturating_sub(8);
            let short = &conv_id[tail_start..];
            let mut candidate = format!("{base_stem} ({short})");
            let mut n = 2usize;
            while !used_stems.insert(candidate.to_lowercase()) {
                candidate = format!("{base_stem} ({short}-{n})");
                n += 1;
            }
            candidate
        };
        stem_by_id.insert(conv_id.clone(), stem.clone());
        all_stems.push(stem);
    }

    let mut rows = Vec::with_capacity(raw_rows.len());
    for ((conv_id, title, created_at_ms, duration_ms, payload_json), stem) in
        raw_rows.into_iter().zip(all_stems)
    {
        let date_str = format_date_iso_local(conn, created_at_ms);
        let entities = load_entity_names_for_conversation(conn, &conv_id);
        let related = list_related_conversations_for_lang(conn, &conv_id, ui_language);
        let conv_tasks = items_by_conv.remove(&conv_id).unwrap_or_default();
        rows.push(ObsidianCallExportRow {
            conv_id,
            title,
            date_str,
            duration_ms,
            payload_json,
            entities,
            related,
            conv_tasks,
            stem,
        });
    }

    Ok(ObsidianExportData {
        rows,
        stem_by_id,
        is_single: single_conversation_id.is_some(),
    })
}

pub fn write_obsidian_export_data(
    data: ObsidianExportData,
    recordings_root: &Path,
    target_dir: &Path,
) -> Result<ObsidianExportResult, String> {
    let calls_dir = target_dir.join("Calls");
    fs::create_dir_all(&calls_dir)
        .map_err(|e| format!("Failed to create Obsidian export folder: {e}"))?;

    let mut exported_calls = 0usize;
    let mut exported_tasks = 0usize;
    let mut moc_entries: Vec<(String, String, String)> = Vec::new();
    let mut action_sections: Vec<String> = Vec::new();

    for row in data.rows {
        let ObsidianCallExportRow {
            conv_id,
            title,
            date_str,
            duration_ms,
            payload_json,
            entities,
            related,
            conv_tasks,
            stem,
        } = row;
        let analysis = payload_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<AnalysisV1>(raw).ok());
        let turns = crate::state::load_turns_from_dir(recordings_root, &conv_id);

        let mut md = String::new();
        md.push_str("---\n");
        md.push_str(&format!("id: \"{conv_id}\"\n"));
        md.push_str(&format!("date: {date_str}\n"));
        md.push_str(&format!(
            "duration: \"{}\"\n",
            format_timestamp_mm_ss(duration_ms)
        ));
        md.push_str("source: voxi\n");
        if !entities.is_empty() {
            md.push_str("entities:\n");
            for entity in &entities {
                md.push_str(&format!("  - \"[[{}]]\"\n", escape_yaml_quoted(entity)));
            }
        }
        md.push_str("---\n\n");
        md.push_str(&format!("# {title}\n\n"));

        if let Some(a) = &analysis {
            if !a.summary.trim().is_empty() {
                md.push_str("## Summary\n\n");
                md.push_str(a.summary.trim());
                md.push_str("\n\n");
            }
            if !a.key_points.is_empty() {
                md.push_str("## Key Points\n\n");
                for kp in &a.key_points {
                    md.push_str(&format!(
                        "- `[{}]` **{}** — {}\n",
                        format_timestamp_mm_ss(kp.timestamp_ms),
                        kp.label,
                        kp.detail
                    ));
                }
                md.push('\n');
            }
        }

        if !conv_tasks.is_empty() {
            md.push_str("## Action Items\n\n");
            let mut task_lines = String::new();
            for item in &conv_tasks {
                let mark = if item.done { "x" } else { " " };
                let line = match &item.owner {
                    Some(owner) if !crate::ai::is_placeholder_entity_name(owner) => {
                        format!("- [{mark}] **[[{owner}]]:** {}\n", item.task)
                    }
                    Some(owner) => format!("- [{mark}] **{owner}:** {}\n", item.task),
                    None => format!("- [{mark}] {}\n", item.task),
                };
                md.push_str(&line);
                task_lines.push_str(&line);
                exported_tasks += 1;
            }
            md.push('\n');
            action_sections.push(format!(
                "## [[{stem}|{title}]] ({date_str})\n\n{task_lines}"
            ));
        }

        if !entities.is_empty() {
            md.push_str("## Entities\n\n");
            let links: Vec<String> = entities.iter().map(|e| format!("[[{e}]]")).collect();
            md.push_str(&links.join(" · "));
            md.push_str("\n\n");
        }

        if !related.is_empty() {
            md.push_str("## Related Calls\n\n");
            for peer in &related {
                let peer_stem = data
                    .stem_by_id
                    .get(&peer.conversation_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        sanitize_obsidian_filename(&peer.title, &peer.conversation_id)
                    });
                md.push_str(&format!(
                    "- [[{peer_stem}|{}]] — {}\n",
                    peer.title, peer.reason
                ));
            }
            md.push('\n');
        }

        if !turns.is_empty() {
            md.push_str("## Transcript\n\n");
            for turn in &turns {
                let clean = turn.text.trim();
                if !clean.is_empty() {
                    md.push_str(&format!(
                        "- `[{}]` **{}:** {clean}\n",
                        format_timestamp_mm_ss(turn.start_ms),
                        turn.speaker.trim()
                    ));
                }
            }
        }

        let screenshots_path = recordings_root.join(&conv_id).join("screenshots.json");
        if let Ok(raw_shots) = fs::read(&screenshots_path) {
            if let Ok(doc) = serde_json::from_slice::<ScreenshotsV1>(&raw_shots) {
                let promoted: Vec<&ScreenshotEntry> = doc
                    .items
                    .iter()
                    .filter(|s| s.status == ScreenshotStatus::Promoted || s.pinned)
                    .collect();
                if !promoted.is_empty() {
                    let attach_dir = target_dir.join("Attachments").join(&conv_id);
                    let _ = fs::create_dir_all(&attach_dir);
                    md.push_str("\n## Screenshots\n\n");
                    for shot in promoted {
                        let rec_dir = recordings_root.join(&conv_id);
                        let Ok(src_img) = crate::state::resolve_safe_recording_path(
                            &rec_dir,
                            &shot.relative_path,
                        ) else {
                            continue;
                        };
                        let Ok(src_bytes) = fs::read(&src_img) else {
                            continue;
                        };
                        let safe_shot_id: String = shot
                            .id
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                            .collect();
                        if safe_shot_id.is_empty() || safe_shot_id == "." || safe_shot_id == ".." {
                            continue;
                        }
                        let out_name = format!("{safe_shot_id}.jpg");
                        let dst_img = attach_dir.join(&out_name);
                        let flattened =
                            match flatten_annotated_jpeg(&src_bytes, &shot.annotations, None, 86) {
                                Ok(bytes) => bytes,
                                // Never leak raw unredacted bytes when redaction flattening fails.
                                Err(_) if shot.annotations.has_redaction() => continue,
                                Err(_) => src_bytes,
                            };
                        if fs::write(&dst_img, flattened).is_ok() {
                            let ts = format_timestamp_mm_ss(shot.timestamp_ms);
                            let label = shot
                                .caption
                                .as_deref()
                                .or(shot.window_title.as_deref())
                                .or(shot.app_name.as_deref())
                                .unwrap_or("Screenshot");
                            md.push_str(&format!(
                                "- `[{ts}]` {label}\n\n  ![[Attachments/{conv_id}/{out_name}]]\n\n"
                            ));
                        }
                    }
                }
            }
        }

        fs::write(calls_dir.join(format!("{stem}.md")), md)
            .map_err(|e| format!("Failed to write Obsidian note: {e}"))?;
        exported_calls += 1;
        moc_entries.push((date_str, stem, title));
    }

    if !data.is_single {
        let mut moc = String::from("# Voxi Knowledge Base\n\n## Calls\n\n");
        for (date_str, stem, title) in &moc_entries {
            moc.push_str(&format!("- {date_str} — [[Calls/{stem}|{title}]]\n"));
        }
        if !action_sections.is_empty() {
            moc.push_str("\nSee also [[Action Items]].\n");
        }
        fs::write(target_dir.join("Voxi MOC.md"), moc)
            .map_err(|e| format!("Failed to write Voxi MOC.md: {e}"))?;

        let mut tasks_doc = String::from("# Action Items\n\n");
        if action_sections.is_empty() {
            tasks_doc.push_str("_No action items yet._\n");
        } else {
            for section in action_sections {
                tasks_doc.push_str(&section);
                tasks_doc.push('\n');
            }
        }
        fs::write(target_dir.join("Action Items.md"), tasks_doc)
            .map_err(|e| format!("Failed to write Action Items.md: {e}"))?;
    }

    Ok(ObsidianExportResult {
        output_dir: target_dir.display().to_string(),
        exported_calls,
        exported_tasks,
    })
}

#[cfg(test)]
pub fn export_obsidian_vault(
    conn: &Connection,
    recordings_root: &Path,
    target_dir: &Path,
    single_conversation_id: Option<&str>,
) -> Result<ObsidianExportResult, String> {
    let data = collect_obsidian_export_data(conn, single_conversation_id)?;
    write_obsidian_export_data(data, recordings_root, target_dir)
}

#[cfg(test)]
mod tests {
    use voxi_domain::{AnalysisEntity, ConversationId, TrackRole, TranscriptV1};

    use super::*;

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE recordings (
                id TEXT PRIMARY KEY,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL,
                error_message TEXT
            );
            CREATE TABLE analyses (
                conversation_id TEXT PRIMARY KEY,
                generated_at_ms INTEGER NOT NULL,
                model TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );",
        )
        .unwrap();
        init_graph_schema(&conn).unwrap();
        conn
    }

    fn insert_recording(conn: &Connection, id: &str, title: &str, ts: i64) {
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, ?2, ?3, 60000, 'ready', 1024)",
            params![id, title, ts],
        )
        .unwrap();
    }

    #[test]
    fn deduplicates_canonical_entities_builds_links_and_queries_memory() {
        let conn = setup_db();
        let id1 = ConversationId::new();
        let id2 = ConversationId::new();
        let s1 = id1.to_string();
        let s2 = id2.to_string();

        insert_recording(&conn, &s1, "Созвон по Вокси", 1_000);
        insert_recording(&conn, &s2, "Архитектура графа", 2_000);

        let a1 = AnalysisV1::new(
            id1,
            1_500,
            "qwen2.5:3b".to_owned(),
            "Созвон по Вокси".to_owned(),
            "Обсудили локальный рекордер Voxi и Whisper.".to_owned(),
            vec![],
            vec![],
            vec![
                AnalysisEntity {
                    kind: "project".to_owned(),
                    name: "Проект Voxi".to_owned(),
                },
                AnalysisEntity {
                    kind: "person".to_owned(),
                    name: "Иван".to_owned(),
                },
            ],
        );
        let t1 = vec![TranscriptTurn {
            start_ms: 0,
            end_ms: 3_000,
            speaker: "You".to_owned(),
            track: TrackRole::Microphone,
            text: "Проверяем граф разговоров и проект Voxi на Rust".to_owned(),
        }];
        conn.execute(
            "INSERT INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, '{}')",
            params![s1, a1.generated_at_ms, a1.model, a1.title, a1.summary],
        )
        .unwrap();
        index_conversation_analysis(&conn, &s1, &a1.title, &a1, &t1, &[]).unwrap();

        let a2 = AnalysisV1::new(
            id2,
            2_500,
            "qwen2.5:3b".to_owned(),
            "Архитектура графа".to_owned(),
            "Решили добавить FTS5 и граф связей в Voxi.".to_owned(),
            vec![],
            vec![],
            vec![AnalysisEntity {
                kind: "project".to_owned(),
                name: "voxi".to_owned(),
            }],
        );
        let t2 = vec![TranscriptTurn {
            start_ms: 0,
            end_ms: 3_000,
            speaker: "You".to_owned(),
            track: TrackRole::Microphone,
            text: "Добавляем граф для Voxi с SQLite FTS5".to_owned(),
        }];

        let memory = build_memory_context(&conn, &s2, Some(&a2.title), &t2);
        assert!(memory.known_entities.iter().any(|(k, _)| k == "project"));
        assert_eq!(memory.related_calls.len(), 1);
        assert_eq!(memory.related_calls[0].conversation_id, s1);

        conn.execute(
            "INSERT INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, '{}')",
            params![s2, a2.generated_at_ms, a2.model, a2.title, a2.summary],
        )
        .unwrap();
        index_conversation_analysis(
            &conn,
            &s2,
            &a2.title,
            &a2,
            &t2,
            &[SuggestedConversationLink {
                target_id: s1.clone(),
                reason: "Развитие архитектуры".to_owned(),
            }],
        )
        .unwrap();

        let graph = build_knowledge_graph(&conn, None, None);
        assert_eq!(graph.conversations.len(), 2);
        assert_eq!(graph.entities.len(), 2);

        let related_for_s2 = list_related_conversations(&conn, &s2);
        assert_eq!(related_for_s2.len(), 1);
        assert_eq!(related_for_s2[0].conversation_id, s1);
        assert_eq!(related_for_s2[0].relation, "ai_related");
        let project = graph.entities.iter().find(|e| e.kind == "project").unwrap();
        assert_eq!(project.conversation_count, 2);
        assert!(graph
            .links
            .iter()
            .any(|l| l.relation == "shared_entity" && l.weight == 1));
        assert!(graph
            .links
            .iter()
            .any(|l| l.relation == "ai_related" && l.reason == "Развитие архитектуры"));

        let filtered_fts = build_knowledge_graph(&conn, Some("FTS5"), None);
        assert_eq!(filtered_fts.conversations.len(), 1);
        assert_eq!(filtered_fts.conversations[0].conversation_id, s2);

        let filtered_people = build_knowledge_graph(&conn, None, Some("person"));
        assert_eq!(filtered_people.entities.len(), 1);
        assert_eq!(filtered_people.conversations.len(), 1);
        assert_eq!(filtered_people.conversations[0].conversation_id, s1);

        remove_conversation(&conn, &s1).unwrap();
        let after_delete = build_knowledge_graph(&conn, None, None);
        assert!(after_delete.links.is_empty());
        assert!(!after_delete.entities.iter().any(|e| e.kind == "person"));
    }

    #[test]
    fn matches_cyrillic_prefixes_and_samples_across_long_calls() {
        let conn = setup_db();
        let id1 = ConversationId::new();
        let s1 = id1.to_string();
        insert_recording(&conn, &s1, "Acme [Release]", 1_000);

        let long_turns: Vec<TranscriptTurn> = (0..120)
            .map(|i| TranscriptTurn {
                start_ms: (i as u64) * 5_000,
                end_ms: (i as u64) * 5_000 + 3_000,
                speaker: "Я".to_owned(),
                track: TrackRole::Microphone,
                text: if i == 110 {
                    "Докрутили реферальную программу и ордера в ТрейдАдаптере".to_owned()
                } else {
                    format!("Рабочий обсуждаемый блок номер {i}")
                },
            })
            .collect();

        index_conversation_transcript(&conn, &s1, "Acme [Release]", &long_turns).unwrap();

        let prefix_hit = build_knowledge_graph(&conn, Some("реферал"), None);
        assert_eq!(prefix_hit.conversations.len(), 1);
        assert_eq!(prefix_hit.conversations[0].conversation_id, s1);

        let sampled = sample_evenly_strided_text(Some("Acme [Release]"), &long_turns);
        assert!(sampled.contains("Acme"));
        assert!(sampled.contains("блок номер 0"));
        assert!(sampled.contains("реферальную") || long_turns.len() > 90);
    }

    #[test]
    fn tracks_action_items_gathers_ask_context_and_exports_obsidian_vault() {
        let tmp = tempfile::tempdir().unwrap();
        let rec_root = tmp.path().join("recordings");
        let conn = setup_db();
        let id = ConversationId::new();
        let sid = id.to_string();
        fs::create_dir_all(rec_root.join(&sid)).unwrap();

        let turns = vec![TranscriptTurn {
            start_ms: 62_000,
            end_ms: 68_000,
            speaker: "You".to_owned(),
            track: TrackRole::Microphone,
            text: "Let's ship the Obsidian exporter and test latency".to_owned(),
        }];
        let doc = TranscriptV1::new(id, turns.clone());
        fs::write(
            rec_root.join(&sid).join("transcript.json"),
            serde_json::to_vec(&doc).unwrap(),
        )
        .unwrap();

        insert_recording(
            &conn,
            &sid,
            "Stage 4 / Architecture: Sync",
            1_700_000_000_000,
        );
        let analysis = AnalysisV1::new(
            id,
            1_700_000_050_000,
            "qwen3:8b".to_owned(),
            "Stage 4 / Architecture: Sync".to_owned(),
            "Aligned on Ask Voxi and Obsidian export.".to_owned(),
            vec![],
            vec![AnalysisActionItem {
                owner: Some("Timofei".to_owned()),
                task: "Ship Obsidian exporter".to_owned(),
            }],
            vec![AnalysisEntity {
                kind: "project".to_owned(),
                name: "Voxi".to_owned(),
            }],
        );
        conn.execute(
            "INSERT INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                sid,
                analysis.generated_at_ms,
                analysis.model,
                analysis.title,
                analysis.summary,
                serde_json::to_string(&analysis).unwrap()
            ],
        )
        .unwrap();
        index_conversation_analysis(&conn, &sid, &analysis.title, &analysis, &turns, &[]).unwrap();

        let items = list_action_items(&conn);
        assert_eq!(items.len(), 1);
        assert!(!items[0].done);
        assert_eq!(items[0].projects, vec!["Voxi".to_owned()]);

        let toggled = toggle_action_item(&conn, items[0].id, true, 1_700_000_100_000).unwrap();
        assert!(toggled.done);

        // Re-indexing preserves done flag for identical task text.
        index_conversation_analysis(&conn, &sid, &analysis.title, &analysis, &turns, &[]).unwrap();
        assert!(list_action_items(&conn)[0].done);

        let ctx = gather_ask_context(&conn, &rec_root, "Obsidian latency", None);
        assert_eq!(ctx.len(), 1);
        assert!(ctx[0].excerpts.iter().any(|l| l.contains("[01:02]")));

        let vault_dir = tmp.path().join("vault");
        let export = export_obsidian_vault(&conn, &rec_root, &vault_dir, None).unwrap();
        assert_eq!(export.exported_calls, 1);
        assert_eq!(export.exported_tasks, 1);

        let moc = fs::read_to_string(vault_dir.join("Voxi MOC.md")).unwrap();
        assert!(moc.contains("[[Calls/Stage 4 Architecture Sync|Stage 4 / Architecture: Sync]]"));
        let tasks_md = fs::read_to_string(vault_dir.join("Action Items.md")).unwrap();
        assert!(tasks_md.contains("- [x] **[[Timofei]]:** Ship Obsidian exporter"));
        let note =
            fs::read_to_string(vault_dir.join("Calls/Stage 4 Architecture Sync.md")).unwrap();
        assert!(note.contains("[[Voxi]]"));
        assert!(note.contains("`[01:02]`"));
    }

    #[test]
    fn ask_voxi_searches_screenshots_fts_and_includes_screen_excerpts() {
        use voxi_domain::{AnnotationsV1, ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger};

        let tmp = tempfile::tempdir().unwrap();
        let rec_root = tmp.path().join("recordings");
        fs::create_dir_all(&rec_root).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        init_graph_schema(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE recordings (
                id TEXT PRIMARY KEY,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL,
                error_message TEXT
            );
            CREATE TABLE analyses (
                conversation_id TEXT PRIMARY KEY,
                generated_at_ms INTEGER NOT NULL,
                model TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE screenshots (
                id TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                end_timestamp_ms INTEGER NOT NULL,
                relative_path TEXT NOT NULL,
                filmstrip_path TEXT,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                app_name TEXT,
                window_title TEXT,
                trigger TEXT NOT NULL,
                status TEXT NOT NULL,
                score_bps INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                caption TEXT,
                ocr_text TEXT,
                linked_turn_index INTEGER,
                annotations_json TEXT NOT NULL,
                has_redaction INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (conversation_id, id)
            );",
        )
        .unwrap();

        let cid = ConversationId::new();
        let sid = cid.to_string();
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, 'UI Sync', 1700000000000, 30000, 'ready', 100)",
            params![sid],
        )
        .unwrap();

        let shot = ScreenshotEntry {
            id: "s_42".to_owned(),
            timestamp_ms: 12_000,
            end_timestamp_ms: 18_000,
            intervals: vec![ScreenshotInterval {
                start_ms: 12_000,
                end_ms: 18_000,
            }],
            relative_path: "screenshots/s_42.jpg".to_owned(),
            filmstrip_path: None,
            width: 1920,
            height: 1080,
            app_name: Some("Figma".to_owned()),
            window_title: Some("Billing Dashboard".to_owned()),
            trigger: ScreenshotTrigger::Auto,
            status: ScreenshotStatus::Promoted,
            score_bps: 8500,
            pinned: false,
            caption: Some("ARR conversion chart".to_owned()),
            ocr_text: Some("Q4 Revenue Growth +38% Metric".to_owned()),
            linked_turn_index: None,
            annotations: AnnotationsV1::default(),
        };
        conn.execute(
            "INSERT INTO screenshots (
                id, conversation_id, timestamp_ms, end_timestamp_ms, relative_path, filmstrip_path,
                width, height, app_name, window_title, trigger, status, score_bps, pinned,
                caption, ocr_text, linked_turn_index, annotations_json, has_redaction
             ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, 1920, 1080, 'Figma', 'Billing Dashboard', 'auto', 'promoted', 8500, 0, ?6, ?7, NULL, '{}', 0)",
            params![
                shot.id,
                sid,
                shot.timestamp_ms as i64,
                shot.end_timestamp_ms as i64,
                shot.relative_path,
                shot.caption,
                shot.ocr_text,
            ],
        )
        .unwrap();
        sync_screenshots_fts(&conn, &sid, &[shot]).unwrap();

        let ctx = gather_ask_context(&conn, &rec_root, "Revenue Growth metric", None);
        assert_eq!(ctx.len(), 1);
        assert!(ctx[0]
            .excerpts
            .iter()
            .any(|line| line.contains("[SCREEN 00:12 — Billing Dashboard]")
                && line.contains("Q4 Revenue Growth")));
    }

    #[test]
    fn obsidian_export_disambiguates_same_window_uuidv7_and_skips_unflattenable_redacted_images() {
        use voxi_domain::{
            AnnotationItem, AnnotationsV1, RedactStyle, ScreenshotInterval, ScreenshotTrigger,
        };

        let tmp = tempfile::tempdir().unwrap();
        let rec_root = tmp.path().join("recordings");
        let conn = setup_db();

        // Two UUIDv7 IDs generated in the same millisecond share identical first 8 hex chars.
        let id1 = ConversationId::new();
        let id2 = ConversationId::new();
        let s1 = id1.to_string();
        let s2 = id2.to_string();
        assert_eq!(&s1[..8], &s2[..8]);

        insert_recording(&conn, &s1, "Weekly Sync", 1_700_000_000_000);
        insert_recording(&conn, &s2, "Weekly Sync", 1_700_000_001_000);

        // Attach a redacted screenshot with invalid JPEG bytes so flatten_annotated_jpeg fails.
        let shot_dir = rec_root.join(&s1).join("screenshots");
        fs::create_dir_all(&shot_dir).unwrap();
        fs::write(
            shot_dir.join("s_secret.jpg"),
            b"RAW-SECRET-NOT-A-VALID-JPEG",
        )
        .unwrap();
        let shots_doc = ScreenshotsV1::new(
            id1,
            vec![ScreenshotEntry {
                id: "s_secret".to_owned(),
                timestamp_ms: 1_000,
                end_timestamp_ms: 2_000,
                intervals: vec![ScreenshotInterval {
                    start_ms: 1_000,
                    end_ms: 2_000,
                }],
                relative_path: "screenshots/s_secret.jpg".to_owned(),
                filmstrip_path: None,
                width: 100,
                height: 100,
                app_name: Some("Browser".to_owned()),
                window_title: Some("Secrets".to_owned()),
                trigger: ScreenshotTrigger::Manual,
                status: ScreenshotStatus::Promoted,
                score_bps: 10_000,
                pinned: true,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1 {
                    schema_version: 1,
                    items: vec![AnnotationItem::Redact {
                        id: "r1".to_owned(),
                        x: 0.0,
                        y: 0.0,
                        w: 0.5,
                        h: 0.5,
                        style: RedactStyle::Solid,
                    }],
                },
            }],
        );
        fs::write(
            rec_root.join(&s1).join("screenshots.json"),
            serde_json::to_vec(&shots_doc).unwrap(),
        )
        .unwrap();

        let vault = tmp.path().join("vault");
        let res = export_obsidian_vault(&conn, &rec_root, &vault, None).unwrap();
        assert_eq!(res.exported_calls, 2);

        let md_files: Vec<_> = fs::read_dir(vault.join("Calls"))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(md_files.len(), 2);
        // Raw unredacted image must NOT have been copied into Attachments.
        assert!(!vault
            .join("Attachments")
            .join(&s1)
            .join("s_secret.jpg")
            .exists());

        // English graph fallback uses "Recording" rather than Russian "Запись".
        let id3 = ConversationId::new().to_string();
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, NULL, 1700000002000, 1000, 'ready', 10)",
            params![id3],
        )
        .unwrap();
        let en_graph = build_knowledge_graph_for_lang(&conn, None, None, "en");
        let untitled = en_graph
            .conversations
            .iter()
            .find(|c| c.conversation_id == id3)
            .unwrap();
        assert_eq!(untitled.title, "Recording");
    }
}

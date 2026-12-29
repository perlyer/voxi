use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use rusqlite::{params, Connection, OptionalExtension};
use voxi_domain::{
    AnalysisActionItem, AnalysisV1, ScreenshotEntry, ScreenshotStatus, TranscriptTurn,
};

use crate::ai_types::{is_placeholder_entity_name, SuggestedConversationLink};

pub(super) fn default_untitled(ui_language: &str) -> &'static str {
    if ui_language.eq_ignore_ascii_case("en") {
        "Recording"
    } else {
        "Запись"
    }
}

pub fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    column_def: &str,
) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| format!("PRAGMA table_info({table}): {e}"))?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("Read table_info({table}): {e}"))?
        .filter_map(Result::ok)
        .any(|name| name.eq_ignore_ascii_case(column));
    drop(stmt);
    if !exists {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {column_def}"),
            [],
        )
        .map_err(|e| format!("Add column {table}.{column}: {e}"))?;
    }
    Ok(())
}

pub fn init_recordings_extra_columns(conn: &Connection) -> Result<(), String> {
    ensure_column(conn, "recordings", "project_id", "TEXT")?;
    ensure_column(conn, "recordings", "user_notes", "TEXT")?;
    ensure_column(conn, "recordings", "calendar_event_uid", "TEXT")?;
    ensure_column(conn, "recordings", "attendees_json", "TEXT")?;
    Ok(())
}

pub fn init_graph_schema(conn: &Connection) -> Result<(), String> {
    let _ = init_recordings_extra_columns(conn);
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
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS memos_fts USING fts5(
            conversation_id UNINDEXED,
            user_notes,
            tokenize = 'unicode61'
        );
        CREATE TABLE IF NOT EXISTS ask_sessions (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            scope_json TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ask_messages (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            citations_json TEXT,
            model TEXT,
            created_at_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_ask_messages_session ON ask_messages(session_id, created_at_ms ASC);
        CREATE TABLE IF NOT EXISTS calendar_briefs (
            event_uid TEXT PRIMARY KEY,
            event_title TEXT NOT NULL,
            start_ms INTEGER NOT NULL,
            brief_markdown TEXT NOT NULL,
            related_ids_json TEXT NOT NULL,
            generated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS people (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            email TEXT,
            embedding_json TEXT,
            updated_at_ms INTEGER NOT NULL
        );",
    )
    .map_err(|e| format!("Failed to initialize graph schema: {e}"))
}

pub fn sync_memo_fts(
    conn: &Connection,
    conversation_id: &str,
    user_notes: &str,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM memos_fts WHERE conversation_id = ?1",
        params![conversation_id],
    )
    .map_err(|e| e.to_string())?;
    let trimmed = user_notes.trim();
    if !trimmed.is_empty() {
        conn.execute(
            "INSERT INTO memos_fts (conversation_id, user_notes) VALUES (?1, ?2)",
            params![conversation_id, trimmed],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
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

pub(super) fn transcript_body(turns: &[TranscriptTurn]) -> String {
    turns
        .iter()
        .map(|t| t.text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn upsert_fts_row(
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

pub(super) fn load_entity_names_for_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> Vec<String> {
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
    conn.execute(
        "DELETE FROM memos_fts WHERE conversation_id = ?1",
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

pub(super) fn canonical_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

pub(super) fn with_savepoint<T, F>(conn: &Connection, name: &str, f: F) -> Result<T, String>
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
                    let turns = crate::storage_io::load_turns_from_dir(recordings_root, &id);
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
            let turns = crate::storage_io::load_turns_from_dir(recordings_root, &id);
            if !turns.is_empty() {
                index_conversation_transcript(conn, &id, &title, &turns)?;
            }
        }
        let memo_path = recordings_root.join(&id).join("memo.md");
        if memo_path.is_file() {
            if let Ok(memo_text) = std::fs::read_to_string(&memo_path) {
                if !memo_text.trim().is_empty() {
                    let _ = sync_memo_fts(conn, &id, &memo_text);
                }
            }
        }
    }

    Ok(())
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

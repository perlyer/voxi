use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use rusqlite::{params, Connection};
use serde::Serialize;
use voxi_domain::{AnalysisNotesV1, AnalysisV1, ScreenshotEntry, ScreenshotStatus, ScreenshotsV1};
use voxi_screen_capture::render::flatten_annotated_jpeg;
use voxi_whisper::format_timestamp_mm_ss;

use super::{
    query::{
        list_action_items_for_lang, list_related_conversations_for_lang, ActionItemRecord,
        RelatedRecordingSummary,
    },
    schema::{default_untitled, load_entity_names_for_conversation},
};
use crate::storage_io::{escape_yaml_quoted, format_date_iso};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObsidianExportResult {
    pub output_dir: String,
    pub exported_calls: usize,
    pub exported_tasks: usize,
}

pub(super) fn sanitize_obsidian_filename(raw: &str, fallback_id: &str) -> String {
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
        let template_notes = fs::read(recordings_root.join(&conv_id).join("notes.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<AnalysisNotesV1>(&raw).ok())
            .map(|doc| doc.items)
            .unwrap_or_default();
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

        if let Ok(memo) = fs::read_to_string(recordings_root.join(&conv_id).join("memo.md")) {
            let clean_memo = memo.trim();
            if !clean_memo.is_empty() {
                md.push_str("## My Notes\n\n");
                md.push_str(clean_memo);
                md.push_str("\n\n");
            }
        }

        if !template_notes.is_empty() {
            for note in &template_notes {
                let body = note.markdown.trim();
                if body.is_empty() {
                    continue;
                }
                if template_notes.len() > 1 {
                    md.push_str(&format!("## {}\n\n", note.title.trim()));
                }
                md.push_str(body);
                md.push_str("\n\n");
            }
        } else if let Some(a) = &analysis {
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

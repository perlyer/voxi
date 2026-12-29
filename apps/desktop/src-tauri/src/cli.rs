use std::path::Path;

use serde_json::{json, Value};

use crate::{
    graph,
    mcp::{self, resolve_default_data_root},
    settings_store::load_settings,
};

const HELP_TEXT: &str = "\
Voxi headless CLI

USAGE:
  Voxi --mcp                                        Run local stdio MCP server
  Voxi list [--limit N] [--project NAME] [--since YYYY-MM-DD] [--json]
  Voxi search \"<query>\" [--since YYYY-MM-DD] [--project NAME] [--no-ocr] [--limit N] [--json]
  Voxi show <id> [--transcript] [--notes] [--memo] [--json]
  Voxi export <id> [--dir PATH] [--obsidian] [--json]
  Voxi --toggle-recording                           Toggle recording on running instance
  Voxi --start-hidden                               Start minimized in tray
";

pub fn is_cli_subcommand(arg: &str) -> bool {
    matches!(arg, "list" | "search" | "show" | "export" | "--help" | "-h")
}

pub fn run_cli(args: &[String]) -> Result<(), String> {
    let data_root = resolve_default_data_root()?;
    let output = run_cli_with_root(&data_root, args)?;
    println!("{output}");
    Ok(())
}

pub fn run_cli_with_root(data_root: &Path, args: &[String]) -> Result<String, String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Ok(HELP_TEXT.to_owned());
    };
    let rest = &args[1..];
    match cmd {
        "--help" | "-h" => Ok(HELP_TEXT.to_owned()),
        "list" => cli_list(data_root, rest),
        "search" => cli_search(data_root, rest),
        "show" => cli_show(data_root, rest),
        "export" => cli_export(data_root, rest),
        other => Err(format!("Unknown CLI command: {other}\n\n{HELP_TEXT}")),
    }
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == flag {
            return args.get(i + 1).cloned();
        }
        if let Some(val) = args[i].strip_prefix(&format!("{flag}=")) {
            return Some(val.to_owned());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn cli_list(data_root: &Path, args: &[String]) -> Result<String, String> {
    let as_json = has_flag(args, "--json");
    let limit = flag_value(args, "--limit")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(20);
    let project = flag_value(args, "--project");
    let since = flag_value(args, "--since");

    let payload = mcp::tools::tool_list_recordings(
        data_root,
        &json!({
            "limit": limit,
            "project": project,
            "date_from": since,
        }),
    )?;
    if as_json {
        return serde_json::to_string_pretty(&payload).map_err(|e| e.to_string());
    }
    let recs = payload
        .get("recordings")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if recs.is_empty() {
        return Ok("No recordings found.".to_owned());
    }
    let mut lines = Vec::with_capacity(recs.len());
    for rec in recs {
        let date = rec.get("date").and_then(Value::as_str).unwrap_or("");
        let id = rec
            .get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let title = rec.get("title").and_then(Value::as_str).unwrap_or("");
        let dur_ms = rec.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
        let dur_s = dur_ms / 1000;
        let proj = rec
            .get("project_id")
            .and_then(Value::as_str)
            .map(|p| format!(" [{p}]"))
            .unwrap_or_default();
        lines.push(format!(
            "{date}  {id}  {:02}:{:02}{proj}  {title}",
            dur_s / 60,
            dur_s % 60
        ));
    }
    Ok(lines.join("\n"))
}

fn cli_search(data_root: &Path, args: &[String]) -> Result<String, String> {
    let as_json = has_flag(args, "--json");
    let no_ocr = has_flag(args, "--no-ocr");
    let limit = flag_value(args, "--limit")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(20);
    let project = flag_value(args, "--project");
    let since = flag_value(args, "--since");
    let query = args
        .first()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .ok_or_else(|| "Usage: Voxi search \"<query>\" [--since YYYY-MM-DD] [--project NAME] [--no-ocr] [--json]".to_owned())?;

    let payload = mcp::tools::tool_search(
        data_root,
        &json!({
            "query": query,
            "project": project,
            "date_from": since,
            "include_ocr": !no_ocr,
            "limit": limit,
        }),
    )?;
    if as_json {
        return serde_json::to_string_pretty(&payload).map_err(|e| e.to_string());
    }
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if results.is_empty() {
        return Ok(format!("No matches for \"{query}\"."));
    }
    let mut lines = Vec::with_capacity(results.len());
    for hit in results {
        let date = hit.get("date").and_then(Value::as_str).unwrap_or("");
        let id = hit
            .get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let title = hit.get("title").and_then(Value::as_str).unwrap_or("");
        let source = hit.get("source").and_then(Value::as_str).unwrap_or("");
        let snippet = hit.get("snippet").and_then(Value::as_str).unwrap_or("");
        let ts = hit
            .get("timestamp_ms")
            .and_then(Value::as_u64)
            .map(|ms| {
                let s = ms / 1000;
                format!(" [{:02}:{:02}]", s / 60, s % 60)
            })
            .unwrap_or_default();
        lines.push(format!(
            "{date}  {title} ({source}{ts})\n  id={id}\n  {snippet}"
        ));
    }
    Ok(lines.join("\n\n"))
}

fn cli_show(data_root: &Path, args: &[String]) -> Result<String, String> {
    let as_json = has_flag(args, "--json");
    let only_transcript = has_flag(args, "--transcript");
    let only_notes = has_flag(args, "--notes");
    let only_memo = has_flag(args, "--memo");
    let id = args
        .first()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .ok_or_else(|| {
            "Usage: Voxi show <id> [--transcript] [--notes] [--memo] [--json]".to_owned()
        })?;

    let payload = mcp::tools::tool_get_recording(
        data_root,
        &json!({
            "conversation_id": id,
            "include_transcript": !only_notes && !only_memo || only_transcript,
        }),
    )?;
    if as_json {
        return serde_json::to_string_pretty(&payload).map_err(|e| e.to_string());
    }
    let title = payload.get("title").and_then(Value::as_str).unwrap_or("");
    let date = payload.get("date").and_then(Value::as_str).unwrap_or("");
    let mut out = vec![format!("# {title} ({date})")];
    let show_all = !only_transcript && !only_notes && !only_memo;

    if show_all || only_memo {
        let memo = payload
            .get("user_notes")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !memo.is_empty() {
            out.push(format!("\n## My Notes\n\n{memo}"));
        }
    }
    if show_all || only_notes {
        if let Some(notes) = payload.get("notes").and_then(Value::as_array) {
            for note in notes {
                let nt = note.get("title").and_then(Value::as_str).unwrap_or("Note");
                let md = note
                    .get("markdown")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                out.push(format!("\n## {nt}\n\n{md}"));
            }
        }
    }
    if show_all || only_transcript {
        if let Some(turns) = payload.get("transcript").and_then(Value::as_array) {
            if !turns.is_empty() {
                out.push("\n## Transcript\n".to_owned());
                for turn in turns {
                    let ms = turn.get("start_ms").and_then(Value::as_u64).unwrap_or(0);
                    let s = ms / 1000;
                    let speaker = turn.get("speaker").and_then(Value::as_str).unwrap_or("");
                    let text = turn.get("text").and_then(Value::as_str).unwrap_or("");
                    out.push(format!("[{:02}:{:02}] {speaker}: {text}", s / 60, s % 60));
                }
            }
        }
    }
    Ok(out.join("\n"))
}

fn cli_export(data_root: &Path, args: &[String]) -> Result<String, String> {
    let as_json = has_flag(args, "--json");
    let obsidian = has_flag(args, "--obsidian");
    let dir = flag_value(args, "--dir");
    let id = args
        .first()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .ok_or_else(|| "Usage: Voxi export <id> [--dir PATH] [--obsidian] [--json]".to_owned())?;

    if obsidian {
        let target_dir = dir
            .as_deref()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| data_root.join("obsidian-export"));
        let db_path = data_root.join("voxi.db");
        let conn = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| format!("Open voxi.db: {e}"))?;
        let settings = load_settings(&data_root.join("settings.json"));
        let export_data =
            graph::collect_obsidian_export_data_for_lang(&conn, Some(&id), &settings.ui_language)?;
        let res = graph::write_obsidian_export_data(
            export_data,
            &data_root.join("recordings"),
            &target_dir,
        )?;
        return if as_json {
            serde_json::to_string_pretty(&res).map_err(|e| e.to_string())
        } else {
            Ok(format!("Exported Obsidian note to {}", res.output_dir))
        };
    }

    let payload = mcp::tools::tool_export_notes(
        data_root,
        &json!({
            "conversation_id": id,
            "target_dir": dir,
        }),
    )?;
    if as_json {
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
    } else {
        Ok(format!(
            "Exported {} file(s) to {}",
            payload
                .get("files_count")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            payload
                .get("exported_dir")
                .and_then(Value::as_str)
                .unwrap_or("")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use tempfile::tempdir;
    use voxi_domain::ConversationId;

    #[test]
    fn cli_lists_and_searches_recordings() {
        let dir = tempdir().unwrap();
        let db = rusqlite::Connection::open(dir.path().join("voxi.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE recordings (
                id TEXT PRIMARY KEY, title TEXT, created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL, status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL, error_message TEXT
            );
            CREATE TABLE analyses (
                conversation_id TEXT PRIMARY KEY, generated_at_ms INTEGER NOT NULL,
                model TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL, payload_json TEXT NOT NULL
            );
            CREATE TABLE screenshots (
                id TEXT NOT NULL, conversation_id TEXT NOT NULL, timestamp_ms INTEGER NOT NULL,
                end_timestamp_ms INTEGER NOT NULL, relative_path TEXT NOT NULL, filmstrip_path TEXT,
                width INTEGER NOT NULL, height INTEGER NOT NULL, app_name TEXT, window_title TEXT,
                trigger TEXT NOT NULL, status TEXT NOT NULL, score_bps INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0, caption TEXT, ocr_text TEXT,
                linked_turn_index INTEGER, annotations_json TEXT NOT NULL, has_redaction INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (conversation_id, id)
            );",
        )
        .unwrap();
        graph::init_graph_schema(&db).unwrap();
        let id = ConversationId::new().to_string();
        db.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, project_id, user_notes)
             VALUES (?1, 'ACME Sync', 1733011200000, 120000, 'ready', 1024, 'acme', 'Check budget')",
            params![id],
        )
        .unwrap();
        graph::index_conversation_transcript(
            &db,
            &id,
            "ACME Sync",
            &[voxi_domain::TranscriptTurn {
                start_ms: 5000,
                end_ms: 8000,
                speaker: "You".to_owned(),
                track: voxi_domain::TrackRole::Microphone,
                text: "Let us double check the quarterly roadmap deadline".to_owned(),
            }],
        )
        .unwrap();
        graph::sync_memo_fts(&db, &id, "Check budget").unwrap();
        drop(db);

        let list_out = run_cli_with_root(dir.path(), &["list".into(), "--json".into()]).unwrap();
        let list_val: Value = serde_json::from_str(&list_out).unwrap();
        assert_eq!(list_val["recordings"].as_array().unwrap().len(), 1);
        assert_eq!(list_val["recordings"][0]["project_id"], "acme");

        let search_out = run_cli_with_root(
            dir.path(),
            &["search".into(), "budget".into(), "--json".into()],
        )
        .unwrap();
        let search_val: Value = serde_json::from_str(&search_out).unwrap();
        assert_eq!(search_val["results"].as_array().unwrap().len(), 1);
        assert_eq!(search_val["results"][0]["source"], "notes");
    }
}

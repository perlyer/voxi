use std::{
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use voxi_domain::{AnalysisNotesV1, AnalysisV1, TranscriptV1};

use crate::{
    ai::{self, ConfigAction},
    state::{self, AppSettings},
};

const APP_IDENTIFIER: &str = "io.github.perlyer.voxi";
const SETTINGS_FILE: &str = "settings.json";
const DB_FILE: &str = "voxi.db";
const RECORDINGS_DIR: &str = "recordings";
const NOTES_FILE: &str = "notes.json";
const TRANSCRIPT_FILE: &str = "transcript.json";
const ANALYSIS_FILE: &str = "analysis.json";

/// Resolves Voxi's runtime data directory matching Tauri's `app_data_dir()`.
/// Can be overridden via `VOXI_DATA_DIR` (useful for tests or portable setups).
pub fn resolve_default_data_root() -> Result<PathBuf, String> {
    if let Ok(explicit) = std::env::var("VOXI_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME environment variable is not set")?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(APP_IDENTIFIER))
    }

    #[cfg(target_os = "windows")]
    {
        let appdata =
            std::env::var("APPDATA").map_err(|_| "APPDATA environment variable is not set")?;
        Ok(PathBuf::from(appdata).join(APP_IDENTIFIER))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER));
            }
        }
        let home = std::env::var("HOME").map_err(|_| "HOME environment variable is not set")?;
        Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(APP_IDENTIFIER))
    }
}

/// Builds a ready-to-paste `mcpServers` JSON snippet for Cursor / Claude Desktop / Antigravity.
pub fn build_mcp_client_config_json() -> String {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/Applications/Voxi.app/Contents/MacOS/Voxi".to_owned()
            } else if cfg!(target_os = "windows") {
                "Voxi.exe".to_owned()
            } else {
                "voxi".to_owned()
            }
        });

    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "voxi": {
                "command": exe,
                "args": ["--mcp"]
            }
        }
    }))
    .unwrap_or_default()
}

/// Entrypoint for `Voxi --mcp` (JSON-RPC 2.0 over newline-delimited stdio).
pub fn run_mcp_stdio() -> Result<(), String> {
    let data_root = resolve_default_data_root()?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("MCP stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                });
                write_json_line(&mut out, &resp)?;
                continue;
            }
        };

        if let Some(resp) = handle_jsonrpc_message(&data_root, &parsed) {
            write_json_line(&mut out, &resp)?;
        }
    }

    Ok(())
}

fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    writer
        .write_all(line.as_bytes())
        .map_err(|e| format!("MCP stdout write error: {e}"))?;
    writer
        .write_all(b"\n")
        .map_err(|e| format!("MCP stdout write error: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("MCP stdout flush error: {e}"))
}

pub fn handle_jsonrpc_message(data_root: &Path, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // Notifications do not have an `id` and must not receive a response.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "voxi",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions()
            }
        })),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(data_root, tool_name, &args) {
                Ok(payload) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {
                                "type": "text",
                                "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
                            }
                        ],
                        "isError": false
                    }
                })),
                Err(err) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            {
                                "type": "text",
                                "text": err
                            }
                        ],
                        "isError": true
                    }
                })),
            }
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        })),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "voxi_get_settings",
            "description": "Read current Voxi configuration (templates, project routing rules, AI export folder, speech, screen capture, general flags). API keys are redacted.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "voxi_apply_config_actions",
            "description": "Apply structured configuration actions to Voxi settings.json (upsert/delete AI templates, upsert/delete project auto-routing rules with export folders, toggle general/speech/screen/AI options).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "actions": {
                        "type": "array",
                        "description": "List of tagged ConfigAction objects (upsert_template, delete_template, upsert_project_rule, delete_project_rule, set_general, set_speech, set_screen, set_ai).",
                        "items": { "type": "object" }
                    }
                },
                "required": ["actions"]
            }
        },
        {
            "name": "voxi_list_recordings",
            "description": "List recent Voxi call recordings from voxi.db, optionally filtered by substring query on title.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional case-insensitive title filter" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                }
            }
        },
        {
            "name": "voxi_get_recording",
            "description": "Read a recording's transcript and generated AI notes (Markdown) by conversation_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "conversation_id": { "type": "string" },
                    "include_transcript": { "type": "boolean", "default": true }
                },
                "required": ["conversation_id"]
            }
        },
        {
            "name": "voxi_export_notes",
            "description": "Export a recording's AI notes as Markdown files into target_dir (or automatically into the matched project rule's export_folder / global export_folder).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "conversation_id": { "type": "string" },
                    "target_dir": { "type": "string", "description": "Optional explicit destination directory" }
                },
                "required": ["conversation_id"]
            }
        }
    ])
}

fn call_tool(data_root: &Path, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "voxi_get_settings" => tool_get_settings(data_root),
        "voxi_apply_config_actions" => tool_apply_config_actions(data_root, args),
        "voxi_list_recordings" => tool_list_recordings(data_root, args),
        "voxi_get_recording" => tool_get_recording(data_root, args),
        "voxi_export_notes" => tool_export_notes(data_root, args),
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn mask_settings_for_mcp(mut settings: AppSettings) -> Value {
    if !settings.ai.api_key.trim().is_empty() {
        settings.ai.api_key = "***REDACTED***".to_owned();
    }
    for profile in settings.ai.profiles.values_mut() {
        if !profile.api_key.trim().is_empty() {
            profile.api_key = "***REDACTED***".to_owned();
        }
    }
    serde_json::to_value(settings).unwrap_or_else(|_| json!({}))
}

fn tool_get_settings(data_root: &Path) -> Result<Value, String> {
    let settings = state::load_settings(&data_root.join(SETTINGS_FILE));
    Ok(json!({
        "data_root": data_root.display().to_string(),
        "settings": mask_settings_for_mcp(settings),
    }))
}

fn tool_apply_config_actions(data_root: &Path, args: &Value) -> Result<Value, String> {
    let raw_actions = args
        .get("actions")
        .ok_or_else(|| "Missing required parameter: actions".to_owned())?;
    let actions: Vec<ConfigAction> = serde_json::from_value(raw_actions.clone())
        .map_err(|e| format!("Invalid actions payload: {e}"))?;
    if actions.is_empty() {
        return Err("Actions list must not be empty".to_owned());
    }

    let settings_path = data_root.join(SETTINGS_FILE);
    let current = state::load_settings(&settings_path);
    let (next_settings, changes) = ai::apply_config_actions(&current, &actions);

    fs::create_dir_all(data_root).map_err(|e| format!("Create data_root: {e}"))?;
    let serialized = serde_json::to_string_pretty(&next_settings).map_err(|e| e.to_string())?;
    let tmp = settings_path.with_extension("json.part");
    fs::write(&tmp, serialized).map_err(|e| format!("Write temp settings: {e}"))?;
    fs::rename(&tmp, &settings_path).map_err(|e| format!("Save settings.json: {e}"))?;

    Ok(json!({
        "ok": true,
        "changes": changes,
        "templates_count": next_settings.ai.templates.len(),
        "project_rules_count": next_settings.ai.project_rules.len(),
    }))
}

fn open_db_readonly(data_root: &Path) -> Result<Connection, String> {
    let db_path = data_root.join(DB_FILE);
    if !db_path.is_file() {
        return Err(format!("Voxi database not found at {}", db_path.display()));
    }
    Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Open voxi.db: {e}"))
}

fn tool_list_recordings(data_root: &Path, args: &Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 100) as i64;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let conn = open_db_readonly(data_root)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, title, created_at_ms, duration_ms, status
             FROM recordings
             ORDER BY created_at_ms DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(
            params![if query.is_some() { 500_i64 } else { limit }],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(|e| e.to_string())?;

    let mut items = Vec::new();
    for row in rows.flatten() {
        let (id, title, created_at_ms, duration_ms, status) = row;
        let display_title = title.unwrap_or_else(|| "Recording".to_owned());
        if let Some(q) = &query {
            if !display_title.to_lowercase().contains(q) && !id.to_lowercase().contains(q) {
                continue;
            }
        }
        let rec_dir = data_root.join(RECORDINGS_DIR).join(&id);
        let has_notes = rec_dir.join(NOTES_FILE).is_file() || rec_dir.join(ANALYSIS_FILE).is_file();
        items.push(json!({
            "conversation_id": id,
            "title": display_title,
            "date": state::format_ymd_utc(created_at_ms),
            "created_at_ms": created_at_ms,
            "duration_ms": duration_ms,
            "status": status,
            "has_ai_notes": has_notes,
        }));
        if items.len() >= limit as usize {
            break;
        }
    }

    Ok(json!({ "recordings": items }))
}

fn validate_conv_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err("Invalid conversation_id".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn tool_get_recording(data_root: &Path, args: &Value) -> Result<Value, String> {
    let conv_id = validate_conv_id(
        args.get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )?;
    let include_transcript = args
        .get("include_transcript")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let rec_dir = data_root.join(RECORDINGS_DIR).join(&conv_id);
    if !rec_dir.is_dir() {
        return Err(format!("Recording directory not found for {conv_id}"));
    }

    let (title, created_at_ms, duration_ms) = open_db_readonly(data_root)
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT title, created_at_ms, duration_ms FROM recordings WHERE id = ?1",
                params![&conv_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?
                            .unwrap_or_else(|| "Recording".to_owned()),
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .ok()
        })
        .unwrap_or_else(|| ("Recording".to_owned(), 0, 0));

    let notes: Vec<Value> = fs::read(rec_dir.join(NOTES_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisNotesV1>(&b).ok())
        .map(|doc| {
            doc.items
                .into_iter()
                .map(|n| {
                    json!({
                        "id": n.id,
                        "template_id": n.template_id,
                        "title": n.title,
                        "filename": n.filename,
                        "model": n.model,
                        "markdown": n.markdown,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let legacy_analysis = fs::read(rec_dir.join(ANALYSIS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisV1>(&b).ok());

    let transcript = if include_transcript {
        fs::read(rec_dir.join(TRANSCRIPT_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<TranscriptV1>(&b).ok())
            .map(|t| {
                t.turns
                    .into_iter()
                    .map(|turn| {
                        json!({
                            "start_ms": turn.start_ms,
                            "speaker": turn.speaker,
                            "text": turn.text,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    Ok(json!({
        "conversation_id": conv_id,
        "title": title,
        "date": state::format_ymd_utc(created_at_ms),
        "created_at_ms": created_at_ms,
        "duration_ms": duration_ms,
        "notes": notes,
        "legacy_analysis": legacy_analysis,
        "transcript": transcript,
    }))
}

fn tool_export_notes(data_root: &Path, args: &Value) -> Result<Value, String> {
    let conv_id = validate_conv_id(
        args.get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )?;
    let rec_dir = data_root.join(RECORDINGS_DIR).join(&conv_id);
    if !rec_dir.is_dir() {
        return Err(format!("Recording directory not found for {conv_id}"));
    }

    let settings = state::load_settings(&data_root.join(SETTINGS_FILE));
    let (title, created_ms) = open_db_readonly(data_root)
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT title, created_at_ms FROM recordings WHERE id = ?1",
                params![&conv_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?
                            .unwrap_or_else(|| "meeting".to_owned()),
                        r.get::<_, i64>(1)?,
                    ))
                },
            )
            .ok()
        })
        .unwrap_or_else(|| ("meeting".to_owned(), 0));

    let turns = fs::read(rec_dir.join(TRANSCRIPT_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<TranscriptV1>(&b).ok())
        .map(|t| t.turns)
        .unwrap_or_default();

    let target_dir = args
        .get("target_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            ai::match_project_rule(&settings.ai.project_rules, &title, &turns).and_then(|r| {
                r.export_folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
        })
        .or_else(|| {
            settings
                .ai
                .export_folder
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .ok_or_else(|| {
            "No export folder specified or configured in Settings / Project Rules".to_owned()
        })?;

    let notes = fs::read(rec_dir.join(NOTES_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisNotesV1>(&b).ok())
        .map(|doc| doc.items)
        .unwrap_or_default();
    let legacy_analysis = fs::read(rec_dir.join(ANALYSIS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisV1>(&b).ok());

    let exported_path = state::write_notes_export_dir(
        Path::new(&target_dir),
        &title,
        created_ms,
        &notes,
        legacy_analysis.as_ref(),
        &settings.ui_language,
    )?;

    Ok(json!({
        "ok": true,
        "exported_dir": exported_path,
        "files_count": if !notes.is_empty() { notes.len() } else { 1 },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use voxi_domain::{AnalysisNoteV1, ConversationId};

    #[test]
    fn mcp_initialize_and_tools_list() {
        let tmp = TempDir::new().unwrap();
        let init = handle_jsonrpc_message(
            tmp.path(),
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "voxi");

        let notif = handle_jsonrpc_message(
            tmp.path(),
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        );
        assert!(notif.is_none());

        let tools = handle_jsonrpc_message(
            tmp.path(),
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .unwrap();
        let list = tools["result"]["tools"].as_array().unwrap();
        assert!(list
            .iter()
            .any(|t| t["name"] == "voxi_apply_config_actions"));
        assert!(list.iter().any(|t| t["name"] == "voxi_export_notes"));
    }

    #[test]
    fn mcp_masks_api_keys_and_applies_project_rule() {
        let tmp = TempDir::new().unwrap();
        let mut initial = AppSettings::default();
        initial.ai.api_key = "sk-super-secret".to_owned();
        fs::write(
            tmp.path().join(SETTINGS_FILE),
            serde_json::to_string_pretty(&initial).unwrap(),
        )
        .unwrap();

        let got = handle_jsonrpc_message(
            tmp.path(),
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "voxi_get_settings", "arguments": {} }
            }),
        )
        .unwrap();
        let text = got["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("sk-super-secret"));
        assert!(text.contains("***REDACTED***"));

        let applied = handle_jsonrpc_message(
            tmp.path(),
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "voxi_apply_config_actions",
                    "arguments": {
                        "actions": [
                            {
                                "action": "upsert_project_rule",
                                "name": "Acme",
                                "match_keywords": ["acme", "релиз", "спринт"],
                                "template_ids": ["summary", "tasks", "roadmap"],
                                "export_folder": "/tmp/acme/meetings",
                                "auto_export": true
                            },
                            {
                                "action": "set_general",
                                "show_graph": false
                            }
                        ]
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(applied["result"]["isError"], false);

        let saved = state::load_settings(&tmp.path().join(SETTINGS_FILE));
        assert_eq!(saved.ai.api_key, "sk-super-secret");
        assert!(!saved.show_graph);
        assert_eq!(saved.ai.project_rules.len(), 1);
        assert_eq!(saved.ai.project_rules[0].name, "Acme");
        assert_eq!(
            saved.ai.project_rules[0].export_folder.as_deref(),
            Some("/tmp/acme/meetings")
        );
    }

    #[test]
    fn mcp_exports_notes_using_matched_project_rule() {
        let tmp = TempDir::new().unwrap();
        let export_root = tmp.path().join("acme-meetings");

        let mut settings = AppSettings::default();
        settings.ai.project_rules.push(ai::AiProjectRule {
            id: "acme".to_owned(),
            name: "Acme".to_owned(),
            enabled: true,
            match_keywords: vec!["acme".to_owned(), "релиз".to_owned()],
            template_ids: vec!["summary".to_owned()],
            export_folder: Some(export_root.display().to_string()),
            auto_export: true,
        });
        fs::write(
            tmp.path().join(SETTINGS_FILE),
            serde_json::to_string_pretty(&settings).unwrap(),
        )
        .unwrap();

        let conv_id = ConversationId::new();
        let conv_str = conv_id.to_string();
        let conn = Connection::open(tmp.path().join(DB_FILE)).unwrap();
        conn.execute(
            "CREATE TABLE recordings (
                id TEXT PRIMARY KEY,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL,
                error_message TEXT
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO recordings VALUES (?1, ?2, ?3, 60000, 'ready', 1024, NULL)",
            params![&conv_str, "Acme релиз", 1_765_843_200_000_i64],
        )
        .unwrap();

        let rec_dir = tmp.path().join(RECORDINGS_DIR).join(&conv_str);
        fs::create_dir_all(&rec_dir).unwrap();
        let notes_doc = AnalysisNotesV1::new(
            conv_id,
            vec![AnalysisNoteV1 {
                id: "summary".to_owned(),
                template_id: Some("summary".to_owned()),
                title: "Саммари встречи".to_owned(),
                filename: "summary.md".to_owned(),
                model: "gpt-4o-mini".to_owned(),
                generated_at_ms: 1_765_843_200_000,
                prompt_used: "Summarize".to_owned(),
                markdown: "## Суть\nОбсудили Acme.".to_owned(),
            }],
        );
        fs::write(
            rec_dir.join(NOTES_FILE),
            serde_json::to_string_pretty(&notes_doc).unwrap(),
        )
        .unwrap();

        let resp = handle_jsonrpc_message(
            tmp.path(),
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "voxi_export_notes",
                    "arguments": { "conversation_id": conv_str }
                }
            }),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], false);
        let payload: Value =
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let exported_dir = PathBuf::from(payload["exported_dir"].as_str().unwrap());
        assert!(exported_dir.starts_with(&export_root));
        assert!(exported_dir.join("summary.md").is_file());
    }
}

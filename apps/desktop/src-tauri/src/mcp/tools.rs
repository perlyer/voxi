use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use voxi_domain::{AnalysisNotesV1, AnalysisV1};

use super::{DB_FILE, NOTES_FILE, RECORDINGS_DIR, SETTINGS_FILE};
use crate::{
    ai,
    ai_types::ConfigAction,
    graph,
    settings_store::{load_settings, save_settings_atomic, AppSettings},
    storage_io::{
        acquire_settings_file_lock, days_from_civil, days_in_month, format_date_iso,
        load_turns_from_dir, write_notes_export_dir,
    },
};

const ANALYSIS_FILE: &str = "analysis.json";

/// Parses `YYYY-MM-DD` into UTC Unix epoch milliseconds (`end_of_day = true` adds 23:59:59.999).
pub(crate) fn parse_ymd_ms(raw: &str, end_of_day: bool) -> Option<i64> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some()
        || !(1970..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=days_in_month(y, m)).contains(&d)
    {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let base_ms = days.checked_mul(86_400_000)?;
    if end_of_day {
        base_ms.checked_add(86_399_999)
    } else {
        Some(base_ms)
    }
}

fn parse_optional_date_arg(
    args: &Value,
    key: &str,
    end_of_day: bool,
) -> Result<Option<i64>, String> {
    let Some(raw) = args.get(key) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(s) = raw.as_str() else {
        return Err(format!("Invalid {key} (expected YYYY-MM-DD)"));
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    parse_ymd_ms(trimmed, end_of_day)
        .map(Some)
        .ok_or_else(|| format!("Invalid {key} '{trimmed}' (expected YYYY-MM-DD)"))
}

fn redact_secret_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return raw.to_owned();
    }
    let Ok(mut parsed) = reqwest::Url::parse(trimmed) else {
        return "***REDACTED***".to_owned();
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
    }
    if parsed.query().is_some() {
        parsed.set_query(Some("REDACTED"));
    }
    // Mask opaque path tokens (e.g. Google/Apple private ICS URLs, Slack/Discord/Zapier webhook secrets).
    let seg_list: Vec<String> = parsed
        .path_segments()
        .map(|segs| segs.map(str::to_owned).collect())
        .unwrap_or_default();
    let multi_seg_secret_path = seg_list.len() >= 3
        && seg_list.iter().any(|s| {
            let lower = s.to_ascii_lowercase();
            lower.contains("webhook") || lower.contains("hook") || lower == "services"
        });
    let segments: Vec<String> = seg_list
        .into_iter()
        .enumerate()
        .map(|(idx, seg)| {
            let looks_opaque = seg.len() >= 16
                && seg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if looks_opaque || (multi_seg_secret_path && idx >= 1 && !seg.is_empty()) {
                "***".to_owned()
            } else {
                seg
            }
        })
        .collect();
    if !segments.is_empty() {
        parsed.set_path(&format!("/{}", segments.join("/")));
    }
    parsed.to_string()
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
    if settings
        .diarization
        .api_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty())
    {
        settings.diarization.api_key = Some("***REDACTED***".to_owned());
    }
    if let Some(ref mut endpoint) = settings.diarization.endpoint_url {
        if !endpoint.trim().is_empty() {
            *endpoint = redact_secret_url(endpoint);
        }
    }
    for source in &mut settings.calendar.ics_sources {
        source.url_or_path = redact_secret_url(&source.url_or_path);
    }
    for hook in &mut settings.webhooks {
        if !hook.url.trim().is_empty() {
            hook.url = redact_secret_url(&hook.url);
        }
        if hook
            .auth_header
            .as_deref()
            .is_some_and(|h| !h.trim().is_empty())
        {
            hook.auth_header = Some("***REDACTED***".to_owned());
        }
    }
    serde_json::to_value(settings).unwrap_or_else(|_| json!({}))
}

pub(super) fn tool_get_settings(data_root: &Path) -> Result<Value, String> {
    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    Ok(json!({
        "data_root": data_root.display().to_string(),
        "settings": mask_settings_for_mcp(settings),
    }))
}

const MIN_MCP_RETENTION_DAYS: u32 = 7;

fn check_export_path_denylist(path: &Path) -> Result<(), String> {
    let mut normal_components: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err("Export folder path must not contain '..'".to_owned());
            }
            Component::Normal(seg) => {
                let s = seg.to_string_lossy().to_ascii_lowercase();
                if matches!(s.as_str(), ".ssh" | ".gnupg" | ".aws" | ".kube" | ".config") {
                    return Err(format!(
                        "Refusing export into sensitive directory segment: {s}"
                    ));
                }
                normal_components.push(s);
            }
            _ => {}
        }
    }
    if normal_components.is_empty() {
        return Err("Refusing export into filesystem root".to_owned());
    }
    let first = normal_components[0].as_str();
    let second = normal_components.get(1).map(String::as_str);
    let blocked_top = matches!(
        first,
        "etc"
            | "usr"
            | "bin"
            | "sbin"
            | "system"
            | "library"
            | "proc"
            | "sys"
            | "dev"
            | "boot"
            | "windows"
            | "program files"
            | "program files (x86)"
    ) || (first == "var" && second == Some("root"))
        || (first == "private"
            && matches!(second, Some("etc" | "var"))
            && (second == Some("etc")
                || normal_components.get(2).map(String::as_str) == Some("root")));
    if blocked_top {
        return Err(format!(
            "Refusing export into system directory: {}",
            path.display()
        ));
    }
    Ok(())
}

pub(super) fn validate_mcp_export_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Export folder path is empty".to_owned());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("Export folder path must be absolute".to_owned());
    }
    check_export_path_denylist(&path)?;

    // Walk existing prefix components: reject user-owned symlinks (tolerating OS root
    // aliases like macOS `/var -> /private/var` and `/tmp -> /private/tmp`) and
    // canonicalize the deepest existing ancestor to re-run the denylist.
    let mut cur = PathBuf::new();
    let mut deepest_existing: Option<PathBuf> = None;
    let mut tail_components: Vec<std::ffi::OsString> = Vec::new();
    let mut depth = 0usize;
    for comp in path.components() {
        if deepest_existing.is_some() && !tail_components.is_empty() {
            if let Component::Normal(seg) = comp {
                tail_components.push(seg.to_os_string());
            }
            continue;
        }
        cur.push(comp);
        if matches!(comp, Component::Normal(_)) {
            depth += 1;
        }
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let is_os_root_alias = cfg!(target_os = "macos")
                        && depth == 1
                        && matches!(cur.to_str(), Some("/tmp") | Some("/var") | Some("/etc"));
                    if !is_os_root_alias {
                        return Err("Refusing export into symlink target directory".to_owned());
                    }
                } else if !meta.is_dir() {
                    return Err("Export target path exists and is not a directory".to_owned());
                }
                deepest_existing = Some(cur.clone());
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if let Component::Normal(seg) = comp {
                    tail_components.push(seg.to_os_string());
                }
            }
            Err(err) => return Err(format!("Inspect export directory: {err}")),
        }
    }

    if let Some(existing) = deepest_existing {
        let mut resolved = fs::canonicalize(&existing)
            .map_err(|e| format!("Canonicalize export directory: {e}"))?;
        for seg in &tail_components {
            resolved.push(seg);
        }
        check_export_path_denylist(&resolved)?;
    }
    Ok(path)
}

fn validate_mcp_config_actions(actions: &[ConfigAction]) -> Result<(), String> {
    for action in actions {
        match action {
            ConfigAction::SetGeneral {
                retention_days: Some(days),
                ..
            } if *days < MIN_MCP_RETENTION_DAYS => {
                return Err(format!(
                    "MCP cannot set retention_days below {MIN_MCP_RETENTION_DAYS} days; adjust this directly in Voxi Settings"
                ));
            }
            ConfigAction::UpsertProjectRule {
                export_folder: Some(folder),
                ..
            } if !folder.trim().is_empty() => {
                validate_mcp_export_dir(folder)?;
            }
            ConfigAction::SetAi {
                export_folder: Some(folder),
                ..
            } if !folder.trim().is_empty() => {
                validate_mcp_export_dir(folder)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn tool_apply_config_actions(data_root: &Path, args: &Value) -> Result<Value, String> {
    let raw_actions = args
        .get("actions")
        .ok_or_else(|| "Missing required parameter: actions".to_owned())?;
    let actions: Vec<ConfigAction> = serde_json::from_value(raw_actions.clone())
        .map_err(|e| format!("Invalid actions payload: {e}"))?;
    if actions.is_empty() {
        return Err("Actions list must not be empty".to_owned());
    }
    validate_mcp_config_actions(&actions)?;

    let _lock = acquire_settings_file_lock(data_root)?;
    let settings_path = data_root.join(SETTINGS_FILE);
    let current = load_settings(&settings_path);
    let (next_settings, changes) = ai::apply_config_actions(&current, &actions);

    save_settings_atomic(data_root, &next_settings)?;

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
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("Open voxi.db: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    Ok(conn)
}

pub fn tool_list_recordings(data_root: &Path, args: &Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 100) as usize;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let project_filter = args
        .get("project")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let date_from_ms = parse_optional_date_arg(args, "date_from", false)?;
    let date_to_ms = parse_optional_date_arg(args, "date_to", true)?;
    let has_analysis_filter = args.get("has_analysis").and_then(Value::as_bool);

    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    let conn = open_db_readonly(data_root)?;
    let has_project_col = conn
        .prepare("SELECT project_id FROM recordings LIMIT 0")
        .is_ok();
    let has_notes_col = conn
        .prepare("SELECT user_notes FROM recordings LIMIT 0")
        .is_ok();
    let select_sql = match (has_project_col, has_notes_col) {
        (true, true) => {
            "SELECT id, title, created_at_ms, duration_ms, status, project_id, user_notes
             FROM recordings ORDER BY created_at_ms DESC"
        }
        (true, false) => {
            "SELECT id, title, created_at_ms, duration_ms, status, project_id, NULL
             FROM recordings ORDER BY created_at_ms DESC"
        }
        _ => {
            "SELECT id, title, created_at_ms, duration_ms, status, NULL, NULL
             FROM recordings ORDER BY created_at_ms DESC"
        }
    };
    struct RawRecordingRow {
        id: String,
        title: Option<String>,
        created_at_ms: i64,
        duration_ms: i64,
        status: String,
        project_id: Option<String>,
        user_notes: Option<String>,
    }
    let mut stmt = conn.prepare(select_sql).map_err(|e| e.to_string())?;
    let rows_vec: Vec<RawRecordingRow> = stmt
        .query_map([], |r| {
            Ok(RawRecordingRow {
                id: r.get(0)?,
                title: r.get(1)?,
                created_at_ms: r.get(2)?,
                duration_ms: r.get(3)?,
                status: r.get(4)?,
                project_id: r.get(5)?,
                user_notes: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();

    let mut items = Vec::new();
    for row in rows_vec {
        let RawRecordingRow {
            id,
            title,
            created_at_ms,
            duration_ms,
            status,
            project_id,
            user_notes,
        } = row;
        let display_title = title.unwrap_or_else(|| "Recording".to_owned());
        if let Some(ref q) = query {
            if !display_title.to_lowercase().contains(q) && !id.to_lowercase().contains(q) {
                continue;
            }
        }
        if let Some(from) = date_from_ms {
            if created_at_ms < from {
                continue;
            }
        }
        if let Some(to) = date_to_ms {
            if created_at_ms > to {
                continue;
            }
        }
        if let Some(ref proj) = project_filter {
            let mut matched = project_id
                .as_deref()
                .is_some_and(|p| p.to_lowercase() == *proj);
            if !matched {
                if let Some(rule) = settings
                    .ai
                    .project_rules
                    .iter()
                    .find(|r| r.id.to_lowercase() == *proj || r.name.to_lowercase() == *proj)
                {
                    let tl = display_title.to_lowercase();
                    matched = project_id.as_deref() == Some(rule.id.as_str())
                        || rule.match_keywords.iter().any(|kw| {
                            let c = kw.trim().to_lowercase();
                            !c.is_empty() && tl.contains(&c)
                        });
                }
            }
            if !matched {
                continue;
            }
        }
        let rec_dir = data_root.join(RECORDINGS_DIR).join(&id);
        let has_notes = rec_dir.join(NOTES_FILE).is_file() || rec_dir.join(ANALYSIS_FILE).is_file();
        if let Some(want) = has_analysis_filter {
            if has_notes != want {
                continue;
            }
        }
        let has_user_notes = user_notes.as_deref().is_some_and(|s| !s.trim().is_empty())
            || fs::metadata(rec_dir.join("memo.md")).is_ok_and(|m| m.is_file() && m.len() > 0);
        items.push(json!({
            "conversation_id": id,
            "title": display_title,
            "date": format_date_iso(created_at_ms),
            "created_at_ms": created_at_ms,
            "duration_ms": duration_ms,
            "status": status,
            "project_id": project_id,
            "has_ai_notes": has_notes,
            "has_user_notes": has_user_notes,
        }));
        if items.len() >= limit {
            break;
        }
    }

    Ok(json!({ "recordings": items }))
}

pub fn tool_search(data_root: &Path, args: &Value) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required parameter: query".to_owned())?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 100) as usize;
    let project = args
        .get("project")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let include_ocr = args
        .get("include_ocr")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let date_from_ms = parse_optional_date_arg(args, "date_from", false)?;
    let date_to_ms = parse_optional_date_arg(args, "date_to", true)?;

    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    let conn = open_db_readonly(data_root)?;
    let hits = graph::search_recordings_fts(
        &conn,
        &data_root.join(RECORDINGS_DIR),
        query,
        project,
        date_from_ms,
        date_to_ms,
        false,
        include_ocr,
        &settings.ai.project_rules,
        limit,
    );

    let mut results = Vec::with_capacity(hits.len());
    for hit in hits {
        let (title, created_at_ms) = conn
            .query_row(
                "SELECT COALESCE(title, 'Recording'), created_at_ms FROM recordings WHERE id = ?1",
                params![&hit.conversation_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap_or_else(|_| ("Recording".to_owned(), 0));
        results.push(json!({
            "conversation_id": hit.conversation_id,
            "title": title,
            "date": format_date_iso(created_at_ms),
            "source": hit.source,
            "timestamp_ms": hit.timestamp_ms,
            "snippet": hit.snippet,
        }));
    }
    Ok(json!({ "query": query, "results": results }))
}

pub fn tool_get_timeline(data_root: &Path, args: &Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(1, 100) as usize;
    let project = args
        .get("project")
        .or_else(|| args.get("entity"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let date_from_ms = parse_optional_date_arg(args, "date_from", false)?;
    let date_to_ms = parse_optional_date_arg(args, "date_to", true)?;

    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    let conn = open_db_readonly(data_root)?;
    let scope = crate::ai_types::AskScope {
        mode: if project.is_some() {
            "project".to_owned()
        } else {
            "all".to_owned()
        },
        project: project.map(str::to_owned),
        date_from_ms,
        date_to_ms,
        ..Default::default()
    };
    let contexts = graph::gather_ask_context_scoped(
        &conn,
        &data_root.join(RECORDINGS_DIR),
        query,
        &scope,
        &settings.ai.project_rules,
        &settings.ui_language,
        false,
    );

    let mut entries = Vec::new();
    for ctx in contexts.into_iter().take(limit) {
        let rec_dir = data_root.join(RECORDINGS_DIR).join(&ctx.conversation_id);
        let note_titles: Vec<String> = fs::read(rec_dir.join(NOTES_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<AnalysisNotesV1>(&b).ok())
            .map(|d| d.items.into_iter().map(|n| n.title).collect())
            .unwrap_or_default();
        let shots_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM screenshots WHERE conversation_id = ?1 AND status != 'dismissed'",
                params![&ctx.conversation_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        entries.push(json!({
            "conversation_id": ctx.conversation_id,
            "date": ctx.date,
            "title": ctx.title,
            "project": ctx.project,
            "summary": ctx.summary,
            "user_notes": ctx.user_notes,
            "action_items": ctx.action_items,
            "entities": ctx.entities,
            "notes_titles": note_titles,
            "screenshots_count": shots_count,
        }));
    }
    Ok(json!({ "timeline": entries }))
}

pub fn tool_list_action_items(data_root: &Path, args: &Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let owner = args.get("owner").and_then(Value::as_str);
    let done = args.get("done").and_then(Value::as_bool);
    let project = args.get("project").and_then(Value::as_str);
    let date_from_ms = parse_optional_date_arg(args, "date_from", false)?;
    let date_to_ms = parse_optional_date_arg(args, "date_to", true)?;

    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    let conn = open_db_readonly(data_root)?;
    let items = graph::list_action_items_filtered(
        &conn,
        &settings.ui_language,
        owner,
        done,
        project,
        date_from_ms,
        date_to_ms,
        limit,
    );
    let out: Vec<Value> = items
        .into_iter()
        .map(|it| {
            json!({
                "id": it.id,
                "conversation_id": it.conversation_id,
                "conversation_title": it.conversation_title,
                "date": format_date_iso(it.created_at_ms),
                "owner": it.owner,
                "task": it.task,
                "done": it.done,
                "projects": it.projects,
            })
        })
        .collect();
    Ok(json!({ "action_items": out }))
}

pub fn tool_list_projects(data_root: &Path) -> Result<Value, String> {
    let settings = load_settings(&data_root.join(SETTINGS_FILE));
    let conn = open_db_readonly(data_root)?;
    let has_project_col = conn
        .prepare("SELECT project_id FROM recordings LIMIT 0")
        .is_ok();
    let rules_json: Vec<Value> = settings
        .ai
        .project_rules
        .iter()
        .map(|r| {
            let count: i64 = if has_project_col {
                conn.query_row(
                    "SELECT COUNT(*) FROM recordings WHERE project_id = ?1",
                    params![&r.id],
                    |row| row.get(0),
                )
                .unwrap_or(0)
            } else {
                0
            };
            json!({
                "id": r.id,
                "name": r.name,
                "enabled": r.enabled,
                "match_keywords": r.match_keywords,
                "recordings_count": count,
            })
        })
        .collect();
    let entities_json: Vec<Value> = graph::list_top_entities(&conn, 40)
        .into_iter()
        .map(|(kind, name, count)| {
            json!({
                "kind": kind,
                "name": name,
                "recordings_count": count,
            })
        })
        .collect();
    Ok(json!({
        "project_rules": rules_json,
        "entities": entities_json,
    }))
}

pub fn tool_get_screenshots(data_root: &Path, args: &Value) -> Result<Value, String> {
    let conv_id = validate_conv_id(
        args.get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )?;
    let conn = open_db_readonly(data_root)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, timestamp_ms, app_name, window_title, ocr_text, caption, status, has_redaction, relative_path
             FROM screenshots
             WHERE conversation_id = ?1 AND status != 'dismissed'
             ORDER BY timestamp_ms ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![&conv_id], |r| {
            let has_redaction = r.get::<_, i64>(7)? != 0;
            let rel_path: String = r.get(8)?;
            // Never leak raw image paths when a screenshot has redactions applied.
            let safe_path = if has_redaction {
                Value::Null
            } else {
                let candidate = data_root
                    .join(RECORDINGS_DIR)
                    .join(&conv_id)
                    .join(&rel_path);
                if candidate.is_file() {
                    Value::String(candidate.display().to_string())
                } else {
                    Value::Null
                }
            };
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "timestamp_ms": r.get::<_, i64>(1)?,
                "app_name": r.get::<_, Option<String>>(2)?,
                "window_title": r.get::<_, Option<String>>(3)?,
                "ocr_text": r.get::<_, Option<String>>(4)?,
                "caption": r.get::<_, Option<String>>(5)?,
                "status": r.get::<_, String>(6)?,
                "has_redaction": has_redaction,
                "image_path": safe_path,
            }))
        })
        .map_err(|e| e.to_string())?;
    let screenshots: Vec<Value> = rows.filter_map(Result::ok).collect();
    Ok(json!({
        "conversation_id": conv_id,
        "screenshots": screenshots,
    }))
}

fn validate_conv_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = voxi_domain::ConversationId::parse(trimmed)
        .map_err(|_| "Invalid conversation_id".to_owned())?;
    Ok(parsed.to_string())
}

pub fn tool_get_recording(data_root: &Path, args: &Value) -> Result<Value, String> {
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

    let (title, created_at_ms, duration_ms, project_id, user_notes_db) =
        open_db_readonly(data_root)
            .ok()
            .and_then(|conn| {
                let has_extra = conn
                    .prepare("SELECT project_id, user_notes FROM recordings LIMIT 0")
                    .is_ok();
                if has_extra {
                    conn.query_row(
                        "SELECT title, created_at_ms, duration_ms, project_id, user_notes FROM recordings WHERE id = ?1",
                        params![&conv_id],
                        |r| {
                            Ok((
                                r.get::<_, Option<String>>(0)?
                                    .unwrap_or_else(|| "Recording".to_owned()),
                                r.get::<_, i64>(1)?,
                                r.get::<_, i64>(2)?,
                                r.get::<_, Option<String>>(3)?,
                                r.get::<_, Option<String>>(4)?,
                            ))
                        },
                    )
                    .ok()
                } else {
                    conn.query_row(
                        "SELECT title, created_at_ms, duration_ms FROM recordings WHERE id = ?1",
                        params![&conv_id],
                        |r| {
                            Ok((
                                r.get::<_, Option<String>>(0)?
                                    .unwrap_or_else(|| "Recording".to_owned()),
                                r.get::<_, i64>(1)?,
                                r.get::<_, i64>(2)?,
                                None,
                                None,
                            ))
                        },
                    )
                    .ok()
                }
            })
            .unwrap_or_else(|| ("Recording".to_owned(), 0, 0, None, None));

    let user_notes = user_notes_db
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fs::read_to_string(rec_dir.join("memo.md")).ok())
        .unwrap_or_default();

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
        load_turns_from_dir(&data_root.join(RECORDINGS_DIR), &conv_id)
            .into_iter()
            .map(|turn| {
                json!({
                    "start_ms": turn.start_ms,
                    "speaker": turn.speaker,
                    "text": turn.text,
                })
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    Ok(json!({
        "conversation_id": conv_id,
        "title": title,
        "date": format_date_iso(created_at_ms),
        "created_at_ms": created_at_ms,
        "duration_ms": duration_ms,
        "project_id": project_id,
        "user_notes": user_notes,
        "notes": notes,
        "legacy_analysis": legacy_analysis,
        "transcript": transcript,
    }))
}

pub fn tool_export_notes(data_root: &Path, args: &Value) -> Result<Value, String> {
    let conv_id = validate_conv_id(
        args.get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )?;
    let rec_dir = data_root.join(RECORDINGS_DIR).join(&conv_id);
    if !rec_dir.is_dir() {
        return Err(format!("Recording directory not found for {conv_id}"));
    }

    let settings = load_settings(&data_root.join(SETTINGS_FILE));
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

    let turns = load_turns_from_dir(&data_root.join(RECORDINGS_DIR), &conv_id);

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
    let validated_target = validate_mcp_export_dir(&target_dir)?;

    let notes = fs::read(rec_dir.join(NOTES_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisNotesV1>(&b).ok())
        .map(|doc| doc.items)
        .unwrap_or_default();
    let legacy_analysis = fs::read(rec_dir.join(ANALYSIS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<AnalysisV1>(&b).ok());

    let legacy_md = legacy_analysis
        .as_ref()
        .map(|a| ai::render_analysis_markdown(a, &settings.ui_language));
    let exported_path = write_notes_export_dir(
        &validated_target,
        &conv_id,
        &title,
        created_ms,
        &notes,
        legacy_md.as_deref(),
    )?;

    Ok(json!({
        "ok": true,
        "exported_dir": exported_path,
        "files_count": if !notes.is_empty() { notes.len() } else { 1 },
    }))
}

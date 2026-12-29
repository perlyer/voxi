use super::{tools::validate_mcp_export_dir, *};
use crate::{ai, settings_store::AppSettings};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{fs, path::PathBuf};
use tempfile::TempDir;
use voxi_domain::AnalysisNotesV1;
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
    let export_folder = tmp.path().join("acme").join("meetings");
    let export_folder_str = export_folder.display().to_string();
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
                            "export_folder": export_folder_str,
                            "auto_export": true
                        },
                        {
                            "action": "set_general",
                            "audio_feedback_enabled": false
                        }
                    ]
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(applied["result"]["isError"], false);

    let saved = crate::settings_store::load_settings(&tmp.path().join(SETTINGS_FILE));
    assert_eq!(saved.ai.api_key, "sk-super-secret");
    assert!(!saved.audio_feedback_enabled);
    assert_eq!(saved.ai.project_rules.len(), 1);
    assert_eq!(saved.ai.project_rules[0].name, "Acme");
    assert_eq!(
        saved.ai.project_rules[0].export_folder.as_deref(),
        Some(export_folder_str.as_str())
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

#[test]
fn mcp_enforces_guardrails_and_searches_beyond_500_recordings() {
    let tmp = TempDir::new().unwrap();

    // Reject destructive retention_days < 7 and sensitive export folders.
    let bad_retention = handle_jsonrpc_message(
        tmp.path(),
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "voxi_apply_config_actions",
                "arguments": {
                    "actions": [{ "action": "set_general", "retention_days": 1 }]
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(bad_retention["result"]["isError"], true);

    assert!(validate_mcp_export_dir("/").is_err());
    assert!(validate_mcp_export_dir("/etc/voxi").is_err());
    assert!(validate_mcp_export_dir("/Users/alice/.ssh/notes").is_err());
    assert!(validate_mcp_export_dir("/tmp/a/../b").is_err());
    assert!(validate_mcp_export_dir("relative/dir").is_err());

    // Search finds a matching older recording beyond row 500 in SQLite.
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
    let needle_id = ConversationId::new().to_string();
    conn.execute(
        "INSERT INTO recordings VALUES (?1, 'Needle Project 550', 100, 1000, 'ready', 10, NULL)",
        params![&needle_id],
    )
    .unwrap();
    for i in 1..=520_i64 {
        conn.execute(
            "INSERT INTO recordings VALUES (?1, ?2, ?3, 1000, 'ready', 10, NULL)",
            params![format!("rec-{i:04}"), format!("Filler {i}"), 1_000 + i],
        )
        .unwrap();
    }
    drop(conn);

    let found = handle_jsonrpc_message(
        tmp.path(),
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "voxi_list_recordings",
                "arguments": { "query": "needle", "limit": 5 }
            }
        }),
    )
    .unwrap();
    assert_eq!(found["result"]["isError"], false);
    let payload: Value =
        serde_json::from_str(found["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let recs = payload["recordings"].as_array().unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0]["conversation_id"], needle_id);
}

#[test]
fn new_mcp_tools_search_timeline_actions_projects_and_redact_screenshots() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("voxi.db");
    let rec_root = tmp.path().join("recordings");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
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
    crate::graph::init_graph_schema(&conn).unwrap();

    let conv = ConversationId::new().to_string();
    conn.execute(
        "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, project_id, user_notes)
         VALUES (?1, 'Client Q4 Sync', 1765000000000, 180000, 'ready', 4096, 'client-q4', 'Confirm SLA terms')",
        params![&conv],
    )
    .unwrap();
    crate::graph::index_conversation_transcript(
        &conn,
        &conv,
        "Client Q4 Sync",
        &[voxi_domain::TranscriptTurn {
            start_ms: 42_000,
            end_ms: 46_000,
            speaker: "You".to_owned(),
            track: voxi_domain::TrackRole::Microphone,
            text: "We agreed to deliver phase two billing module".to_owned(),
        }],
    )
    .unwrap();
    crate::graph::sync_memo_fts(&conn, &conv, "Confirm SLA terms").unwrap();
    conn.execute(
        "INSERT INTO action_items (conversation_id, item_index, owner, task, done, updated_at_ms)
         VALUES (?1, 0, 'Tim', 'Send updated spec', 0, 1765000000000)",
        params![&conv],
    )
    .unwrap();
    let shots_dir = rec_root.join(&conv).join("screenshots");
    fs::create_dir_all(&shots_dir).unwrap();
    fs::write(shots_dir.join("raw_secret.jpg"), b"secret").unwrap();
    conn.execute(
        "INSERT INTO screenshots (id, conversation_id, timestamp_ms, end_timestamp_ms, relative_path, width, height, window_title, trigger, status, score_bps, pinned, ocr_text, annotations_json, has_redaction)
         VALUES ('s1', ?1, 30000, 35000, 'screenshots/raw_secret.jpg', 100, 100, 'Invoice App', 'manual', 'promoted', 1000, 1, 'SECRET_TOKEN_CHECK', '{\"schema_version\":1,\"items\":[]}', 1)",
        params![&conv],
    )
    .unwrap();
    drop(conn);

    // voxi_search
    let search = handle_jsonrpc_message(
        tmp.path(),
        &json!({ "jsonrpc": "2.0", "id": 20, "method": "tools/call", "params": { "name": "voxi_search", "arguments": { "query": "billing" } } }),
    ).unwrap();
    assert_eq!(search["result"]["isError"], false);
    let sp: Value =
        serde_json::from_str(search["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(sp["results"].as_array().unwrap().len(), 1);

    // voxi_get_timeline
    let tl = handle_jsonrpc_message(
        tmp.path(),
        &json!({ "jsonrpc": "2.0", "id": 21, "method": "tools/call", "params": { "name": "voxi_get_timeline", "arguments": { "project": "client-q4" } } }),
    ).unwrap();
    assert_eq!(tl["result"]["isError"], false);
    let tp: Value =
        serde_json::from_str(tl["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(tp["timeline"].as_array().unwrap().len(), 1);

    // voxi_list_action_items
    let ai_res = handle_jsonrpc_message(
        tmp.path(),
        &json!({ "jsonrpc": "2.0", "id": 22, "method": "tools/call", "params": { "name": "voxi_list_action_items", "arguments": { "owner": "Tim", "done": false } } }),
    ).unwrap();
    assert_eq!(ai_res["result"]["isError"], false);
    let ap: Value =
        serde_json::from_str(ai_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ap["action_items"].as_array().unwrap().len(), 1);

    // voxi_list_projects
    let proj_res = handle_jsonrpc_message(
        tmp.path(),
        &json!({ "jsonrpc": "2.0", "id": 23, "method": "tools/call", "params": { "name": "voxi_list_projects", "arguments": {} } }),
    ).unwrap();
    assert_eq!(proj_res["result"]["isError"], false);

    // voxi_get_screenshots must NOT expose image_path when has_redaction == 1.
    let shot_res = handle_jsonrpc_message(
        tmp.path(),
        &json!({ "jsonrpc": "2.0", "id": 24, "method": "tools/call", "params": { "name": "voxi_get_screenshots", "arguments": { "conversation_id": conv } } }),
    ).unwrap();
    assert_eq!(shot_res["result"]["isError"], false);
    let shp: Value =
        serde_json::from_str(shot_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(shp["screenshots"][0]["image_path"].is_null());
}

#[test]
fn get_settings_redacts_ai_keys_ics_tokens_and_webhook_auth() {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = crate::settings_store::AppSettings::default();
    settings.ai.api_key = "sk-top-secret".to_owned();
    settings.ai.profiles.insert(
        "cloud".to_owned(),
        crate::ai_types::AiProviderProfile {
            base_url: "https://api.example.com/v1".to_owned(),
            model: "gpt-test".to_owned(),
            api_key: "sk-profile-secret".to_owned(),
            cached_models: Vec::new(),
            verified: true,
        },
    );
    settings.calendar.ics_sources.push(crate::settings_store::CalendarIcsSource {
        id: "ics-1".to_owned(),
        name: "Private".to_owned(),
        url_or_path: "https://user:pass@cal.example.com/private/supersecrettoken123456/basic.ics?token=abc999".to_owned(),
        enabled: true,
    });
    settings
        .webhooks
        .push(crate::settings_store::WebhookConfig {
            id: "wh-1".to_owned(),
            name: "Hook".to_owned(),
            url: "https://hooks.slack.com/services/T000/B000/supersecretwebhooktoken".to_owned(),
            enabled: true,
            trigger: crate::settings_store::WebhookTrigger::Both,
            project_filter: None,
            auth_header: Some("Bearer wh-super-secret".to_owned()),
        });
    settings.diarization.api_key = Some("diar-secret-key-999".to_owned());
    settings.diarization.endpoint_url =
        Some("https://diaruser:diarpass@diar.example.com/v1/diarize?token=diar_tok".to_owned());
    crate::settings_store::save_settings_atomic(tmp.path(), &settings).unwrap();

    let resp = handle_jsonrpc_message(
        tmp.path(),
        &json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "tools/call",
            "params": { "name": "voxi_get_settings", "arguments": {} }
        }),
    )
    .unwrap();
    assert_eq!(resp["result"]["isError"], false);
    let raw_text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!raw_text.contains("sk-top-secret"));
    assert!(!raw_text.contains("sk-profile-secret"));
    assert!(!raw_text.contains("supersecrettoken123456"));
    assert!(!raw_text.contains("abc999"));
    assert!(!raw_text.contains("user:pass"));
    assert!(!raw_text.contains("wh-super-secret"));
    assert!(!raw_text.contains("supersecretwebhooktoken"));
    assert!(!raw_text.contains("diar-secret-key-999"));
    assert!(!raw_text.contains("diaruser:diarpass"));
    assert!(!raw_text.contains("diar_tok"));
    let parsed: Value = serde_json::from_str(raw_text).unwrap();
    assert_eq!(parsed["settings"]["ai"]["api_key"], "***REDACTED***");
    assert_eq!(
        parsed["settings"]["ai"]["profiles"]["cloud"]["api_key"],
        "***REDACTED***"
    );
    assert_eq!(
        parsed["settings"]["webhooks"][0]["auth_header"],
        "***REDACTED***"
    );
    assert_eq!(
        parsed["settings"]["diarization"]["api_key"],
        "***REDACTED***"
    );
}

#[test]
fn parse_ymd_ms_rejects_out_of_range_dates_and_malformed_mcp_date_filters_error() {
    assert!(tools::parse_ymd_ms("2026-02-28", false).is_some());
    assert!(tools::parse_ymd_ms("2026-02-29", false).is_none());
    assert!(tools::parse_ymd_ms("2024-02-29", false).is_some());
    assert!(tools::parse_ymd_ms("999999999999-01-01", false).is_none());
    assert!(tools::parse_ymd_ms("1969-12-31", false).is_none());

    let tmp = tempfile::tempdir().unwrap();
    let bad_resp = handle_jsonrpc_message(
        tmp.path(),
        &json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "voxi_search",
                "arguments": { "query": "hello", "date_from": "2026-02-31" }
            }
        }),
    )
    .unwrap();
    assert_eq!(bad_resp["result"]["isError"], true);
}

#[cfg(unix)]
#[test]
fn validate_mcp_export_dir_rejects_ancestor_symlink_and_private_etc() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let real_target = tmp.path().join("real_target");
    std::fs::create_dir_all(&real_target).unwrap();
    let link_parent = tmp.path().join("link_parent");
    symlink(&real_target, &link_parent).unwrap();
    let nested = link_parent.join("sub").join("notes");
    assert!(tools::validate_mcp_export_dir(&nested.to_string_lossy()).is_err());
    assert!(tools::validate_mcp_export_dir("/private/etc/voxi").is_err());
}

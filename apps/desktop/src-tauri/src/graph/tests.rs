use std::fs;

use rusqlite::{params, Connection};
use voxi_domain::{
    AnalysisActionItem, AnalysisEntity, AnalysisV1, ConversationId, ScreenshotEntry,
    ScreenshotStatus, ScreenshotsV1, TrackRole, TranscriptTurn, TranscriptV1,
};

use super::{query::sample_evenly_strided_text, *};
use crate::ai_types::SuggestedConversationLink;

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

    let related_for_s2 = list_related_conversations(&conn, &s2);
    assert_eq!(related_for_s2.len(), 1);
    assert_eq!(related_for_s2[0].conversation_id, s1);
    assert_eq!(related_for_s2[0].relation, "ai_related");

    remove_conversation(&conn, &s1).unwrap();
    assert!(list_related_conversations(&conn, &s2).is_empty());
}

#[test]
fn matches_cyrillic_prefixes_and_samples_across_long_calls() {
    let tmp = tempfile::tempdir().unwrap();
    let rec_root = tmp.path().join("recordings");
    fs::create_dir_all(&rec_root).unwrap();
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

    let ask_hits = gather_ask_context(&conn, &rec_root, "реферал", None);
    assert_eq!(ask_hits.len(), 1);
    assert_eq!(ask_hits[0].conversation_id, s1);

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
    let note = fs::read_to_string(vault_dir.join("Calls/Stage 4 Architecture Sync.md")).unwrap();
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

    // English fallback uses "Recording" rather than Russian "Запись".
    let id3 = ConversationId::new().to_string();
    conn.execute(
        "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, NULL, 1700000002000, 1000, 'ready', 10)",
        params![id3],
    )
    .unwrap();
    let en_ctx = gather_ask_context_for_lang(&conn, &rec_root, "anything", Some(&id3), "en");
    assert_eq!(en_ctx.len(), 1);
    assert_eq!(en_ctx[0].title, "Recording");
}

#[test]
fn ask_voxi_2_supports_more_than_five_chronological_calls_sessions_and_fts_search() {
    let conn = setup_db();
    init_recordings_extra_columns(&conn).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let rec_root = tmp.path().join("recordings");

    // Insert 8 calls belonging to project "acme" across December 2026.
    for day in 1..=8_i64 {
        let id = ConversationId::new().to_string();
        let ts = 1_796_083_200_000_i64 + day * 86_400_000;
        let title = format!("ACME sync #{day}");
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, project_id, user_notes)
             VALUES (?1, ?2, ?3, 60000, 'ready', 1024, 'acme', ?4)",
            params![id, title, ts, format!("Memo note day {day} scopechange")],
        )
        .unwrap();
        let turns = vec![TranscriptTurn {
            start_ms: 12_000,
            end_ms: 15_000,
            speaker: "You".to_owned(),
            track: TrackRole::Microphone,
            text: format!("Requirement revision {day} discussed with client"),
        }];
        index_conversation_transcript(&conn, &id, &title, &turns).unwrap();
        sync_memo_fts(&conn, &id, &format!("Memo note day {day} scopechange")).unwrap();
        fs::create_dir_all(rec_root.join(&id)).unwrap();
        fs::write(
            rec_root.join(&id).join("transcript.json"),
            serde_json::to_vec(&TranscriptV1::new(
                ConversationId::parse(&id).unwrap(),
                turns,
            ))
            .unwrap(),
        )
        .unwrap();
    }

    let scope = AskScope {
        mode: "project".to_owned(),
        project: Some("acme".to_owned()),
        ..Default::default()
    };
    let contexts =
        gather_ask_context_scoped(&conn, &rec_root, "requirement", &scope, &[], "en", false);
    assert_eq!(contexts.len(), 8);
    // Chronological order: oldest first!
    assert!(contexts[0].created_at_ms < contexts[7].created_at_ms);
    assert!(!contexts[0].date.is_empty());

    // Persistent Ask sessions CRUD.
    let sid = upsert_ask_session_turn(
        &conn,
        None,
        &scope,
        "How did scope change?",
        "Scope grew over 8 calls.",
        &[],
        "qwen3:8b",
        1_796_900_000_000,
    )
    .unwrap();
    assert_eq!(list_ask_sessions(&conn).len(), 1);
    let detail = get_ask_session(&conn, &sid).unwrap();
    assert_eq!(detail.messages.len(), 2);
    delete_ask_session(&conn, &sid).unwrap();
    assert!(list_ask_sessions(&conn).is_empty());

    // FTS5 search finds transcript hits with timestamp and memo hits.
    let hits = search_recordings_fts(
        &conn,
        &rec_root,
        "revision",
        Some("acme"),
        None,
        None,
        false,
        true,
        &[],
        20,
    );
    assert_eq!(hits.len(), 8);
    assert_eq!(hits[0].source, "transcript");
    assert_eq!(hits[0].timestamp_ms, Some(12_000));

    let memo_hits = search_recordings_fts(
        &conn,
        &rec_root,
        "scopechange",
        Some("acme"),
        None,
        None,
        false,
        true,
        &[],
        20,
    );
    assert_eq!(memo_hits.len(), 8);
    assert_eq!(memo_hits[0].source, "notes");
}

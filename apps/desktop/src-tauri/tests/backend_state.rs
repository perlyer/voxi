use std::{fs, sync::Arc};

use voxi_desktop::{
    ai::{AiProvider, AiSettings},
    state::{AppBackend, AppSettings, DesktopStage, NullEmitter, TranscriptionMode},
};
use voxi_whisper::{AsrEngine, ModelId};

#[test]
fn opens_zero_config_and_persists_settings_and_redacted_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    let initial = backend.snapshot();
    assert_eq!(initial.stage, DesktopStage::Ready);
    assert!(initial.recordings.is_empty());
    assert_eq!(initial.settings.ai.provider, AiProvider::Disabled);
    assert!(initial.analysis.is_none());

    let updated = backend
        .update_settings(AppSettings {
            asr_engine: AsrEngine::GigaAm,
            model_id: ModelId::GigaAmV3E2eRnnt,
            language: "ru".to_owned(),
            transcription_mode: TranscriptionMode::PostCall,
            custom_vocabulary: vec!["Kubernetes".to_owned(), "Tauri".to_owned()],
            custom_sherpa_path: Some("/usr/local/bin/sherpa-onnx-offline".to_owned()),
            ai: AiSettings {
                provider: AiProvider::Cloud,
                base_url: "https://api.openai.com/v1".to_owned(),
                model: "gpt-4o-mini".to_owned(),
                api_key: "sk-test-secret-do-not-leak".to_owned(),
                auto_analyze: true,
                ..AiSettings::default()
            },
            ..AppSettings::default()
        })
        .unwrap();
    assert_eq!(updated.settings.asr_engine, AsrEngine::GigaAm);
    assert_eq!(updated.settings.model_id, ModelId::GigaAmV3E2eRnnt);
    assert_eq!(
        updated.settings.transcription_mode,
        TranscriptionMode::PostCall
    );
    assert_eq!(updated.settings.ai.provider, AiProvider::Cloud);

    // Reopen from disk and confirm settings persisted.
    let reopened = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let view = reopened.snapshot();
    assert_eq!(view.settings.asr_engine, AsrEngine::GigaAm);
    assert_eq!(view.settings.model_id, ModelId::GigaAmV3E2eRnnt);
    assert_eq!(view.settings.custom_vocabulary, vec!["Kubernetes", "Tauri"]);
    assert_eq!(view.settings.ai.model, "gpt-4o-mini");
    assert!(view.settings.ai.auto_analyze);

    let g = reopened.knowledge_graph(None, None);
    assert!(g.conversations.is_empty());
    assert!(g.entities.is_empty());

    // Storage listing & selective deletion.
    let model_file = dir
        .path()
        .join("whisper")
        .join("models")
        .join("ggml-small.bin");
    fs::create_dir_all(model_file.parent().unwrap()).unwrap();
    fs::write(&model_file, b"dummy-model-bytes").unwrap();
    let storage = reopened.list_storage_items();
    assert!(storage.iter().any(|item| item.id == "model:small"));

    assert!(reopened
        .delete_storage_items(vec!["unknown:thing".to_owned()])
        .is_err());

    reopened
        .delete_storage_items(vec!["model:small".to_owned()])
        .unwrap();
    assert!(!model_file.exists());
    assert!(!reopened
        .list_storage_items()
        .iter()
        .any(|item| item.id == "model:small"));

    // Diagnostics never leak actual user home directory or AI API key.
    let diag = reopened.diagnostics_report();
    assert!(!diag.contains("sk-test-secret-do-not-leak"));
    assert!(diag.contains("\"ai_configured\": true"));
    assert!(diag.contains("\"asr_engine\": \"giga_am\""));
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            assert!(!diag.contains(&home));
        }
    }
}

#[test]
fn recovers_interrupted_spool_without_manifest_and_cleans_visual_spool() {
    use voxi_domain::{ConversationId, TimestampNs, TrackRole};
    use voxi_storage::{CanonicalPcmBuffer, SegmentBoundary, SpoolStore};

    let dir = tempfile::tempdir().unwrap();
    let spool_root = dir.path().join("spool");
    let conv_id = ConversationId::new();
    let id_str = conv_id.to_string();

    {
        let mut store = SpoolStore::begin(&spool_root, conv_id, 48_000).unwrap();
        store
            .append_pcm(
                TrackRole::Microphone,
                CanonicalPcmBuffer {
                    samples: vec![100_i16; 4_800],
                    sample_rate_hz: 48_000,
                    channels: 1,
                },
            )
            .unwrap();
        store
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: vec![-50_i16; 4_800 * 2],
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        let boundary = SegmentBoundary {
            start: TimestampNs(0),
            end: TimestampNs(100_000_000),
        };
        store.rotate(TrackRole::Microphone, boundary).unwrap();
        store.rotate(TrackRole::System, boundary).unwrap();
        // Simulated crash: drop store without calling stop_and_seal (no manifest.json).
    }

    let conv_spool = spool_root.join(&id_str);
    assert!(!conv_spool.join("manifest.json").exists());
    // Leave an uncommitted `.part` leftover and orphaned `spool-visual/<id>/` directory.
    fs::write(conv_spool.join("microphone_1.part"), b"partial-tail").unwrap();
    let orphan_visual = dir.path().join("spool-visual").join(&id_str);
    fs::create_dir_all(&orphan_visual).unwrap();
    fs::write(orphan_visual.join("frame.jpg"), b"orphan").unwrap();

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let view = backend.snapshot();

    let rec = view
        .recordings
        .iter()
        .find(|r| r.conversation_id == id_str)
        .expect("recovered recording should appear in SQLite");
    assert_eq!(rec.status, "recorded");
    assert!(rec.duration_ms > 0);

    let rec_dir = dir.path().join("recordings").join(&id_str);
    assert!(rec_dir.join("microphone.flac").is_file());
    assert!(rec_dir.join("system.flac").is_file());
    assert!(!conv_spool.exists());
    assert!(!orphan_visual.exists());
}

#[test]
fn diagnostics_report_strips_legacy_ai_log_preview_fields() {
    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    fs::write(
        dir.path().join("ai.log"),
        "[1700000000] [template:summary] parse_failed model=gpt-4o raw_len=42 preview=\"TOP_SECRET_CONTRACT_VALUE\"\n",
    )
    .unwrap();

    let diag = backend.diagnostics_report();
    assert!(!diag.contains("TOP_SECRET_CONTRACT_VALUE"));
    assert!(diag.contains("[redacted]"));
}

#[test]
fn redaction_clears_stale_ocr_text_and_updates_fts() {
    use voxi_domain::{
        AnnotationItem, AnnotationsV1, ConversationId, RedactStyle, ScreenshotEntry,
        ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger, ScreenshotsV1,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    let mut settings = backend.snapshot().settings;
    settings.screen_capture.ocr_enabled = false;
    backend.update_settings(settings).unwrap();

    let conv_id = ConversationId::new();
    let id_str = conv_id.to_string();
    let rec_dir = dir.path().join("recordings").join(&id_str);
    fs::create_dir_all(rec_dir.join("screenshots")).unwrap();

    let rgba = vec![180u8; 64 * 64 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 64, 64, 82).unwrap();
    fs::write(rec_dir.join("screenshots/s_1000.jpg"), &jpg).unwrap();

    let doc = ScreenshotsV1::new(
        conv_id,
        vec![ScreenshotEntry {
            id: "s_1000".to_owned(),
            timestamp_ms: 1_000,
            end_timestamp_ms: 3_000,
            intervals: vec![ScreenshotInterval {
                start_ms: 1_000,
                end_ms: 3_000,
            }],
            relative_path: "screenshots/s_1000.jpg".to_owned(),
            filmstrip_path: None,
            width: 64,
            height: 64,
            app_name: Some("Browser".to_owned()),
            window_title: Some("Secrets".to_owned()),
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 9_000,
            pinned: true,
            caption: None,
            ocr_text: Some("API_KEY_TOP_SECRET_999".to_owned()),
            linked_turn_index: None,
            annotations: AnnotationsV1::default(),
        }],
    );
    fs::write(
        rec_dir.join("screenshots.json"),
        serde_json::to_string_pretty(&doc).unwrap(),
    )
    .unwrap();

    {
        let conn = rusqlite::Connection::open(dir.path().join("voxi.db")).unwrap();
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, 'OCR Redact', 1700000000000, 10000, 'ready', 100)",
            rusqlite::params![&id_str],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO screenshots_fts (conversation_id, screenshot_id, window_title, ocr_text, caption)
             VALUES (?1, 's_1000', 'Secrets', 'API_KEY_TOP_SECRET_999', '')",
            rusqlite::params![&id_str],
        )
        .unwrap();
    }

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    backend.select_recording(id_str.clone()).unwrap();

    let redaction = AnnotationsV1 {
        schema_version: 1,
        items: vec![AnnotationItem::Redact {
            id: "r1".to_owned(),
            x: 0.0,
            y: 0.0,
            w: 0.5,
            h: 0.5,
            style: RedactStyle::Solid,
        }],
    };
    let state = backend
        .update_screenshot_annotations(id_str.clone(), "s_1000".to_owned(), redaction, None)
        .unwrap();
    assert_eq!(state.screenshots[0].ocr_text, None);

    let saved: ScreenshotsV1 =
        serde_json::from_slice(&fs::read(rec_dir.join("screenshots.json")).unwrap()).unwrap();
    assert_eq!(saved.items[0].ocr_text, None);

    let conn = rusqlite::Connection::open(dir.path().join("voxi.db")).unwrap();
    let fts_hits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM screenshots_fts WHERE screenshots_fts MATCH 'API_KEY_TOP_SECRET_999'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(fts_hits, 0);
}

#[cfg(unix)]
#[test]
fn rejects_leaf_symlink_inside_recording_screenshots() {
    use std::os::unix::fs::symlink;
    use voxi_domain::{
        AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
        ScreenshotTrigger, ScreenshotsV1,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside_secret.jpg");
    let rgba = vec![120u8; 32 * 32 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 32, 32, 82).unwrap();
    fs::write(&outside, &jpg).unwrap();

    let conv_id = ConversationId::new();
    let id_str = conv_id.to_string();
    let rec_dir = dir.path().join("recordings").join(&id_str);
    fs::create_dir_all(rec_dir.join("screenshots")).unwrap();
    symlink(&outside, rec_dir.join("screenshots/s_sym.jpg")).unwrap();

    let doc = ScreenshotsV1::new(
        conv_id,
        vec![ScreenshotEntry {
            id: "s_sym".to_owned(),
            timestamp_ms: 500,
            end_timestamp_ms: 1_000,
            intervals: vec![ScreenshotInterval {
                start_ms: 500,
                end_ms: 1_000,
            }],
            relative_path: "screenshots/s_sym.jpg".to_owned(),
            filmstrip_path: None,
            width: 32,
            height: 32,
            app_name: None,
            window_title: None,
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 8_000,
            pinned: true,
            caption: None,
            ocr_text: None,
            linked_turn_index: None,
            annotations: AnnotationsV1::default(),
        }],
    );
    fs::write(
        rec_dir.join("screenshots.json"),
        serde_json::to_string_pretty(&doc).unwrap(),
    )
    .unwrap();

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    assert!(backend.flattened_screenshot_rgba(&id_str, "s_sym").is_err());
    backend
        .delete_screenshot(id_str.clone(), "s_sym".to_owned())
        .unwrap();
    assert!(
        outside.is_file(),
        "deleting symlinked screenshot entry must never delete outside target file"
    );
}

#[test]
fn recovers_crashed_visual_spool_frames_into_screenshots() {
    use voxi_domain::{
        AnnotationsV1, ConversationId, ScreenshotInterval, ScreenshotTrigger, TimestampNs,
        TrackRole,
    };
    use voxi_screen_capture::session::{encode_rgba_to_jpeg, SpoolVisualFrame};
    use voxi_storage::{CanonicalPcmBuffer, SegmentBoundary, SpoolStore};

    let dir = tempfile::tempdir().unwrap();
    let spool_root = dir.path().join("spool");
    let conv_id = ConversationId::new();
    let id_str = conv_id.to_string();

    {
        let mut store = SpoolStore::begin(&spool_root, conv_id, 48_000).unwrap();
        store
            .append_pcm(
                TrackRole::Microphone,
                CanonicalPcmBuffer {
                    samples: vec![90_i16; 4_800],
                    sample_rate_hz: 48_000,
                    channels: 1,
                },
            )
            .unwrap();
        store
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: vec![-40_i16; 4_800 * 2],
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        let boundary = SegmentBoundary {
            start: TimestampNs(0),
            end: TimestampNs(100_000_000),
        };
        store.rotate(TrackRole::Microphone, boundary).unwrap();
        store.rotate(TrackRole::System, boundary).unwrap();
    }

    let visual_spool = dir.path().join("spool-visual").join(&id_str);
    fs::create_dir_all(visual_spool.join("frames")).unwrap();
    let rgba = vec![90u8; 48 * 32 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 48, 32, 82).unwrap();
    fs::write(visual_spool.join("frames/s_1500.jpg"), &jpg).unwrap();

    let frame = SpoolVisualFrame {
        id: "s_1500".to_owned(),
        timestamp_ms: 1_500,
        end_timestamp_ms: 4_000,
        intervals: vec![ScreenshotInterval {
            start_ms: 1_500,
            end_ms: 4_000,
        }],
        file_name: "s_1500.jpg".to_owned(),
        width: 48,
        height: 32,
        dhash64: 0x1234_5678,
        dirty_ratio: 0.4,
        app_name: Some("Keynote".to_owned()),
        window_title: Some("Roadmap".to_owned()),
        trigger: ScreenshotTrigger::Manual,
        pinned: true,
        caption: Some("Important slide".to_owned()),
        annotations: AnnotationsV1::default(),
    };
    let mut event_val = serde_json::to_value(&frame).unwrap();
    event_val
        .as_object_mut()
        .unwrap()
        .insert("kind".to_owned(), serde_json::json!("frame"));
    fs::write(
        visual_spool.join("events.jsonl"),
        format!("{}\n", serde_json::to_string(&event_val).unwrap()),
    )
    .unwrap();

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let view = backend.select_recording(id_str.clone()).unwrap();
    assert_eq!(view.screenshots.len(), 1);
    assert_eq!(view.screenshots[0].id, "s_1500");
    assert_eq!(
        view.screenshots[0].caption.as_deref(),
        Some("Important slide")
    );
    let rec_dir = dir.path().join("recordings").join(&id_str);
    assert!(rec_dir.join("screenshots/s_1500.jpg").is_file());
    assert!(rec_dir.join("screenshots.json").is_file());
    assert!(!visual_spool.exists());
}

#[test]
fn export_ai_notes_disambiguates_same_title_and_delete_preserves_shared_file() {
    use voxi_domain::{AnalysisNoteV1, AnalysisNotesV1, ConversationId};

    let dir = tempfile::tempdir().unwrap();
    let export_root = dir.path().join("exports");
    fs::create_dir_all(&export_root).unwrap();

    let _init = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let c1 = ConversationId::new();
    let c2 = ConversationId::new();
    let id1 = c1.to_string();
    let id2 = c2.to_string();

    {
        let conn = rusqlite::Connection::open(dir.path().join("voxi.db")).unwrap();
        for id in [&id1, &id2] {
            conn.execute(
                "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
                 VALUES (?1, 'Weekly Sync', 1700000000000, 60000, 'ready', 100)",
                rusqlite::params![id],
            )
            .unwrap();
        }
    }

    for (conv_id, id, body) in [
        (c1, &id1, "First call notes"),
        (c2, &id2, "Second call notes"),
    ] {
        let rec_dir = dir.path().join("recordings").join(id);
        fs::create_dir_all(rec_dir.join("notes")).unwrap();
        let mut items = vec![AnalysisNoteV1 {
            id: "note-1".to_owned(),
            template_id: Some("summary".to_owned()),
            title: "Summary".to_owned(),
            filename: "shared.md".to_owned(),
            model: "local".to_owned(),
            generated_at_ms: 1_700_000_000_000,
            prompt_used: String::new(),
            markdown: body.to_owned(),
        }];
        if conv_id == c1 {
            items.push(AnalysisNoteV1 {
                id: "note-2".to_owned(),
                template_id: None,
                title: "Summary Copy".to_owned(),
                filename: "shared.md".to_owned(),
                model: "local".to_owned(),
                generated_at_ms: 1_700_000_001_000,
                prompt_used: String::new(),
                markdown: "Sibling reference".to_owned(),
            });
        }
        fs::write(rec_dir.join("notes/shared.md"), body).unwrap();
        fs::write(
            rec_dir.join("notes.json"),
            serde_json::to_string_pretty(&AnalysisNotesV1::new(conv_id, items)).unwrap(),
        )
        .unwrap();
    }

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let out1 = backend
        .export_ai_notes(
            id1.clone(),
            Some(export_root.to_string_lossy().into_owned()),
        )
        .unwrap();
    let out2 = backend
        .export_ai_notes(
            id2.clone(),
            Some(export_root.to_string_lossy().into_owned()),
        )
        .unwrap();
    assert_ne!(
        out1, out2,
        "two distinct recordings with identical title/date must not clobber each other"
    );
    assert!(std::path::Path::new(&out1).join("shared.md").is_file());
    assert!(std::path::Path::new(&out2).join("shared.md").is_file());

    let shared_path = dir
        .path()
        .join("recordings")
        .join(&id1)
        .join("notes/shared.md");
    backend
        .delete_ai_note(id1.clone(), "note-1".to_owned())
        .unwrap();
    assert!(
        shared_path.is_file(),
        "shared markdown file must remain while another note references it"
    );
    backend
        .delete_ai_note(id1.clone(), "note-2".to_owned())
        .unwrap();
    assert!(
        !shared_path.is_file(),
        "markdown file should be deleted once no remaining note references it"
    );
}

#[test]
fn switching_ui_language_migrates_untouched_default_templates_and_localizes_llama_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    let mut settings = backend.snapshot().settings;
    assert_eq!(settings.ui_language, "ru");
    settings.ui_language = "en".to_owned();
    let updated = backend.update_settings(settings).unwrap();

    assert_eq!(updated.settings.ui_language, "en");
    assert_eq!(updated.settings.ai.templates[0].name, "Meeting Summary");
    assert!(
        !updated.llama.catalog[0].summary.contains("Быстрая"),
        "llama catalog summary should be localized to English"
    );
}

#[test]
fn deleting_filmstrip_cache_reconciles_screenshots_json() {
    use voxi_domain::{
        AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
        ScreenshotTrigger, ScreenshotsV1,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    let dir = tempfile::tempdir().unwrap();
    let _init = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let conv_id = ConversationId::new();
    let id_str = conv_id.to_string();

    {
        let conn = rusqlite::Connection::open(dir.path().join("voxi.db")).unwrap();
        conn.execute(
            "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes)
             VALUES (?1, 'Filmstrip Sync', 1700000000000, 30000, 'ready', 100)",
            rusqlite::params![&id_str],
        )
        .unwrap();
    }

    let rec_dir = dir.path().join("recordings").join(&id_str);
    fs::create_dir_all(rec_dir.join("screenshots")).unwrap();
    fs::create_dir_all(rec_dir.join("filmstrip")).unwrap();
    let rgba = vec![150u8; 32 * 32 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 32, 32, 82).unwrap();
    fs::write(rec_dir.join("screenshots/s_prom.jpg"), &jpg).unwrap();
    fs::write(rec_dir.join("filmstrip/s_prom.jpg"), &jpg).unwrap();
    fs::write(rec_dir.join("filmstrip/s_film.jpg"), &jpg).unwrap();

    let doc = ScreenshotsV1::new(
        conv_id,
        vec![
            ScreenshotEntry {
                id: "s_prom".to_owned(),
                timestamp_ms: 1_000,
                end_timestamp_ms: 2_000,
                intervals: vec![ScreenshotInterval {
                    start_ms: 1_000,
                    end_ms: 2_000,
                }],
                relative_path: "screenshots/s_prom.jpg".to_owned(),
                filmstrip_path: Some("filmstrip/s_prom.jpg".to_owned()),
                width: 32,
                height: 32,
                app_name: None,
                window_title: None,
                trigger: ScreenshotTrigger::Manual,
                status: ScreenshotStatus::Promoted,
                score_bps: 9_000,
                pinned: true,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
            ScreenshotEntry {
                id: "s_film".to_owned(),
                timestamp_ms: 3_000,
                end_timestamp_ms: 4_000,
                intervals: vec![ScreenshotInterval {
                    start_ms: 3_000,
                    end_ms: 4_000,
                }],
                relative_path: "filmstrip/s_film.jpg".to_owned(),
                filmstrip_path: Some("filmstrip/s_film.jpg".to_owned()),
                width: 32,
                height: 32,
                app_name: None,
                window_title: None,
                trigger: ScreenshotTrigger::Auto,
                status: ScreenshotStatus::Filmstrip,
                score_bps: 3_000,
                pinned: false,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
        ],
    );
    fs::write(
        rec_dir.join("screenshots.json"),
        serde_json::to_string_pretty(&doc).unwrap(),
    )
    .unwrap();

    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    backend.select_recording(id_str.clone()).unwrap();
    let view = backend
        .delete_storage_items(vec!["cache:filmstrip".to_owned()])
        .unwrap();

    assert!(!rec_dir.join("filmstrip").exists());
    assert_eq!(view.screenshots.len(), 1);
    assert_eq!(view.screenshots[0].id, "s_prom");
    assert_eq!(view.screenshots[0].filmstrip_path, None);

    let saved: ScreenshotsV1 =
        serde_json::from_slice(&fs::read(rec_dir.join("screenshots.json")).unwrap()).unwrap();
    assert_eq!(saved.items.len(), 1);
    assert_eq!(saved.items[0].id, "s_prom");
    assert_eq!(saved.items[0].filmstrip_path, None);
}

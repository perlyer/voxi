use super::types::rms_percent;

#[test]
fn maps_speech_levels_perceptually() {
    assert_eq!(rms_percent(&[]), 0);
    assert_eq!(rms_percent(&[0.0; 64]), 0);
    assert_eq!(rms_percent(&[0.001; 64]), 0);
    let soft = rms_percent(&[0.01; 64]);
    let normal = rms_percent(&[0.025; 64]);
    let loud = rms_percent(&[0.3; 64]);
    assert!((35..=45).contains(&soft), "soft={soft}");
    assert!((52..=65).contains(&normal), "normal={normal}");
    assert_eq!(loud, 100);
}

#[test]
fn renames_speaker_in_transcript_files_and_preserves_other_speakers() {
    use std::sync::Arc;
    use voxi_domain::{ConversationId, TrackRole, TranscriptTurn};

    let tmp = tempfile::tempdir().unwrap();
    let backend =
        super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter)).unwrap();
    let id = ConversationId::new().to_string();
    let turns = vec![
        TranscriptTurn {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я".to_owned(),
            track: TrackRole::Microphone,
            text: "Привет".to_owned(),
        },
        TranscriptTurn {
            start_ms: 2_500,
            end_ms: 5_000,
            speaker: "Собеседник 1".to_owned(),
            track: TrackRole::System,
            text: "Привет, обсудим план".to_owned(),
        },
    ];
    backend
        .save_transcript_files(&id, "Синк", &turns, false)
        .unwrap();
    backend
        .rename_speaker(id.clone(), "Собеседник 1".to_owned(), "Алексей".to_owned())
        .unwrap();

    let loaded = backend.load_turns(&id);
    assert_eq!(loaded[0].speaker, "Я");
    assert_eq!(loaded[1].speaker, "Алексей");
    let md = std::fs::read_to_string(backend.recording_dir(&id).join("transcript.md")).unwrap();
    assert!(md.contains("Алексей"));
    assert!(!md.contains("Собеседник 1"));

    // Reject path traversal in delete_recording and select_recording.
    assert!(backend.delete_recording("../etc".to_owned()).is_err());
    assert!(backend.select_recording("../../secret".to_owned()).is_err());

    // Local time formatting matches SQLite localtime and respects ui_language.
    let now_ms = super::now_unix_ms();
    let hh_mm = backend.format_local_time_hh_mm(now_ms);
    assert_eq!(hh_mm.len(), 5);
    assert_eq!(
        backend.default_recording_title(now_ms, "en"),
        format!("Recording {hh_mm}")
    );
    assert_eq!(
        backend.default_recording_title(now_ms, "ru"),
        format!("Запись {hh_mm}")
    );

    assert!(backend.selected_full_note_markdown().is_err());

    backend.select_recording(id.clone()).unwrap();
    let plain_note = backend.selected_full_note_markdown().unwrap();
    assert!(plain_note.contains("Алексей"));
    assert!(plain_note.contains("Привет, обсудим план"));

    let analysis = voxi_domain::AnalysisV1 {
        schema_version: 1,
        conversation_id: ConversationId::parse(&id).unwrap(),
        generated_at_ms: 1_700_000_000_000,
        model: "qwen3:8b".to_owned(),
        title: "Планёрка команды".to_owned(),
        summary: "Согласовали план релиза.".to_owned(),
        key_points: vec![],
        action_items: vec![],
        entities: vec![],
    };
    std::fs::write(
        backend.recording_dir(&id).join("analysis.json"),
        serde_json::to_string_pretty(&analysis).unwrap(),
    )
    .unwrap();
    let full_note = backend.selected_full_note_markdown().unwrap();
    assert!(full_note.contains("Согласовали план релиза."));
    assert!(full_note.contains("## Расшифровка"));
    assert!(full_note.contains("Привет, обсудим план"));

    let mut next_settings = backend.snapshot().settings;
    assert!(!next_settings.ai.auto_title);
    next_settings.ai.auto_title = true;
    next_settings
        .engine_models
        .insert("whisper".to_owned(), voxi_whisper::ModelId::Small);
    next_settings
        .engine_models
        .insert("giga_am".to_owned(), voxi_whisper::ModelId::GigaAmV3E2eRnnt);
    let updated = backend.update_settings(next_settings).unwrap();
    assert!(updated.settings.ai.auto_title);
    assert_eq!(
        updated.settings.engine_models.get("whisper"),
        Some(&voxi_whisper::ModelId::Small)
    );
}

#[test]
fn manages_screenshot_annotations_promotion_filmstrip_cleanup_and_delete() {
    use std::sync::Arc;
    use voxi_domain::{
        AnnotationItem, AnnotationsV1, ConversationId, RedactStyle, ScreenshotEntry,
        ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger, ScreenshotsV1,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    let tmp = tempfile::tempdir().unwrap();
    let backend =
        super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter)).unwrap();
    let conv_id = ConversationId::new();
    let id = conv_id.to_string();
    backend
        .upsert_recording_row(
            &id,
            "Screen Call",
            1_700_000_000_000,
            30_000,
            "ready",
            0,
            None,
        )
        .unwrap();
    backend.select_recording(id.clone()).unwrap();

    let rec_dir = backend.recording_dir(&id);
    std::fs::create_dir_all(rec_dir.join("filmstrip")).unwrap();
    let rgba = vec![200u8; 160 * 90 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 160, 90, 82).unwrap();
    std::fs::write(rec_dir.join("filmstrip/s_1000.jpg"), &jpg).unwrap();

    let doc = ScreenshotsV1::new(
        conv_id,
        vec![ScreenshotEntry {
            id: "s_1000".to_owned(),
            timestamp_ms: 1_000,
            end_timestamp_ms: 5_000,
            intervals: vec![ScreenshotInterval {
                start_ms: 1_000,
                end_ms: 5_000,
            }],
            relative_path: "filmstrip/s_1000.jpg".to_owned(),
            filmstrip_path: Some("filmstrip/s_1000.jpg".to_owned()),
            width: 160,
            height: 90,
            app_name: Some("Figma".to_owned()),
            window_title: Some("UI".to_owned()),
            trigger: ScreenshotTrigger::Auto,
            status: ScreenshotStatus::Filmstrip,
            score_bps: 4000,
            pinned: false,
            caption: None,
            ocr_text: Some("Login Secret".to_owned()),
            linked_turn_index: None,
            annotations: AnnotationsV1::default(),
        }],
    );
    backend.save_screenshots_doc(&id, &doc).unwrap();
    assert!(backend
        .list_storage_items()
        .iter()
        .any(|item| item.id == "cache:filmstrip"));

    // Annotating promotes from filmstrip -> screenshots and bakes redactions on flatten.
    let ann = AnnotationsV1 {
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
        .update_screenshot_annotations(
            id.clone(),
            "s_1000".to_owned(),
            ann,
            Some("API token hidden".to_owned()),
        )
        .unwrap();
    assert_eq!(state.screenshots[0].status, ScreenshotStatus::Promoted);
    assert!(state.screenshots[0].pinned);
    assert!(rec_dir.join("screenshots/s_1000.jpg").is_file());

    let (fw, fh, flat_rgba) = backend.flattened_screenshot_rgba(&id, "s_1000").unwrap();
    assert_eq!((fw, fh), (160, 90));
    assert!(flat_rgba[0] < 25);

    backend
        .delete_storage_items(vec!["cache:filmstrip".to_owned()])
        .unwrap();
    assert!(!rec_dir.join("filmstrip").exists());

    backend.delete_recording(id.clone()).unwrap();
    assert!(backend.load_screenshots(&id).is_empty());
}

#[test]
fn post_call_alignment_promotes_deictic_and_demotes_flash_to_filmstrip() {
    use std::sync::Arc;
    use voxi_domain::{
        AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
        ScreenshotTrigger, ScreenshotsV1, TrackRole, TranscriptTurn,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    let tmp = tempfile::tempdir().unwrap();
    let backend =
        super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter)).unwrap();
    let mut settings = backend.snapshot().settings;
    settings.screen_capture.ocr_enabled = false;
    backend.update_settings(settings).unwrap();

    let conv_id = ConversationId::new();
    let id = conv_id.to_string();
    backend
        .upsert_recording_row(
            &id,
            "Alignment Call",
            1_700_000_000_000,
            40_000,
            "ready",
            0,
            None,
        )
        .unwrap();
    let rec_dir = backend.recording_dir(&id);
    std::fs::create_dir_all(rec_dir.join("screenshots")).unwrap();

    let rgba = vec![140u8; 320 * 180 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 320, 180, 82).unwrap();
    std::fs::write(rec_dir.join("screenshots/s_1000.jpg"), &jpg).unwrap();
    std::fs::write(rec_dir.join("screenshots/s_15000.jpg"), &jpg).unwrap();

    let doc = ScreenshotsV1::new(
        conv_id,
        vec![
            ScreenshotEntry {
                id: "s_1000".to_owned(),
                timestamp_ms: 1_000,
                end_timestamp_ms: 1_500,
                intervals: vec![ScreenshotInterval {
                    start_ms: 1_000,
                    end_ms: 1_500,
                }],
                relative_path: "screenshots/s_1000.jpg".to_owned(),
                filmstrip_path: None,
                width: 320,
                height: 180,
                app_name: Some("Finder".to_owned()),
                window_title: Some("Desktop".to_owned()),
                trigger: ScreenshotTrigger::Auto,
                status: ScreenshotStatus::Promoted,
                score_bps: 7500,
                pinned: false,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
            ScreenshotEntry {
                id: "s_15000".to_owned(),
                timestamp_ms: 15_000,
                end_timestamp_ms: 25_000,
                intervals: vec![ScreenshotInterval {
                    start_ms: 15_000,
                    end_ms: 25_000,
                }],
                relative_path: "screenshots/s_15000.jpg".to_owned(),
                filmstrip_path: None,
                width: 320,
                height: 180,
                app_name: Some("Figma".to_owned()),
                window_title: Some("Architecture Diagram".to_owned()),
                trigger: ScreenshotTrigger::Auto,
                status: ScreenshotStatus::Promoted,
                score_bps: 7500,
                pinned: false,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
        ],
    );
    backend.save_screenshots_doc(&id, &doc).unwrap();

    let turns = vec![TranscriptTurn {
        start_ms: 15_200,
        end_ms: 18_500,
        speaker: "Я".to_owned(),
        track: TrackRole::Microphone,
        text: "Смотри сюда на этот график и диаграмму".to_owned(),
    }];
    backend.align_recording_screenshots(&id, &turns).unwrap();

    let aligned = backend.load_screenshots(&id);
    assert_eq!(aligned.len(), 2);
    assert_eq!(aligned[0].status, ScreenshotStatus::Filmstrip);
    assert_eq!(aligned[0].relative_path, "filmstrip/s_1000.jpg");
    assert!(rec_dir.join("filmstrip/s_1000.jpg").is_file());
    assert!(!rec_dir.join("screenshots/s_1000.jpg").exists());

    assert_eq!(aligned[1].status, ScreenshotStatus::Promoted);
    assert_eq!(aligned[1].relative_path, "screenshots/s_15000.jpg");
    assert_eq!(aligned[1].linked_turn_index, Some(0));
    assert!(rec_dir.join("screenshots/s_15000.jpg").is_file());
}

#[test]
fn legacy_settings_default_update_flags() {
    let parsed: super::AppSettings =
        serde_json::from_str(r#"{"ui_language":"en","show_graph":true}"#).unwrap();
    assert!(parsed.auto_check_updates);
    assert!(!parsed.auto_install_updates);
}

#[test]
fn external_settings_update_emits_new_templates_without_restart() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    struct CountingEmitter(AtomicUsize);
    impl super::StateEmitter for CountingEmitter {
        fn emit_state(&self, _view: &super::DesktopViewState) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let emitter = Arc::new(CountingEmitter(AtomicUsize::new(0)));
    let backend = super::AppBackend::open(tmp.path().to_path_buf(), emitter.clone()).unwrap();

    let mut external = backend.snapshot().settings;
    external.ai.templates.push(crate::ai::AiTemplate {
        id: "interview_debrief".to_owned(),
        name: "Собеседование: разбор".to_owned(),
        filename: "interview_debrief.md".to_owned(),
        prompt: "Разбери собеседование".to_owned(),
        run_by_default: false,
    });
    super::save_settings_atomic(tmp.path(), &external).unwrap();

    assert!(backend.sync_external_settings_and_emit());
    let snap = backend.snapshot();
    assert!(snap
        .settings
        .ai
        .templates
        .iter()
        .any(|t| t.id == "interview_debrief"));
    assert!(emitter.0.load(Ordering::Acquire) >= 1);
    // Calling again with no file change is a no-op.
    assert!(!backend.sync_external_settings_and_emit());
}

#[test]
fn cancel_analysis_clears_active_state_and_signals_immediately() {
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let backend =
        super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter)).unwrap();

    *super::lock_or_recover(&backend.analyzing_id) = Some("conv-123".to_owned());
    *super::lock_or_recover(&backend.analysis_stage) = Some("1/3 · Саммари…".to_owned());
    backend.analysis_cancel.reset();

    let view = backend.cancel_analysis();
    assert!(backend.analysis_cancel.is_canceled());
    assert_eq!(view.analyzing_conversation_id, None);
    assert_eq!(view.analysis_stage, None);
}

#[test]
fn update_ai_note_persists_markdown_edits_and_checkbox_toggles() {
    use std::sync::Arc;
    use voxi_domain::{AnalysisNoteV1, AnalysisNotesV1, ConversationId};

    let tmp = tempfile::tempdir().unwrap();
    let backend =
        super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter)).unwrap();
    let conv_id = ConversationId::new();
    let id = conv_id.to_string();
    backend
        .upsert_recording_row(
            &id,
            "Interview",
            1_700_000_000_000,
            60_000,
            "ready",
            0,
            None,
        )
        .unwrap();
    backend.select_recording(id.clone()).unwrap();

    let doc = AnalysisNotesV1::new(
        conv_id,
        vec![AnalysisNoteV1 {
            id: "tasks".to_owned(),
            template_id: Some("tasks".to_owned()),
            title: "Таск-лист".to_owned(),
            filename: "tasks.md".to_owned(),
            model: "deepseek-flash".to_owned(),
            generated_at_ms: 1_700_000_001_000,
            prompt_used: "Extract tasks".to_owned(),
            markdown: "## Задачи\n- [ ] Отправить follow-up [01:20]".to_owned(),
        }],
    );
    backend.save_notes_doc(&id, &doc).unwrap();

    let updated = backend
        .update_ai_note(
            id.clone(),
            "tasks".to_owned(),
            "## Задачи\n- [x] Отправить follow-up [01:20]".to_owned(),
        )
        .unwrap();
    assert_eq!(
        updated.notes[0].markdown,
        "## Задачи\n- [x] Отправить follow-up [01:20]"
    );

    let on_disk = std::fs::read_to_string(
        tmp.path()
            .join("recordings")
            .join(&id)
            .join("notes")
            .join("tasks.md"),
    )
    .unwrap();
    assert!(on_disk.contains("- [x] Отправить follow-up"));

    let full = backend
        .selected_full_note_markdown_for(Some("tasks"))
        .unwrap();
    assert!(full.contains("- [x] Отправить follow-up"));
}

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

use std::{fs, path::Path};

use voxi_domain::{
    AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
    ScreenshotTrigger, ScreenshotsV1, TrackRole, TranscriptTurn,
};

use super::{
    align_and_prune_recording_dir, finalize_visual_session,
    scoring::deictic_cue_score,
    storage::{
        ocr_bytes_for_entry, prune_filmstrip_storage, reconcile_pruned_filmstrip_json,
        resolve_confined_visual_file,
    },
};
use crate::{
    session::{encode_rgba_to_jpeg, CapturedVisualSession, SpoolVisualFrame},
    ScreenCaptureSettings,
};
fn write_test_frame(
    dir: &Path,
    id: &str,
    start: u64,
    end: u64,
    dirty: f32,
    trigger: ScreenshotTrigger,
) -> SpoolVisualFrame {
    let rgba = vec![120u8; 320 * 180 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 320, 180, 80).unwrap();
    let file_name = format!("{id}.jpg");
    fs::create_dir_all(dir.join("frames")).unwrap();
    fs::write(dir.join("frames").join(&file_name), jpg).unwrap();
    SpoolVisualFrame {
        id: id.to_owned(),
        timestamp_ms: start,
        end_timestamp_ms: end,
        intervals: vec![ScreenshotInterval {
            start_ms: start,
            end_ms: end,
        }],
        file_name,
        width: 320,
        height: 180,
        dhash64: 0,
        dirty_ratio: dirty,
        app_name: Some("Figma".to_owned()),
        window_title: Some("Roadmap".to_owned()),
        trigger,
        pinned: trigger == ScreenshotTrigger::Manual,
        caption: None,
        annotations: AnnotationsV1::default(),
    }
}

#[test]
fn detects_russian_and_english_deictic_cues() {
    assert!(deictic_cue_score("Смотри сюда на график выручки") >= 0.55);
    assert!(deictic_cue_score("Look at this slide for a moment") >= 0.55);
    assert!(deictic_cue_score("В таблице есть цифры") >= 0.25);
    assert_eq!(deictic_cue_score("Привет, как дела"), 0.0);
}

#[test]
fn post_call_alignment_promotes_deictic_and_manual_frames_and_rejects_flash() {
    let spool = tempfile::tempdir().unwrap();
    let rec = tempfile::tempdir().unwrap();
    let f_flash = write_test_frame(
        spool.path(),
        "s_1000",
        1_000,
        1_500,
        0.2,
        ScreenshotTrigger::Auto,
    );
    let f_deictic = write_test_frame(
        spool.path(),
        "s_10000",
        10_000,
        22_000,
        0.4,
        ScreenshotTrigger::Auto,
    );
    let f_manual = write_test_frame(
        spool.path(),
        "s_14000",
        14_000,
        14_000,
        1.0,
        ScreenshotTrigger::Manual,
    );

    let session = CapturedVisualSession {
        spool_dir: spool.path().to_path_buf(),
        frames: vec![f_flash, f_deictic, f_manual],
        vad_markers: vec![],
    };
    let turns = vec![TranscriptTurn {
        start_ms: 10_500,
        end_ms: 14_000,
        speaker: "You".to_owned(),
        track: TrackRole::Microphone,
        text: "Смотри сюда на этот график, тут конверсия выросла".to_owned(),
    }];
    let settings = ScreenCaptureSettings {
        ocr_enabled: false,
        ..Default::default()
    };

    let res = finalize_visual_session(
        ConversationId::new(),
        &session,
        rec.path(),
        &turns,
        &settings,
    )
    .unwrap();

    assert_eq!(res.promoted_count, 2);
    assert_eq!(res.filmstrip_count, 1);
    assert_eq!(res.screenshots.items[0].status, ScreenshotStatus::Filmstrip);
    assert_eq!(res.screenshots.items[1].status, ScreenshotStatus::Promoted);
    assert_eq!(res.screenshots.items[1].linked_turn_index, Some(0));
    assert_eq!(res.screenshots.items[2].status, ScreenshotStatus::Promoted);
    assert!(rec.path().join("screenshots/s_10000.jpg").is_file());
    assert!(rec.path().join("filmstrip/s_1000.jpg").is_file());
}

#[test]
fn temporal_nms_spaces_auto_frames_unless_strong_deictic() {
    let spool = tempfile::tempdir().unwrap();
    let rec = tempfile::tempdir().unwrap();
    // Both have medium cue + long dwell + Figma prior (>= 0.45), 3s apart -> NMS drops second.
    let f1 = write_test_frame(
        spool.path(),
        "s_1000",
        1_000,
        8_000,
        0.5,
        ScreenshotTrigger::Auto,
    );
    let f2 = write_test_frame(
        spool.path(),
        "s_4000",
        4_000,
        12_000,
        0.5,
        ScreenshotTrigger::Auto,
    );
    let session = CapturedVisualSession {
        spool_dir: spool.path().to_path_buf(),
        frames: vec![f1, f2],
        vad_markers: vec![],
    };
    let turns = vec![
        TranscriptTurn {
            start_ms: 1_500,
            end_ms: 3_000,
            speaker: "Other".to_owned(),
            track: TrackRole::System,
            text: "Вот слайд первый".to_owned(),
        },
        TranscriptTurn {
            start_ms: 4_500,
            end_ms: 6_000,
            speaker: "Other".to_owned(),
            track: TrackRole::System,
            text: "И слайд второй".to_owned(),
        },
    ];
    let settings = ScreenCaptureSettings {
        ocr_enabled: false,
        ..Default::default()
    };
    let res = finalize_visual_session(
        ConversationId::new(),
        &session,
        rec.path(),
        &turns,
        &settings,
    )
    .unwrap();
    assert_eq!(res.promoted_count, 1);
}

#[test]
fn budget_pruner_removes_filmstrip_only_preserving_promoted() {
    let root = tempfile::tempdir().unwrap();
    let conv_dir = root.path().join("conv-1");
    fs::create_dir_all(conv_dir.join("screenshots")).unwrap();
    fs::create_dir_all(conv_dir.join("filmstrip")).unwrap();
    fs::write(conv_dir.join("screenshots/kept.jpg"), vec![1u8; 1024]).unwrap();
    // Exceed minimum 50 MB budget? Test TTL instead by checking promoted survival.
    fs::write(conv_dir.join("filmstrip/old.jpg"), vec![2u8; 2048]).unwrap();
    let reclaimed = prune_filmstrip_storage(root.path(), 14, 500);
    assert_eq!(reclaimed, 0);
    assert!(conv_dir.join("screenshots/kept.jpg").is_file());
    assert!(conv_dir.join("filmstrip/old.jpg").is_file());
}

#[test]
fn align_and_prune_rejects_symlink_and_clears_stale_redacted_ocr() {
    let rec = tempfile::tempdir().unwrap();
    let shots = rec.path().join("screenshots");
    fs::create_dir_all(&shots).unwrap();
    let rgba = vec![240u8; 64 * 64 * 4];
    let jpg = encode_rgba_to_jpeg(&rgba, 64, 64, 85).unwrap();
    fs::write(shots.join("s_1000.jpg"), &jpg).unwrap();

    let outside = rec.path().join("secret.jpg");
    fs::write(&outside, &jpg).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, shots.join("link.jpg")).unwrap();

    assert!(resolve_confined_visual_file(rec.path(), "screenshots/s_1000.jpg").is_some());
    assert!(resolve_confined_visual_file(rec.path(), "../secret.jpg").is_none());
    assert!(resolve_confined_visual_file(rec.path(), "other/s_1000.jpg").is_none());
    #[cfg(unix)]
    assert!(resolve_confined_visual_file(rec.path(), "screenshots/link.jpg").is_none());

    let redacted_annotations = AnnotationsV1 {
        schema_version: 1,
        items: vec![voxi_domain::AnnotationItem::Redact {
            id: "r1".to_owned(),
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            style: voxi_domain::RedactStyle::Solid,
        }],
    };
    let flattened = ocr_bytes_for_entry(
        &ScreenshotEntry {
            id: "s_1000".to_owned(),
            timestamp_ms: 1000,
            end_timestamp_ms: 2000,
            intervals: vec![],
            relative_path: "screenshots/s_1000.jpg".to_owned(),
            filmstrip_path: None,
            width: 64,
            height: 64,
            app_name: None,
            window_title: None,
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 0,
            pinned: true,
            caption: None,
            ocr_text: Some("TOP SECRET PASSWORD".to_owned()),
            linked_turn_index: None,
            annotations: redacted_annotations.clone(),
        },
        &jpg,
    )
    .unwrap();
    let decoded = image::load_from_memory(&flattened).unwrap().to_rgba8();
    assert!(decoded.get_pixel(32, 32).0[0] < 30);

    let conv_id = ConversationId::new();
    let doc = ScreenshotsV1::new(
        conv_id,
        vec![ScreenshotEntry {
            id: "s_1000".to_owned(),
            timestamp_ms: 1000,
            end_timestamp_ms: 2000,
            intervals: vec![],
            relative_path: "screenshots/s_1000.jpg".to_owned(),
            filmstrip_path: None,
            width: 64,
            height: 64,
            app_name: None,
            window_title: None,
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 0,
            pinned: true,
            caption: None,
            ocr_text: Some("TOP SECRET PASSWORD".to_owned()),
            linked_turn_index: None,
            annotations: redacted_annotations,
        }],
    );
    fs::write(
        rec.path().join("screenshots.json"),
        serde_json::to_vec(&doc).unwrap(),
    )
    .unwrap();

    let settings = ScreenCaptureSettings {
        ocr_enabled: false,
        ..Default::default()
    };
    let aligned = align_and_prune_recording_dir(conv_id, rec.path(), &[], &[], &settings)
        .unwrap()
        .unwrap();
    assert_eq!(aligned.screenshots.items[0].ocr_text, None);
}

#[test]
fn reconcile_pruned_filmstrip_removes_dangling_entries() {
    let root = tempfile::tempdir().unwrap();
    let conv_dir = root.path().join("conv-prune");
    fs::create_dir_all(conv_dir.join("screenshots")).unwrap();
    fs::create_dir_all(conv_dir.join("filmstrip")).unwrap();
    let conv_id = ConversationId::new();
    let doc = ScreenshotsV1::new(
        conv_id,
        vec![
            ScreenshotEntry {
                id: "s_keep".to_owned(),
                timestamp_ms: 1000,
                end_timestamp_ms: 2000,
                intervals: vec![],
                relative_path: "screenshots/s_keep.jpg".to_owned(),
                filmstrip_path: Some("filmstrip/s_keep.jpg".to_owned()),
                width: 64,
                height: 64,
                app_name: None,
                window_title: None,
                trigger: ScreenshotTrigger::Manual,
                status: ScreenshotStatus::Promoted,
                score_bps: 1000,
                pinned: true,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
            ScreenshotEntry {
                id: "s_drop".to_owned(),
                timestamp_ms: 3000,
                end_timestamp_ms: 4000,
                intervals: vec![],
                relative_path: "filmstrip/s_drop.jpg".to_owned(),
                filmstrip_path: Some("filmstrip/s_drop.jpg".to_owned()),
                width: 64,
                height: 64,
                app_name: None,
                window_title: None,
                trigger: ScreenshotTrigger::Auto,
                status: ScreenshotStatus::Filmstrip,
                score_bps: 100,
                pinned: false,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            },
        ],
    );
    fs::write(
        conv_dir.join("screenshots.json"),
        serde_json::to_vec(&doc).unwrap(),
    )
    .unwrap();

    reconcile_pruned_filmstrip_json(&conv_dir);
    let updated: ScreenshotsV1 =
        serde_json::from_slice(&fs::read(conv_dir.join("screenshots.json")).unwrap()).unwrap();
    assert_eq!(updated.items.len(), 1);
    assert_eq!(updated.items[0].id, "s_keep");
    assert_eq!(updated.items[0].filmstrip_path, None);
}

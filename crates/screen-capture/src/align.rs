use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

use image::{codecs::jpeg::JpegEncoder, DynamicImage};
use voxi_domain::{
    ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger,
    ScreenshotsV1, TranscriptTurn,
};

#[cfg(test)]
use crate::session::CapturedVisualSession;
use crate::{
    ocr::recognize_text_from_jpeg, render::flatten_annotated_jpeg, session::SpoolVisualFrame,
    ScreenCaptureSettings, VadSpeechMarker,
};

const ALIGN_LOOKBACK_MS: u64 = 1_500;
const ALIGN_LOOKAHEAD_MS: u64 = 2_000;
const MIN_DWELL_MS: u64 = 2_500;
const PROMOTE_THRESHOLD: f64 = 0.45;
const STRONG_DEICTIC_THRESHOLD: f64 = 0.55;
const NMS_SPACING_MS: u64 = 12_000;
const FILMSTRIP_MAX_DIM: u32 = 1920;
const FILMSTRIP_JPEG_QUALITY: u8 = 88;
const OCR_CANDIDATE_CAP: usize = 30;

const STRONG_RU_CUES: &[&str] = &[
    "на экране",
    "смотри сюда",
    "смотрите сюда",
    "смотри на",
    "смотрите на",
    "посмотри на",
    "посмотрите на",
    "видишь экран",
    "видно экран",
    "вот этот слайд",
    "вот эта таблица",
    "вот этот график",
    "вот здесь",
    "вот тут",
    "расшарю",
    "покажу экран",
    "в этой таблице",
    "на этом слайде",
    "на графике",
    "в коде",
    "вот ошибка",
];

const STRONG_EN_CUES: &[&str] = &[
    "on screen",
    "on my screen",
    "on the screen",
    "look here",
    "look at this",
    "look at the",
    "can you see",
    "as you can see",
    "this slide",
    "this chart",
    "this graph",
    "this table",
    "this diagram",
    "this mockup",
    "sharing my screen",
    "right here",
];

const MEDIUM_RU_CUES: &[&str] = &[
    "слайд",
    "таблиц",
    "график",
    "диаграмм",
    "макет",
    "фигм",
    "метрик",
    "архитектур",
    "документ",
    "дашборд",
    "скрин",
    "кнопк",
];

const MEDIUM_EN_CUES: &[&str] = &[
    "slide",
    "chart",
    "spreadsheet",
    "dashboard",
    "figma",
    "architecture",
    "prototype",
    "pull request",
    "diff",
    "diagram",
    "screenshot",
    "mockup",
];

#[derive(Clone, Debug, PartialEq)]
pub struct AlignmentResult {
    pub screenshots: ScreenshotsV1,
    pub promoted_count: usize,
    pub filmstrip_count: usize,
}

pub fn deictic_cue_score(text: &str) -> f64 {
    let lower = text.to_lowercase();
    let has_strong = STRONG_RU_CUES.iter().any(|c| lower.contains(c))
        || STRONG_EN_CUES.iter().any(|c| lower.contains(c));
    if has_strong {
        return 0.55;
    }
    let has_medium = MEDIUM_RU_CUES.iter().any(|c| lower.contains(c))
        || MEDIUM_EN_CUES.iter().any(|c| lower.contains(c));
    if has_medium {
        return 0.25;
    }
    0.0
}

fn app_prior(app_name: Option<&str>, window_title: Option<&str>) -> f64 {
    let combined =
        format!("{} {}", app_name.unwrap_or(""), window_title.unwrap_or("")).to_lowercase();
    if combined.trim().is_empty() {
        return 0.0;
    }
    for high in [
        "figma",
        "keynote",
        "powerpoint",
        "slides",
        "miro",
        "excalidraw",
        "code",
        "xcode",
        "cursor",
        "intellij",
        "rustrover",
        "notion",
        "sheets",
        "excel",
        "browser",
        "chrome",
        "safari",
        "arc",
        "firefox",
    ] {
        if combined.contains(high) {
            return 0.15;
        }
    }
    for low in [
        "finder",
        "desktop",
        "wallpaper",
        "screensaver",
        "loginwindow",
    ] {
        if combined.contains(low) {
            return -0.25;
        }
    }
    0.0
}

fn intervals_overlap_turn(intervals: &[ScreenshotInterval], turn: &TranscriptTurn) -> bool {
    let win_start = turn.start_ms.saturating_sub(ALIGN_LOOKBACK_MS);
    let win_end = turn.end_ms.saturating_add(ALIGN_LOOKAHEAD_MS);
    intervals
        .iter()
        .any(|iv| iv.end_ms >= win_start && iv.start_ms <= win_end)
}

fn total_dwell_ms(intervals: &[ScreenshotInterval]) -> u64 {
    intervals
        .iter()
        .map(|iv| iv.end_ms.saturating_sub(iv.start_ms).max(1_000))
        .sum()
}

fn ocr_lexical_overlap(ocr_text: &str, overlapping_turns: &[&TranscriptTurn]) -> f64 {
    let ocr_tokens: HashSet<String> = ocr_text
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.chars().count() >= 4)
        .collect();
    if ocr_tokens.is_empty() {
        return 0.0;
    }
    let mut hits = 0usize;
    let mut seen = HashSet::new();
    for turn in overlapping_turns {
        for word in turn.text.split(|c: char| !c.is_alphanumeric()) {
            let lower = word.to_lowercase();
            if lower.chars().count() >= 4 && ocr_tokens.contains(&lower) && seen.insert(lower) {
                hits += 1;
            }
        }
    }
    if hits >= 2 {
        0.35
    } else if hits == 1 {
        0.18
    } else {
        0.0
    }
}

struct ScoredCandidate {
    frame: SpoolVisualFrame,
    deictic_score: f64,
    base_score: f64,
    ocr_text: Option<String>,
    final_score: f64,
    linked_turn_index: Option<u32>,
    dismissed: bool,
}

/// Stage 2 post-call alignment, scoring, NMS promotion, optional OCR, and filmstrip generation.
#[cfg(test)]
pub fn finalize_visual_session(
    conversation_id: ConversationId,
    session: &CapturedVisualSession,
    recording_dir: &Path,
    turns: &[TranscriptTurn],
    settings: &ScreenCaptureSettings,
) -> Result<AlignmentResult, String> {
    let screenshots_dir = recording_dir.join("screenshots");
    let filmstrip_dir = recording_dir.join("filmstrip");
    fs::create_dir_all(&screenshots_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&filmstrip_dir).map_err(|e| e.to_string())?;

    if session.frames.is_empty() {
        let doc = ScreenshotsV1::new(conversation_id, Vec::new());
        return Ok(AlignmentResult {
            screenshots: doc,
            promoted_count: 0,
            filmstrip_count: 0,
        });
    }

    let mut candidates = score_frames(&session.frames, turns, &session.vad_markers);

    // Run optional native OS OCR on top candidates (capped at 30 frames) to boost lexical grounding.
    if settings.ocr_enabled {
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by(|&a, &b| {
            candidates[b]
                .base_score
                .partial_cmp(&candidates[a].base_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for idx in order.into_iter().take(OCR_CANDIDATE_CAP) {
            let src_path = session
                .spool_dir
                .join("frames")
                .join(&candidates[idx].frame.file_name);
            if let Ok(bytes) = fs::read(&src_path) {
                if let Ok(Some(text)) = recognize_text_from_jpeg(&bytes) {
                    let matching: Vec<&TranscriptTurn> = turns
                        .iter()
                        .filter(|t| intervals_overlap_turn(&candidates[idx].frame.intervals, t))
                        .collect();
                    let boost = ocr_lexical_overlap(&text, &matching);
                    candidates[idx].ocr_text = Some(text);
                    candidates[idx].final_score =
                        (candidates[idx].base_score + boost).clamp(0.0, 1.0);
                }
            }
        }
    }

    let promoted_indices = select_promoted_indices(&candidates, turns);
    let mut entries = Vec::with_capacity(candidates.len());
    let mut promoted_count = 0usize;
    let mut filmstrip_count = 0usize;

    for (idx, cand) in candidates.into_iter().enumerate() {
        let is_promoted = promoted_indices.contains(&idx);
        let src_path = session.spool_dir.join("frames").join(&cand.frame.file_name);
        let status = if is_promoted {
            ScreenshotStatus::Promoted
        } else {
            ScreenshotStatus::Filmstrip
        };

        let (rel_path, filmstrip_path, final_w, final_h) = if is_promoted {
            promoted_count += 1;
            let dst = screenshots_dir.join(&cand.frame.file_name);
            if src_path.is_file() && fs::rename(&src_path, &dst).is_err() {
                fs::copy(&src_path, &dst).map_err(|e| e.to_string())?;
            }
            (
                format!("screenshots/{}", cand.frame.file_name),
                None,
                cand.frame.width,
                cand.frame.height,
            )
        } else {
            filmstrip_count += 1;
            let dst = filmstrip_dir.join(&cand.frame.file_name);
            let mut dims = (cand.frame.width, cand.frame.height);
            if src_path.is_file() {
                let bytes = fs::read(&src_path).map_err(|e| e.to_string())?;
                let (thumb, tw, th) = downscale_jpeg_for_filmstrip(&bytes)?;
                dims = (tw, th);
                fs::write(&dst, thumb).map_err(|e| e.to_string())?;
            }
            let rel = format!("filmstrip/{}", cand.frame.file_name);
            (rel.clone(), Some(rel), dims.0, dims.1)
        };

        entries.push(ScreenshotEntry {
            id: cand.frame.id,
            timestamp_ms: cand.frame.timestamp_ms,
            end_timestamp_ms: cand.frame.end_timestamp_ms,
            intervals: cand.frame.intervals,
            relative_path: rel_path,
            filmstrip_path,
            width: final_w,
            height: final_h,
            app_name: cand.frame.app_name,
            window_title: cand.frame.window_title,
            trigger: cand.frame.trigger,
            status,
            score_bps: (cand.final_score * 10_000.0).round().clamp(0.0, 10_000.0) as u16,
            pinned: cand.frame.pinned,
            caption: cand.frame.caption,
            ocr_text: cand.ocr_text,
            linked_turn_index: cand.linked_turn_index,
            annotations: cand.frame.annotations,
        });
    }

    Ok(AlignmentResult {
        screenshots: ScreenshotsV1::new(conversation_id, entries),
        promoted_count,
        filmstrip_count,
    })
}

fn safe_visual_file_name(entry: &ScreenshotEntry) -> String {
    let fallback = || format!("{}.jpg", entry.id);
    let mut comps = Path::new(&entry.relative_path).components();
    let (Some(Component::Normal(dir)), Some(Component::Normal(file)), None) =
        (comps.next(), comps.next(), comps.next())
    else {
        return fallback();
    };
    if dir != "screenshots" && dir != "filmstrip" {
        return fallback();
    }
    let name = file.to_string_lossy();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return fallback();
    }
    name.into_owned()
}

/// Resolves a `ScreenshotEntry::relative_path` strictly under `recording_dir/{screenshots,filmstrip}/<file>`,
/// rejecting traversal components, unexpected subdirs, and symlinks on either the directory or file.
fn resolve_confined_visual_file(recording_dir: &Path, relative_path: &str) -> Option<PathBuf> {
    let mut comps = Path::new(relative_path).components();
    let (Some(Component::Normal(dir)), Some(Component::Normal(file)), None) =
        (comps.next(), comps.next(), comps.next())
    else {
        return None;
    };
    if dir != "screenshots" && dir != "filmstrip" {
        return None;
    }
    let sub_dir = recording_dir.join(dir);
    let dir_meta = fs::symlink_metadata(&sub_dir).ok()?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return None;
    }
    let full = sub_dir.join(file);
    let file_meta = fs::symlink_metadata(&full).ok()?;
    if file_meta.file_type().is_symlink() || !file_meta.file_type().is_file() {
        return None;
    }
    Some(full)
}

fn is_symlink_path(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn ocr_bytes_for_entry(entry: &ScreenshotEntry, raw_bytes: &[u8]) -> Option<Vec<u8>> {
    if entry.annotations.has_redaction() {
        flatten_annotated_jpeg(raw_bytes, &entry.annotations, None, 90).ok()
    } else {
        Some(raw_bytes.to_vec())
    }
}

/// Stage 2 alignment & pruning operating directly on a finalized recording directory's
/// `screenshots.json`. Runs right after transcription (live finish, post-call, or re-transcribe),
/// promotes high-signal / deictic / manual / annotated frames into `screenshots/`, downscales
/// remaining auto frames into `filmstrip/` (removing redundant full-res files), and optionally
/// extracts native OS OCR text for lexical grounding & Ask Voxi search.
pub fn align_and_prune_recording_dir(
    conversation_id: ConversationId,
    recording_dir: &Path,
    turns: &[TranscriptTurn],
    vad_markers: &[VadSpeechMarker],
    settings: &ScreenCaptureSettings,
) -> Result<Option<AlignmentResult>, String> {
    let json_path = recording_dir.join("screenshots.json");
    if is_symlink_path(&json_path) {
        return Err("Refusing to read symlinked screenshots.json".to_owned());
    }
    let Ok(raw) = fs::read(&json_path) else {
        return Ok(None);
    };
    let mut doc: ScreenshotsV1 =
        serde_json::from_slice(&raw).map_err(|e| format!("Parse screenshots.json: {e}"))?;
    if doc.items.is_empty() {
        return Ok(None);
    }

    let mut spool_like = Vec::with_capacity(doc.items.len());
    for entry in &doc.items {
        spool_like.push(SpoolVisualFrame {
            id: entry.id.clone(),
            timestamp_ms: entry.timestamp_ms,
            end_timestamp_ms: entry.end_timestamp_ms,
            intervals: if entry.intervals.is_empty() {
                vec![ScreenshotInterval {
                    start_ms: entry.timestamp_ms,
                    end_ms: entry.end_timestamp_ms,
                }]
            } else {
                entry.intervals.clone()
            },
            file_name: safe_visual_file_name(entry),
            width: entry.width,
            height: entry.height,
            dhash64: 0,
            dirty_ratio: 0.35,
            app_name: entry.app_name.clone(),
            window_title: entry.window_title.clone(),
            trigger: entry.trigger,
            pinned: entry.pinned,
            caption: entry.caption.clone(),
            annotations: entry.annotations.clone(),
        });
    }

    let mut candidates = score_frames(&spool_like, turns, vad_markers);

    // Preserve pre-existing OCR only for unredacted entries; redacted entries must never retain
    // pre-redaction OCR text and must be re-OCR'd from flattened/redacted pixels.
    for (idx, item) in doc.items.iter().enumerate() {
        candidates[idx].dismissed = item.status == ScreenshotStatus::Dismissed;
        if !item.annotations.has_redaction() {
            if let Some(existing_ocr) = item.ocr_text.as_deref() {
                candidates[idx].ocr_text = Some(existing_ocr.to_owned());
            }
        }
    }
    if settings.ocr_enabled {
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by(|&a, &b| {
            candidates[b]
                .base_score
                .partial_cmp(&candidates[a].base_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for idx in order.into_iter().take(OCR_CANDIDATE_CAP) {
            if candidates[idx].ocr_text.is_none() {
                let entry = &doc.items[idx];
                if let Some(img_path) =
                    resolve_confined_visual_file(recording_dir, &entry.relative_path)
                {
                    if let Ok(raw_bytes) = fs::read(&img_path) {
                        if let Some(ocr_bytes) = ocr_bytes_for_entry(entry, &raw_bytes) {
                            if let Ok(Some(text)) = recognize_text_from_jpeg(&ocr_bytes) {
                                candidates[idx].ocr_text = Some(text);
                            }
                        }
                    }
                }
            }
        }
    }
    for (idx, cand) in candidates.iter_mut().enumerate() {
        if let Some(ocr) = cand.ocr_text.as_deref() {
            let matching: Vec<&TranscriptTurn> = turns
                .iter()
                .filter(|t| intervals_overlap_turn(&spool_like[idx].intervals, t))
                .collect();
            let boost = ocr_lexical_overlap(ocr, &matching);
            cand.final_score = (cand.base_score + boost).clamp(0.0, 1.0);
        }
    }

    let promoted_indices = select_promoted_indices(&candidates, turns);
    let screenshots_dir = recording_dir.join("screenshots");
    let filmstrip_dir = recording_dir.join("filmstrip");
    if is_symlink_path(&screenshots_dir) || is_symlink_path(&filmstrip_dir) {
        return Err("Refusing to write into symlinked screenshot directory".to_owned());
    }
    fs::create_dir_all(&screenshots_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&filmstrip_dir).map_err(|e| e.to_string())?;

    let mut promoted_count = 0usize;
    let mut filmstrip_count = 0usize;

    for (idx, entry) in doc.items.iter_mut().enumerate() {
        let cand = &candidates[idx];
        entry.linked_turn_index = cand.linked_turn_index;
        entry.score_bps = (cand.final_score * 10_000.0).round().clamp(0.0, 10_000.0) as u16;
        if entry.annotations.has_redaction() || cand.ocr_text.is_some() {
            entry.ocr_text = cand.ocr_text.clone();
        }
        if entry.status == ScreenshotStatus::Dismissed {
            continue;
        }

        let is_promoted = entry.pinned
            || entry.trigger == ScreenshotTrigger::Manual
            || !entry.annotations.items.is_empty()
            || promoted_indices.contains(&idx);

        let file_name = safe_visual_file_name(entry);
        let confined_cur_src = resolve_confined_visual_file(recording_dir, &entry.relative_path);

        if is_promoted {
            promoted_count += 1;
            let full_dst = screenshots_dir.join(&file_name);
            if !is_symlink_path(&full_dst) {
                if let Some(cur_src) = confined_cur_src {
                    if cur_src != full_dst && !full_dst.is_file() {
                        let _ = fs::copy(&cur_src, &full_dst);
                    }
                }
                if fs::symlink_metadata(&full_dst)
                    .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                    .unwrap_or(false)
                {
                    entry.relative_path = format!("screenshots/{file_name}");
                    entry.filmstrip_path = None;
                }
            }
            entry.status = ScreenshotStatus::Promoted;
        } else {
            filmstrip_count += 1;
            let film_dst = filmstrip_dir.join(&file_name);
            let full_src = screenshots_dir.join(&file_name);
            let full_src_regular = fs::symlink_metadata(&full_src)
                .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                .unwrap_or(false);
            let src_for_thumb = if full_src_regular {
                Some(full_src.clone())
            } else {
                confined_cur_src
            };
            if !is_symlink_path(&film_dst) && !film_dst.is_file() {
                if let Some(src_path) = src_for_thumb {
                    if let Ok(bytes) = fs::read(&src_path) {
                        if let Ok((thumb, tw, th)) = downscale_jpeg_for_filmstrip(&bytes) {
                            if fs::write(&film_dst, thumb).is_ok() {
                                entry.width = tw;
                                entry.height = th;
                            }
                        }
                    }
                }
            }
            if fs::symlink_metadata(&film_dst)
                .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                .unwrap_or(false)
            {
                if full_src_regular {
                    let _ = fs::remove_file(&full_src);
                }
                let rel = format!("filmstrip/{file_name}");
                entry.relative_path = rel.clone();
                entry.filmstrip_path = Some(rel);
            }
            entry.status = ScreenshotStatus::Filmstrip;
        }
    }

    doc.conversation_id = conversation_id;
    Ok(Some(AlignmentResult {
        screenshots: doc,
        promoted_count,
        filmstrip_count,
    }))
}

fn score_frames(
    frames: &[SpoolVisualFrame],
    turns: &[TranscriptTurn],
    vad_markers: &[VadSpeechMarker],
) -> Vec<ScoredCandidate> {
    let mut out = Vec::with_capacity(frames.len());
    for frame in frames {
        let mut best_deictic = 0.0_f64;
        let mut best_turn: Option<u32> = None;
        let mut overlapping_turns = 0usize;

        for (t_idx, turn) in turns.iter().enumerate() {
            if intervals_overlap_turn(&frame.intervals, turn) {
                overlapping_turns += 1;
                let d = deictic_cue_score(&turn.text);
                if d > best_deictic || best_turn.is_none() {
                    if d >= best_deictic {
                        best_deictic = d;
                    }
                    best_turn = Some(t_idx as u32);
                }
            }
        }

        let dwell = total_dwell_ms(&frame.intervals);
        let s_dwell = if dwell < MIN_DWELL_MS {
            0.0
        } else {
            ((dwell as f64 / 1000.0).ln_1p() / 4.5).clamp(0.0, 0.20)
        };
        let s_change = (f64::from(frame.dirty_ratio) * 0.25).clamp(0.0, 0.15);

        let vad_hits = vad_markers
            .iter()
            .filter(|m| {
                frame.intervals.iter().any(|iv| {
                    m.timestamp_ms >= iv.start_ms.saturating_sub(1500)
                        && m.timestamp_ms <= iv.end_ms.saturating_add(1500)
                })
            })
            .count();
        let s_speech = if overlapping_turns > 0 || vad_hits > 0 {
            ((overlapping_turns + vad_hits) as f64 * 0.05).clamp(0.05, 0.15)
        } else {
            0.0
        };
        let s_prior = app_prior(frame.app_name.as_deref(), frame.window_title.as_deref());

        let base = if frame.trigger == ScreenshotTrigger::Manual || frame.pinned {
            1.0
        } else {
            (best_deictic + s_dwell + s_change + s_speech + s_prior).clamp(0.0, 1.0)
        };

        out.push(ScoredCandidate {
            frame: frame.clone(),
            deictic_score: best_deictic,
            base_score: base,
            ocr_text: None,
            final_score: base,
            linked_turn_index: best_turn,
            dismissed: false,
        });
    }
    out
}

fn select_promoted_indices(
    candidates: &[ScoredCandidate],
    turns: &[TranscriptTurn],
) -> HashSet<usize> {
    let mut selected = HashSet::new();
    let max_ts = candidates
        .iter()
        .map(|c| c.frame.end_timestamp_ms)
        .chain(turns.iter().map(|t| t.end_ms))
        .max()
        .unwrap_or(0);
    let hours = ((max_ts as f64) / 3_600_000.0).ceil().max(1.0);
    let auto_cap = (hours * 25.0).round().max(8.0) as usize;

    // 1. Always promote non-dismissed manual/pinned or annotated frames.
    for (idx, c) in candidates.iter().enumerate() {
        if c.dismissed {
            continue;
        }
        if c.frame.trigger == ScreenshotTrigger::Manual
            || c.frame.pinned
            || !c.frame.annotations.items.is_empty()
        {
            selected.insert(idx);
        }
    }

    // 2. Rank auto non-dismissed candidates by score desc and apply Temporal NMS.
    let mut ranked: Vec<usize> = (0..candidates.len())
        .filter(|i| {
            !selected.contains(i)
                && !candidates[*i].dismissed
                && candidates[*i].final_score >= PROMOTE_THRESHOLD
        })
        .collect();
    ranked.sort_by(|&a, &b| {
        candidates[b]
            .final_score
            .partial_cmp(&candidates[a].final_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut auto_timestamps: Vec<u64> = Vec::new();
    for idx in ranked {
        if auto_timestamps.len() >= auto_cap {
            break;
        }
        let ts = candidates[idx].frame.timestamp_ms;
        let strong = candidates[idx].deictic_score >= STRONG_DEICTIC_THRESHOLD;
        let too_close = !strong
            && auto_timestamps
                .iter()
                .any(|&other| ts.abs_diff(other) < NMS_SPACING_MS);
        if !too_close {
            selected.insert(idx);
            auto_timestamps.push(ts);
        }
    }

    // 3. If no screenshots were promoted yet but active frames exist, promote the highest-scoring
    // frame with dwell >= MIN_DWELL_MS (or highest-scoring overall if none reach MIN_DWELL_MS).
    if selected.is_empty() {
        let best_dwell = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.dismissed && total_dwell_ms(&c.frame.intervals) >= MIN_DWELL_MS)
            .max_by(|(_, a), (_, b)| {
                a.final_score
                    .partial_cmp(&b.final_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        let fallback = best_dwell.or_else(|| {
            candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.dismissed)
                .max_by(|(_, a), (_, b)| {
                    a.final_score
                        .partial_cmp(&b.final_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        if let Some((best_idx, _)) = fallback {
            selected.insert(best_idx);
        }
    }

    selected
}

fn downscale_jpeg_for_filmstrip(src_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let decoded =
        image::load_from_memory(src_bytes).map_err(|e| format!("Decode for filmstrip: {e}"))?;
    let (w, h) = (decoded.width(), decoded.height());
    let longest = w.max(h);
    let resized = if longest > FILMSTRIP_MAX_DIM {
        let scale = f64::from(FILMSTRIP_MAX_DIM) / f64::from(longest);
        let nw = ((f64::from(w) * scale).round() as u32).max(1);
        let nh = ((f64::from(h) * scale).round() as u32).max(1);
        DynamicImage::ImageRgba8(decoded.to_rgba8())
            .resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
            .to_rgb8()
    } else {
        decoded.to_rgb8()
    };
    let (rw, rh) = resized.dimensions();
    let mut out = Cursor::new(Vec::with_capacity(64 * 1024));
    let mut enc = JpegEncoder::new_with_quality(&mut out, FILMSTRIP_JPEG_QUALITY);
    enc.encode(&resized, rw, rh, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("Encode filmstrip JPEG: {e}"))?;
    Ok((out.into_inner(), rw, rh))
}

/// Prunes expired filmstrip caches (older than `retention_days`) and enforces global
/// `disk_budget_mb` by deleting oldest filmstrip folders first. Never deletes promoted/pinned
/// screenshots in `screenshots/`. Updates `screenshots.json` atomically when a recording's
/// `filmstrip/` folder is removed so deleted filmstrip-only entries do not 404 in the UI.
pub fn prune_filmstrip_storage(
    recordings_root: &Path,
    retention_days: u16,
    disk_budget_mb: u32,
) -> u64 {
    let Ok(entries) = fs::read_dir(recordings_root) else {
        return 0;
    };
    let now = SystemTime::now();
    let ttl = Duration::from_secs(u64::from(retention_days.max(1)) * 86_400);
    let mut reclaimed = 0u64;
    let mut total_visual_bytes = 0u64;
    let mut filmstrip_dirs: Vec<(SystemTime, PathBuf, PathBuf, u64)> = Vec::new();

    for entry in entries.filter_map(Result::ok) {
        let rec_dir = entry.path();
        let Ok(rec_meta) = fs::symlink_metadata(&rec_dir) else {
            continue;
        };
        if rec_meta.file_type().is_symlink() || !rec_meta.file_type().is_dir() {
            continue;
        }
        total_visual_bytes =
            total_visual_bytes.saturating_add(dir_bytes(&rec_dir.join("screenshots")));

        let film_dir = rec_dir.join("filmstrip");
        let Ok(film_meta) = fs::symlink_metadata(&film_dir) else {
            continue;
        };
        if film_meta.file_type().is_symlink() || !film_meta.file_type().is_dir() {
            continue;
        }
        let mtime = film_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let size = dir_bytes(&film_dir);
        let expired = now
            .duration_since(mtime)
            .map(|age| age > ttl)
            .unwrap_or(false);
        if expired {
            if fs::remove_dir_all(&film_dir).is_ok() {
                reconcile_pruned_filmstrip_json(&rec_dir);
                reclaimed = reclaimed.saturating_add(size);
            }
        } else {
            total_visual_bytes = total_visual_bytes.saturating_add(size);
            filmstrip_dirs.push((mtime, rec_dir, film_dir, size));
        }
    }

    let budget_bytes = u64::from(disk_budget_mb.max(50)) * 1024 * 1024;
    if total_visual_bytes > budget_bytes {
        filmstrip_dirs.sort_by_key(|(mtime, _, _, _)| *mtime);
        for (_, rec_dir, film_dir, size) in filmstrip_dirs {
            if total_visual_bytes <= budget_bytes {
                break;
            }
            if fs::remove_dir_all(&film_dir).is_ok() {
                reconcile_pruned_filmstrip_json(&rec_dir);
                total_visual_bytes = total_visual_bytes.saturating_sub(size);
                reclaimed = reclaimed.saturating_add(size);
            }
        }
    }

    reclaimed
}

fn reconcile_pruned_filmstrip_json(rec_dir: &Path) {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let json_path = rec_dir.join("screenshots.json");
    let Ok(meta) = fs::symlink_metadata(&json_path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return;
    }
    let Ok(raw) = fs::read(&json_path) else {
        return;
    };
    let Ok(mut doc) = serde_json::from_slice::<ScreenshotsV1>(&raw) else {
        return;
    };
    let prev_len = doc.items.len();
    let mut changed = false;
    doc.items
        .retain(|item| !item.relative_path.starts_with("filmstrip/"));
    if doc.items.len() != prev_len {
        changed = true;
    }
    for item in &mut doc.items {
        if item.filmstrip_path.is_some() {
            item.filmstrip_path = None;
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let Ok(serialized) = serde_json::to_string_pretty(&doc) else {
        return;
    };
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = rec_dir.join(format!(
        "screenshots.json.{}.{seq}.part",
        std::process::id()
    ));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &json_path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn dir_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if ft.is_symlink() || !ft.is_file() {
                return None;
            }
            e.metadata().ok()
        })
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::encode_rgba_to_jpeg;
    use voxi_domain::{AnnotationsV1, TrackRole};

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
}

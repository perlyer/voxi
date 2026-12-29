mod scoring;
mod storage;
#[cfg(test)]
mod tests;

use std::{fs, path::Path};

#[cfg(test)]
use voxi_domain::ScreenshotEntry;
use voxi_domain::{
    ConversationId, ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger, ScreenshotsV1,
    TranscriptTurn,
};

pub use scoring::deictic_cue_score;
pub use storage::prune_filmstrip_storage;

use self::{
    scoring::{
        intervals_overlap_turn, ocr_lexical_overlap, score_frames, select_promoted_indices,
        OCR_CANDIDATE_CAP,
    },
    storage::{
        downscale_jpeg_for_filmstrip, is_symlink_path, ocr_bytes_for_entry,
        resolve_confined_visual_file, safe_visual_file_name,
    },
};
#[cfg(test)]
use crate::session::CapturedVisualSession;
use crate::{
    ocr::recognize_text_from_jpeg,
    session::{create_private_dir_all, write_private_file, SpoolVisualFrame},
    ScreenCaptureSettings, VadSpeechMarker,
};

#[derive(Clone, Debug, PartialEq)]
pub struct AlignmentResult {
    pub screenshots: ScreenshotsV1,
    pub promoted_count: usize,
    pub filmstrip_count: usize,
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
    create_private_dir_all(&screenshots_dir).map_err(|e| e.to_string())?;
    create_private_dir_all(&filmstrip_dir).map_err(|e| e.to_string())?;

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
            if src_path.is_file() {
                if fs::rename(&src_path, &dst).is_err() {
                    let bytes = fs::read(&src_path).map_err(|e| e.to_string())?;
                    write_private_file(&dst, &bytes).map_err(|e| e.to_string())?;
                } else {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o600));
                    }
                }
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
                write_private_file(&dst, &thumb).map_err(|e| e.to_string())?;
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
    create_private_dir_all(&screenshots_dir).map_err(|e| e.to_string())?;
    create_private_dir_all(&filmstrip_dir).map_err(|e| e.to_string())?;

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
                        if let Ok(bytes) = fs::read(&cur_src) {
                            let _ = write_private_file(&full_dst, &bytes);
                        }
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
                            if write_private_file(&film_dst, &thumb).is_ok() {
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

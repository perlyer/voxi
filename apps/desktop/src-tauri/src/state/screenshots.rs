use std::{
    fs::{self},
    path::{Component, Path},
    sync::PoisonError,
};

use rusqlite::params;
use serde::Deserialize;
use voxi_domain::{
    AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotStatus, ScreenshotsV1, TranscriptTurn,
};
use voxi_screen_capture::{
    align::{align_and_prune_recording_dir, prune_filmstrip_storage},
    render::{flatten_annotated_image, flatten_annotated_jpeg},
    session::{CapturedVisualSession, SpoolVisualFrame},
};

use super::{types::*, *};
use crate::{
    ai::{self},
    graph::{self},
};

impl AppBackend {
    pub fn capture_screenshot_now(&self) -> Result<(String, ScreenshotEntry), String> {
        let (conv_id, started_at, session) = {
            let guard = self
                .active_recording
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(ctx) = guard.as_ref() else {
                return Err("No active recording".to_owned());
            };
            let Some(session) = ctx.screen_session.clone() else {
                return Err(
                    "Screen capture is disabled in Settings (choose Manual or Auto)".to_owned(),
                );
            };
            (ctx.conversation_id.to_string(), ctx.started_at, session)
        };

        let elapsed_ms = started_at.elapsed().as_millis() as u64;
        let frame = session.capture_manual(elapsed_ms)?;
        let entry = spool_frame_to_entry(&frame, format!("spool-visual/{}", frame.file_name));
        self.emit_current();
        Ok((conv_id, entry))
    }

    pub fn toggle_screen_capture_pause(&self) -> Result<DesktopViewState, String> {
        let session = {
            let guard = self
                .active_recording
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(ctx) = guard.as_ref() else {
                return Err("No active recording".to_owned());
            };
            ctx.screen_session
                .clone()
                .ok_or_else(|| "Screen capture is disabled".to_owned())?
        };
        session.toggle_paused();
        Ok(self.emit_current())
    }

    pub fn save_live_screenshot_annotations(
        &self,
        conversation_id: &str,
        screenshot_id: &str,
        annotations: AnnotationsV1,
        caption: Option<String>,
    ) -> Result<(), String> {
        let session = {
            let guard = self
                .active_recording
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard
                .as_ref()
                .filter(|ctx| ctx.conversation_id.to_string() == conversation_id)
                .and_then(|ctx| ctx.screen_session.clone())
        };
        if let Some(session) = session {
            session.update_frame_annotations(screenshot_id, annotations, caption)?;
            self.emit_current();
            return Ok(());
        }
        // Fallback if recording already stopped while quick-annotate HUD was open
        self.update_screenshot_annotations(
            conversation_id.to_owned(),
            screenshot_id.to_owned(),
            annotations,
            caption,
        )?;
        Ok(())
    }

    pub fn get_live_screenshot_entry(
        &self,
        conversation_id: &str,
        screenshot_id: &str,
    ) -> Option<ScreenshotEntry> {
        let frames = {
            let guard = self
                .active_recording
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard
                .as_ref()
                .filter(|ctx| ctx.conversation_id.to_string() == conversation_id)
                .and_then(|ctx| ctx.screen_session.as_ref())
                .map(|s| s.frames_snapshot())
        };
        if let Some(frames) = frames {
            if let Some(frame) = frames.into_iter().find(|f| f.id == screenshot_id) {
                return Some(spool_frame_to_entry(
                    &frame,
                    format!("spool-visual/{}", frame.file_name),
                ));
            }
        }
        self.load_screenshots(conversation_id)
            .into_iter()
            .find(|s| s.id == screenshot_id)
    }

    pub fn update_screenshot_annotations(
        &self,
        conversation_id: String,
        screenshot_id: String,
        annotations: AnnotationsV1,
        caption: Option<String>,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let ocr_enabled = lock_or_recover(&self.settings).screen_capture.ocr_enabled;
        let mut entries = self.load_screenshots(&conversation_id);
        let Some(entry) = entries.iter_mut().find(|s| s.id == screenshot_id) else {
            return Err("Screenshot not found".to_owned());
        };
        let redactions_changed = entry.annotations.has_redaction() || annotations.has_redaction();
        let redactions_added_or_edited =
            redactions_added_or_modified(&entry.annotations, &annotations);
        let prev_caption = entry.caption.clone();
        let incoming_caption = caption
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
        entry.annotations = annotations;
        // Clear stale pre-redaction VLM caption when redactions are newly added/modified
        // and the caller sent back the unchanged previous caption, while preserving
        // a newly edited user caption.
        entry.caption = if redactions_added_or_edited && incoming_caption == prev_caption {
            None
        } else {
            incoming_caption
        };
        entry.pinned = true;
        if entry.status != ScreenshotStatus::Promoted {
            self.promote_entry_file(&conversation_id, entry)?;
        }
        if redactions_changed {
            let rec_dir = self.recording_dir(&conversation_id);
            let refreshed_ocr = if ocr_enabled {
                resolve_safe_recording_path(&rec_dir, &entry.relative_path)
                    .ok()
                    .and_then(|p| fs::read(p).ok())
                    .and_then(|raw| {
                        if entry.annotations.has_redaction() {
                            flatten_annotated_jpeg(&raw, &entry.annotations, None, 92).ok()
                        } else {
                            Some(raw)
                        }
                    })
                    .and_then(|img_bytes| {
                        voxi_screen_capture::ocr::recognize_text_from_jpeg(&img_bytes)
                            .ok()
                            .flatten()
                    })
            } else {
                None
            };
            // Always clear stale pre-redaction OCR text if OCR is off or flattening/OCR fails.
            entry.ocr_text = refreshed_ocr;
        }
        let doc = ScreenshotsV1::new(conv_id, entries);
        self.save_screenshots_doc(&conversation_id, &doc)?;
        Ok(self.emit_current())
    }

    pub fn set_screenshot_status(
        &self,
        conversation_id: String,
        screenshot_id: String,
        status: ScreenshotStatus,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let mut entries = self.load_screenshots(&conversation_id);
        let Some(entry) = entries.iter_mut().find(|s| s.id == screenshot_id) else {
            return Err("Screenshot not found".to_owned());
        };
        match status {
            ScreenshotStatus::Promoted => {
                entry.pinned = true;
                self.promote_entry_file(&conversation_id, entry)?;
            }
            ScreenshotStatus::Filmstrip => {
                entry.pinned = false;
                entry.status = ScreenshotStatus::Filmstrip;
            }
            ScreenshotStatus::Dismissed => {
                entry.pinned = false;
                entry.status = ScreenshotStatus::Dismissed;
            }
        }
        let doc = ScreenshotsV1::new(conv_id, entries);
        self.save_screenshots_doc(&conversation_id, &doc)?;
        self.refresh_recording_storage_bytes(&conversation_id);
        Ok(self.emit_current())
    }

    pub fn delete_screenshot(
        &self,
        conversation_id: String,
        screenshot_id: String,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let mut entries = self.load_screenshots(&conversation_id);
        let Some(pos) = entries.iter().position(|s| s.id == screenshot_id) else {
            return Err("Screenshot not found".to_owned());
        };
        let removed = entries.remove(pos);

        let rec_dir = self.recording_dir(&conversation_id);
        let remove_rel = |rel: &str| {
            if let Ok(target) = resolve_safe_recording_path(&rec_dir, rel) {
                if target.is_file() {
                    let _ = fs::remove_file(&target);
                }
            }
        };
        remove_rel(&removed.relative_path);
        if let Some(ref film_rel) = removed.filmstrip_path {
            remove_rel(film_rel);
        }

        let doc = ScreenshotsV1::new(conv_id, entries);
        self.save_screenshots_doc(&conversation_id, &doc)?;
        self.refresh_recording_storage_bytes(&conversation_id);
        Ok(self.emit_current())
    }

    pub fn flattened_screenshot_rgba(
        &self,
        conversation_id: &str,
        screenshot_id: &str,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        ConversationId::parse(conversation_id).map_err(|e| e.to_string())?;
        let entries = self.load_screenshots(conversation_id);
        let entry = entries
            .into_iter()
            .find(|s| s.id == screenshot_id)
            .ok_or_else(|| "Screenshot not found".to_owned())?;
        let rec_dir = self.recording_dir(conversation_id);
        let img_path = resolve_safe_recording_path(&rec_dir, &entry.relative_path)?;
        let bytes = fs::read(&img_path).map_err(|e| format!("Read screenshot image: {e}"))?;
        flatten_annotated_image(&bytes, &entry.annotations, None)
    }

    pub fn live_screenshot_context(
        &self,
        conversation_id: &str,
        screenshot_id: &str,
    ) -> Result<(ScreenshotEntry, Option<String>, String), String> {
        ConversationId::parse(conversation_id).map_err(|e| e.to_string())?;
        let entry = self
            .get_live_screenshot_entry(conversation_id, screenshot_id)
            .ok_or_else(|| "Screenshot not found".to_owned())?;
        let audio_base_url = self
            .audio_server
            .as_ref()
            .map(|server| server.base_url().to_owned());
        let ui_language = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();
        Ok((entry, audio_base_url, ui_language))
    }

    pub fn analyze_screenshot_visual(
        &self,
        conversation_id: String,
        screenshot_id: String,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.ensure_managed_llama_running(&mut settings.ai, settings.backend)?;

        let rec_dir = self.recording_dir(&conversation_id);
        let entry = self
            .load_screenshots(&conversation_id)
            .into_iter()
            .find(|s| s.id == screenshot_id)
            .ok_or_else(|| "Screenshot not found".to_owned())?;
        let img_path = resolve_safe_recording_path(&rec_dir, &entry.relative_path)?;
        let raw_bytes = fs::read(&img_path).map_err(|e| format!("Read screenshot image: {e}"))?;
        // Always bake destructive redactions + annotations before any VLM upload.
        let flattened = flatten_annotated_jpeg(&raw_bytes, &entry.annotations, Some(1024), 82)?;
        // Never risk sending stale pre-redaction OCR text alongside a redacted image.
        let ocr_hint = if entry.annotations.has_redaction() {
            ""
        } else {
            entry.ocr_text.as_deref().unwrap_or("")
        };
        let context_hint = [
            entry.app_name.as_deref().unwrap_or(""),
            entry.window_title.as_deref().unwrap_or(""),
            ocr_hint,
        ]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" — ");

        let description = ai::analyze_screenshot_image(
            &settings.ai,
            &flattened,
            &context_hint,
            &settings.ui_language,
        )?;

        // Re-check recording existence and reload screenshots.json after VLM I/O
        // so concurrent annotations/status edits are preserved.
        let still_exists: bool = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM recordings WHERE id = ?1)",
                params![conversation_id],
                |row| row.get(0),
            )
            .unwrap_or(false);
        if !still_exists {
            return Ok(self.emit_current());
        }
        let mut fresh_entries = self.load_screenshots(&conversation_id);
        if let Some(target) = fresh_entries.iter_mut().find(|s| s.id == screenshot_id) {
            if target.annotations != entry.annotations {
                // Annotations (including redactions) changed while VLM I/O was in flight;
                // discard stale caption rather than overwriting post-redaction metadata.
                return Ok(self.emit_current());
            }
            target.caption = Some(description);
            target.pinned = true;
            if target.status != ScreenshotStatus::Promoted {
                self.promote_entry_file(&conversation_id, target)?;
            }
            let doc = ScreenshotsV1::new(conv_id, fresh_entries);
            self.save_screenshots_doc(&conversation_id, &doc)?;
        }
        Ok(self.emit_current())
    }

    pub(super) fn build_visual_context_lines(&self, conversation_id: &str) -> Vec<String> {
        self.load_screenshots(conversation_id)
            .into_iter()
            .filter(|s| s.status == ScreenshotStatus::Promoted || s.pinned)
            .take(12)
            .filter_map(|s| {
                let ts = voxi_whisper::format_timestamp_mm_ss(s.timestamp_ms);
                let title = [
                    s.app_name.as_deref().unwrap_or(""),
                    s.window_title.as_deref().unwrap_or(""),
                ]
                .into_iter()
                .filter(|v| !v.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" — ");
                let snippet: String = s
                    .caption
                    .as_deref()
                    .or(s.ocr_text.as_deref())
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(160)
                    .collect();
                if title.is_empty() && snippet.is_empty() {
                    return None;
                }
                if snippet.is_empty() {
                    Some(format!("[{ts}] {title}"))
                } else if title.is_empty() {
                    Some(format!("[{ts}] {snippet}"))
                } else {
                    Some(format!("[{ts}] {title}: {snippet}"))
                }
            })
            .collect()
    }

    pub(super) fn promote_entry_file(
        &self,
        conversation_id: &str,
        entry: &mut ScreenshotEntry,
    ) -> Result<(), String> {
        let rec_dir = self.recording_dir(conversation_id);
        let shots_dir = rec_dir.join("screenshots");
        fs::create_dir_all(&shots_dir).map_err(|e| e.to_string())?;
        let file_name = Path::new(&entry.relative_path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.jpg", entry.id));
        let dst = shots_dir.join(&file_name);
        let src = resolve_safe_recording_path(&rec_dir, &entry.relative_path)?;
        if src != dst && src.is_file() && !dst.is_file() {
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        }
        entry.relative_path = format!("screenshots/{file_name}");
        entry.status = ScreenshotStatus::Promoted;
        Ok(())
    }

    pub(super) fn finalize_visual_mvp(
        &self,
        conversation_id: ConversationId,
        visual: &CapturedVisualSession,
    ) -> Result<(), String> {
        if visual.frames.is_empty() {
            return Ok(());
        }
        let id_str = conversation_id.to_string();
        let rec_dir = self.recording_dir(&id_str);
        let shots_dir = rec_dir.join("screenshots");
        fs::create_dir_all(&shots_dir).map_err(|e| e.to_string())?;

        let mut entries = Vec::with_capacity(visual.frames.len());
        for frame in &visual.frames {
            let src = visual.spool_dir.join("frames").join(&frame.file_name);
            let dst = shots_dir.join(&frame.file_name);
            if src.is_file() && fs::rename(&src, &dst).is_err() {
                fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            }
            entries.push(spool_frame_to_entry(
                frame,
                format!("screenshots/{}", frame.file_name),
            ));
        }

        let doc = ScreenshotsV1::new(conversation_id, entries);
        self.save_screenshots_doc(&id_str, &doc)
    }

    pub fn align_recording_screenshots(
        &self,
        conversation_id: &str,
        turns: &[TranscriptTurn],
    ) -> Result<(), String> {
        let conv_id = ConversationId::parse(conversation_id).map_err(|e| e.to_string())?;
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .screen_capture
            .clone();
        let vad_markers = self
            .pending_vad_markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(conversation_id)
            .unwrap_or_default();
        let rec_dir = self.recording_dir(conversation_id);
        let Some(aligned) =
            align_and_prune_recording_dir(conv_id, &rec_dir, turns, &vad_markers, &settings)?
        else {
            return Ok(());
        };
        self.save_screenshots_doc(conversation_id, &aligned.screenshots)?;
        self.refresh_recording_storage_bytes(conversation_id);
        let _ = prune_filmstrip_storage(
            &self.data_root.join(RECORDINGS_DIR),
            settings.filmstrip_retention_days,
            settings.disk_budget_mb,
        );
        Ok(())
    }

    pub(super) fn save_screenshots_doc(&self, id: &str, doc: &ScreenshotsV1) -> Result<(), String> {
        ConversationId::parse(id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let json_str = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
        write_file_atomic(&dir.join(SCREENSHOTS_FILE), json_str.as_bytes())?;

        let conn = lock_or_recover(&self.db);
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM screenshots WHERE conversation_id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;

        for item in &doc.items {
            let trigger_str = match item.trigger {
                voxi_domain::ScreenshotTrigger::Auto => "auto",
                voxi_domain::ScreenshotTrigger::Manual => "manual",
            };
            let status_str = match item.status {
                ScreenshotStatus::Promoted => "promoted",
                ScreenshotStatus::Filmstrip => "filmstrip",
                ScreenshotStatus::Dismissed => "dismissed",
            };
            let annotations_json =
                serde_json::to_string(&item.annotations).map_err(|e| e.to_string())?;
            let has_redaction = i32::from(item.annotations.has_redaction());
            tx.execute(
                "INSERT INTO screenshots (
                    id, conversation_id, timestamp_ms, end_timestamp_ms, relative_path, filmstrip_path,
                    width, height, app_name, window_title, trigger, status, score_bps, pinned,
                    caption, ocr_text, linked_turn_index, annotations_json, has_redaction
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                params![
                    item.id,
                    id,
                    item.timestamp_ms as i64,
                    item.end_timestamp_ms as i64,
                    item.relative_path,
                    item.filmstrip_path,
                    item.width as i64,
                    item.height as i64,
                    item.app_name,
                    item.window_title,
                    trigger_str,
                    status_str,
                    i64::from(item.score_bps),
                    i32::from(item.pinned),
                    item.caption,
                    item.ocr_text,
                    item.linked_turn_index.map(i64::from),
                    annotations_json,
                    has_redaction,
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        graph::sync_screenshots_fts(&tx, id, &doc.items)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn load_screenshots(&self, id: &str) -> Vec<ScreenshotEntry> {
        if ConversationId::parse(id).is_err() {
            return Vec::new();
        }
        let path = self.recording_dir(id).join(SCREENSHOTS_FILE);
        if let Ok(bytes) = fs::read(path) {
            if let Ok(doc) = serde_json::from_slice::<ScreenshotsV1>(&bytes) {
                return doc.items;
            }
        }
        Vec::new()
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RecoveredVisualEvent {
    Frame(SpoolVisualFrame),
    Revisit {
        id: String,
        start_ms: u64,
        end_ms: u64,
    },
    Annotate {
        id: String,
        caption: Option<String>,
        annotations: AnnotationsV1,
    },
}

pub(super) fn load_recovered_visual_session(spool_dir: &Path) -> Option<CapturedVisualSession> {
    let events_path = spool_dir.join("events.jsonl");
    let raw = fs::read_to_string(&events_path).ok()?;
    let frames_dir = spool_dir.join("frames");
    let mut frames: Vec<SpoolVisualFrame> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<RecoveredVisualEvent>(trimmed) else {
            continue;
        };
        match ev {
            RecoveredVisualEvent::Frame(frame) => {
                let mut comps = Path::new(&frame.file_name).components();
                let valid_name =
                    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none();
                if valid_name && frames_dir.join(&frame.file_name).is_file() {
                    frames.push(frame);
                }
            }
            RecoveredVisualEvent::Revisit {
                id,
                start_ms,
                end_ms,
            } => {
                if let Some(frame) = frames.iter_mut().find(|f| f.id == id) {
                    frame.end_timestamp_ms = frame.end_timestamp_ms.max(end_ms);
                    frame
                        .intervals
                        .push(voxi_domain::ScreenshotInterval { start_ms, end_ms });
                }
            }
            RecoveredVisualEvent::Annotate {
                id,
                caption,
                annotations,
            } => {
                if let Some(frame) = frames.iter_mut().find(|f| f.id == id) {
                    frame.caption = caption;
                    frame.annotations = annotations;
                    frame.pinned = true;
                }
            }
        }
    }
    if frames.is_empty() {
        return None;
    }
    Some(CapturedVisualSession {
        spool_dir: spool_dir.to_path_buf(),
        frames,
        vad_markers: Vec::new(),
    })
}

pub(super) fn spool_frame_to_entry(
    frame: &SpoolVisualFrame,
    relative_path: String,
) -> ScreenshotEntry {
    ScreenshotEntry {
        id: frame.id.clone(),
        timestamp_ms: frame.timestamp_ms,
        end_timestamp_ms: frame.end_timestamp_ms,
        intervals: frame.intervals.clone(),
        relative_path,
        filmstrip_path: None,
        width: frame.width,
        height: frame.height,
        app_name: frame.app_name.clone(),
        window_title: frame.window_title.clone(),
        trigger: frame.trigger,
        status: ScreenshotStatus::Promoted,
        score_bps: if frame.trigger == voxi_domain::ScreenshotTrigger::Manual || frame.pinned {
            10_000
        } else {
            7_500
        },
        pinned: frame.pinned,
        caption: frame.caption.clone(),
        ocr_text: None,
        linked_turn_index: None,
        annotations: frame.annotations.clone(),
    }
}

fn redaction_items(annotations: &AnnotationsV1) -> Vec<&voxi_domain::AnnotationItem> {
    annotations
        .items
        .iter()
        .filter(|item| matches!(item, voxi_domain::AnnotationItem::Redact { .. }))
        .collect()
}

fn redactions_added_or_modified(prev: &AnnotationsV1, next: &AnnotationsV1) -> bool {
    let next_redacts = redaction_items(next);
    if next_redacts.is_empty() {
        return false;
    }
    redaction_items(prev) != next_redacts
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxi_domain::{AnnotationItem, RedactStyle, ScreenshotTrigger};

    #[test]
    fn redactions_clear_stale_caption_but_keep_explicit_new_user_caption() {
        let dir = std::env::temp_dir().join(format!(
            "voxi-screenshot-redact-caption-test-{}",
            ConversationId::new()
        ));
        let backend = AppBackend::open(dir.clone(), Arc::new(NullEmitter)).unwrap();
        let conv_id = ConversationId::new();
        let id_str = conv_id.to_string();
        let shots_dir = backend.recording_dir(&id_str).join("screenshots");
        fs::create_dir_all(&shots_dir).unwrap();
        fs::write(shots_dir.join("shot-1.jpg"), b"not-a-jpeg").unwrap();
        backend
            .upsert_recording_row(
                &id_str,
                "Call",
                1_700_000_000_000,
                10_000,
                "ready",
                10,
                None,
            )
            .unwrap();

        let entry = ScreenshotEntry {
            id: "shot-1".to_owned(),
            timestamp_ms: 1_000,
            end_timestamp_ms: 2_000,
            intervals: Vec::new(),
            relative_path: "screenshots/shot-1.jpg".to_owned(),
            filmstrip_path: None,
            width: 100,
            height: 100,
            app_name: Some("Browser".to_owned()),
            window_title: Some("Secrets".to_owned()),
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 10_000,
            pinned: true,
            caption: Some("Shows API key sk-secret-123".to_owned()),
            ocr_text: Some("sk-secret-123".to_owned()),
            linked_turn_index: None,
            annotations: AnnotationsV1::default(),
        };
        backend
            .save_screenshots_doc(&id_str, &ScreenshotsV1::new(conv_id, vec![entry]))
            .unwrap();

        // Adding a redaction while sending back the pre-filled stale caption clears both caption and stale OCR.
        let redacted = AnnotationsV1 {
            schema_version: 1,
            items: vec![AnnotationItem::Redact {
                id: "r1".to_owned(),
                x: 0.1,
                y: 0.1,
                w: 0.5,
                h: 0.2,
                style: RedactStyle::Solid,
            }],
        };
        backend
            .update_screenshot_annotations(
                id_str.clone(),
                "shot-1".to_owned(),
                redacted.clone(),
                Some("Shows API key sk-secret-123".to_owned()),
            )
            .unwrap();
        let after_redact = backend.load_screenshots(&id_str);
        assert_eq!(after_redact[0].caption, None);
        assert_eq!(after_redact[0].ocr_text, None);

        // User adds an explicit safe caption alongside an edited redaction -> preserved.
        let redacted_v2 = AnnotationsV1 {
            schema_version: 1,
            items: vec![AnnotationItem::Redact {
                id: "r1".to_owned(),
                x: 0.1,
                y: 0.1,
                w: 0.6,
                h: 0.2,
                style: RedactStyle::Pixelate,
            }],
        };
        backend
            .update_screenshot_annotations(
                id_str.clone(),
                "shot-1".to_owned(),
                redacted_v2.clone(),
                Some("Sanitized settings screen".to_owned()),
            )
            .unwrap();
        let after_user_caption = backend.load_screenshots(&id_str);
        assert_eq!(
            after_user_caption[0].caption.as_deref(),
            Some("Sanitized settings screen")
        );

        // Adding a non-redaction annotation while redactions are unchanged keeps the caption.
        let mut with_arrow = redacted_v2;
        with_arrow.items.push(AnnotationItem::Arrow {
            id: "a1".to_owned(),
            x1: 0.2,
            y1: 0.2,
            x2: 0.4,
            y2: 0.4,
            color: "#ff6b00".to_owned(),
            stroke_width: 2.0,
        });
        backend
            .update_screenshot_annotations(
                id_str.clone(),
                "shot-1".to_owned(),
                with_arrow,
                Some("Sanitized settings screen".to_owned()),
            )
            .unwrap();
        let after_arrow = backend.load_screenshots(&id_str);
        assert_eq!(
            after_arrow[0].caption.as_deref(),
            Some("Sanitized settings screen")
        );

        backend.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}

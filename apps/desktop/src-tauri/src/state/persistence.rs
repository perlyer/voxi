use std::{
    fs::{self},
    path::PathBuf,
    sync::{atomic::Ordering, PoisonError},
};

use rusqlite::{params, OptionalExtension};
use voxi_domain::{
    AnalysisNoteV1, AnalysisNotesV1, AnalysisV1, ConversationId, ScreenshotStatus, ScreenshotsV1,
    TranscriptTurn,
};
use voxi_whisper::{path_size_bytes, render_json, render_markdown, AsrEngine, ModelId};

use super::{types::*, *};
use crate::{
    ai::{self},
    graph::{self},
    platform,
};

impl AppBackend {
    pub(super) fn invalidate_recordings_cache(&self) {
        self.recordings_cache_dirty.store(true, Ordering::Release);
    }

    pub(super) fn recording_dir(&self, id: &str) -> PathBuf {
        self.data_root.join(RECORDINGS_DIR).join(id)
    }

    pub(super) fn save_transcript_files(
        &self,
        id: &str,
        title: &str,
        turns: &[TranscriptTurn],
        run_hook: bool,
    ) -> Result<(), String> {
        let conv_id = ConversationId::parse(id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let json_str = render_json(conv_id, turns).map_err(|e| e.to_string())?;
        let md_str = render_markdown(title, turns);

        write_file_atomic(&dir.join("transcript.json"), json_str.as_bytes())?;
        write_file_atomic(&dir.join("transcript.md"), md_str.as_bytes())?;
        {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = graph::index_conversation_transcript(&conn, id, title, turns);
        }
        if !run_hook {
            return Ok(());
        }
        let (hook_enabled, hook_path, webhooks) = {
            let s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
            (
                s.post_transcription_hook_enabled,
                s.post_transcription_hook_path.clone(),
                s.webhooks.clone(),
            )
        };
        if !webhooks.is_empty() && !turns.is_empty() {
            let payload = self.build_webhook_payload(
                "transcription_ready",
                id,
                title,
                None,
                Vec::new(),
                None,
                Some(turns),
            );
            crate::webhooks::dispatch_webhooks(
                webhooks,
                crate::settings_store::WebhookTrigger::Transcription,
                payload,
            );
        }
        if hook_enabled && !turns.is_empty() {
            let data_root = self.data_root.clone();
            let payload = serde_json::json!({
                "conversation_id": id,
                "title": title,
                "markdown_path": dir.join("transcript.md").display().to_string(),
                "json_path": dir.join("transcript.json").display().to_string(),
                "markdown": render_markdown(title, turns),
                "turns": turns,
            })
            .to_string();
            let _ = std::thread::Builder::new()
                .name("voxi-post-hook".to_owned())
                .spawn(move || {
                    let _ = platform::run_post_transcription_hook(
                        &data_root,
                        hook_path.as_deref(),
                        &payload,
                    );
                });
        }
        Ok(())
    }

    pub(super) fn load_turns(&self, id: &str) -> Vec<TranscriptTurn> {
        load_turns_from_dir(&self.data_root.join(RECORDINGS_DIR), id)
    }

    pub(super) fn refresh_recording_storage_bytes(&self, id: &str) {
        let dir = self.recording_dir(id);
        let bytes = path_size_bytes(&dir.join("microphone.flac"))
            + path_size_bytes(&dir.join("system.flac"))
            + path_size_bytes(&dir.join("screenshots"))
            + path_size_bytes(&dir.join("filmstrip"));
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute(
                "UPDATE recordings SET storage_bytes = ?1 WHERE id = ?2",
                params![bytes as i64, id],
            );
        }
    }

    pub(super) fn save_analysis_files(
        &self,
        id: &str,
        analysis: &AnalysisV1,
        ui_language: &str,
    ) -> Result<(), String> {
        ConversationId::parse(id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let json_str = serde_json::to_string_pretty(analysis).map_err(|e| e.to_string())?;
        let md_str = ai::render_analysis_markdown(analysis, ui_language);

        write_file_atomic(&dir.join("analysis.json"), json_str.as_bytes())?;
        write_file_atomic(&dir.join("analysis.md"), md_str.as_bytes())?;
        Ok(())
    }

    pub(super) fn load_notes(&self, id: &str) -> Vec<AnalysisNoteV1> {
        if ConversationId::parse(id).is_err() {
            return Vec::new();
        }
        let path = self.recording_dir(id).join(NOTES_FILE);
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AnalysisNotesV1>(&bytes).ok())
            .map(|doc| doc.items)
            .unwrap_or_default()
    }

    pub(super) fn save_notes_doc(&self, id: &str, doc: &AnalysisNotesV1) -> Result<(), String> {
        ConversationId::parse(id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(id);
        let notes_dir = dir.join(NOTES_DIR);
        fs::create_dir_all(&notes_dir).map_err(|e| e.to_string())?;

        for note in &doc.items {
            let fname = ai::sanitize_template_filename(&note.filename, &note.id);
            let md_path = notes_dir.join(fname);
            write_file_atomic(&md_path, note.markdown.as_bytes())?;
        }

        let json_str = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
        write_file_atomic(&dir.join(NOTES_FILE), json_str.as_bytes())?;
        Ok(())
    }

    pub(super) fn load_analysis(&self, id: &str) -> Option<AnalysisV1> {
        if ConversationId::parse(id).is_err() {
            return None;
        }
        let from_db = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT payload_json FROM analyses WHERE conversation_id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<AnalysisV1>(&raw).ok());
        if from_db.is_some() {
            return from_db;
        }
        let path = self.recording_dir(id).join("analysis.json");
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AnalysisV1>(&bytes).ok())
    }

    pub(super) fn get_recording_title(&self, id: &str) -> Option<String> {
        self.db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT title FROM recordings WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    pub(super) fn load_user_notes(&self, id: &str) -> String {
        if ConversationId::parse(id).is_err() {
            return String::new();
        }
        let from_db: Option<String> = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT user_notes FROM recordings WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten();
        if let Some(text) = from_db {
            if !text.trim().is_empty() {
                return text;
            }
        }
        let path = self.recording_dir(id).join("memo.md");
        fs::read_to_string(path).unwrap_or_default()
    }

    pub(super) fn load_attendees(&self, id: &str) -> Vec<crate::calendar::CalendarAttendee> {
        if ConversationId::parse(id).is_err() {
            return Vec::new();
        }
        let raw: Option<String> = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT attendees_json FROM recordings WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten();
        raw.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub(super) fn upsert_person(&self, name: &str, email: Option<&str>) {
        let clean = name.trim();
        if clean.is_empty() || clean.len() > 120 {
            return;
        }
        let lower = clean.to_lowercase();
        if matches!(
            lower.as_str(),
            "you" | "other" | "вы" | "собеседник" | "speaker" | "аудио" | "audio"
        ) || lower.starts_with("speaker ")
            || lower.starts_with("собеседник ")
        {
            return;
        }
        let conn = lock_or_recover(&self.db);
        let _ = conn.execute(
            "INSERT INTO people (name, email, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET
               email = COALESCE(excluded.email, people.email),
               updated_at_ms = excluded.updated_at_ms",
            params![clean, email.filter(|e| !e.trim().is_empty()), now_unix_ms()],
        );
    }

    pub fn list_people(&self) -> Vec<crate::calendar::CalendarAttendee> {
        let conn = lock_or_recover(&self.db);
        let mut out = Vec::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT name, email FROM people ORDER BY updated_at_ms DESC LIMIT 200")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(crate::calendar::CalendarAttendee {
                    name: r.get::<_, String>(0)?,
                    email: r.get::<_, Option<String>>(1)?,
                })
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }

    pub fn delete_person(&self, name: &str) -> Result<(), String> {
        let conn = lock_or_recover(&self.db);
        conn.execute("DELETE FROM people WHERE name = ?1", params![name.trim()])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_webhook_payload(
        &self,
        event: &str,
        id: &str,
        title: &str,
        summary: Option<String>,
        action_items: Vec<voxi_domain::AnalysisActionItem>,
        notes_markdown: Option<String>,
        turns: Option<&[TranscriptTurn]>,
    ) -> crate::webhooks::WebhookPayload {
        let (created_at_ms, duration_ms, project) = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT created_at_ms, duration_ms, project_id FROM recordings WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .unwrap_or((now_unix_ms(), 0, None));
        let transcript_excerpt = turns.map(|list| {
            list.iter()
                .take(40)
                .map(|t| format!("{}: {}", t.speaker, t.text))
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .take(4_000)
                .collect::<String>()
        });
        let user_notes = {
            let memo = self.load_user_notes(id);
            (!memo.trim().is_empty()).then_some(memo)
        };
        crate::webhooks::WebhookPayload {
            event: event.to_owned(),
            conversation_id: id.to_owned(),
            title: title.to_owned(),
            created_at: crate::storage_io::format_ymd_utc(created_at_ms),
            created_at_ms,
            duration_ms,
            project,
            summary,
            action_items,
            user_notes,
            notes_markdown,
            transcript_excerpt,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn upsert_recording_row(
        &self,
        id: &str,
        title: &str,
        created_at_ms: i64,
        duration_ms: u64,
        status: &str,
        storage_bytes: u64,
        error_message: Option<&str>,
    ) -> Result<(), String> {
        self.db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .execute(
                "INSERT INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, error_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    created_at_ms = excluded.created_at_ms,
                    duration_ms = excluded.duration_ms,
                    status = excluded.status,
                    storage_bytes = excluded.storage_bytes,
                    error_message = excluded.error_message",
                params![
                    id,
                    title,
                    created_at_ms,
                    duration_ms as i64,
                    status,
                    storage_bytes as i64,
                    error_message
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn update_recording_status(
        &self,
        id: &str,
        status: &str,
        error_message: Option<&str>,
    ) -> Result<(), String> {
        self.db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .execute(
                "UPDATE recordings SET status = ?1, error_message = ?2 WHERE id = ?3",
                params![status, error_message, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn list_recordings(&self) -> Vec<RecordingSummary> {
        struct RawRow {
            id: String,
            title: Option<String>,
            created_at_ms: i64,
            duration_ms: i64,
            status: String,
            storage_bytes: i64,
            error_message: Option<String>,
            has_analysis: bool,
            project_id: Option<String>,
            has_user_notes_db: bool,
        }

        let raw_rows: Vec<RawRow> = {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let Ok(mut stmt) = conn.prepare(
                "SELECT r.id, r.title, r.created_at_ms, r.duration_ms, r.status, r.storage_bytes, r.error_message,
                        EXISTS(SELECT 1 FROM analyses a WHERE a.conversation_id = r.id) AS has_analysis,
                        r.project_id,
                        CASE WHEN r.user_notes IS NOT NULL AND length(trim(r.user_notes)) > 0 THEN 1 ELSE 0 END AS has_notes
                 FROM recordings r ORDER BY r.created_at_ms DESC LIMIT 200",
            ) else {
                return Vec::new();
            };
            let rows = stmt
                .query_map([], |row| {
                    Ok(RawRow {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at_ms: row.get(2)?,
                        duration_ms: row.get(3)?,
                        status: row.get(4)?,
                        storage_bytes: row.get(5)?,
                        error_message: row.get(6)?,
                        has_analysis: row.get(7)?,
                        project_id: row.get(8)?,
                        has_user_notes_db: row.get::<_, i64>(9)? != 0,
                    })
                })
                .ok();
            match rows {
                Some(iter) => iter.filter_map(Result::ok).collect(),
                None => Vec::new(),
            }
        };

        let untitled = if lock_or_recover(&self.settings)
            .ui_language
            .eq_ignore_ascii_case("en")
        {
            "Recording"
        } else {
            "Запись"
        };
        raw_rows
            .into_iter()
            .map(|row| {
                let dir = self.recording_dir(&row.id);
                let has_transcript = dir.join("transcript.json").exists();
                let has_analysis_file = row.has_analysis
                    || dir.join("analysis.json").exists()
                    || notes_json_has_entries(&dir);
                let has_user_notes = row.has_user_notes_db
                    || fs::metadata(dir.join("memo.md")).is_ok_and(|m| m.is_file() && m.len() > 0);
                RecordingSummary {
                    conversation_id: row.id,
                    title: row.title.unwrap_or_else(|| untitled.to_owned()),
                    created_at_ms: row.created_at_ms,
                    duration_ms: row.duration_ms.max(0) as u64,
                    status: row.status,
                    storage_bytes: row.storage_bytes.max(0) as u64,
                    has_transcript,
                    has_analysis: has_analysis_file,
                    project_id: row.project_id,
                    has_user_notes,
                    error_message: row.error_message,
                }
            })
            .collect()
    }

    pub(super) fn format_local_time_hh_mm(&self, unix_ms: i64) -> String {
        let local_hh_mm: Option<String> = self
            .db
            .lock()
            .ok()
            .and_then(|conn| {
                conn.query_row(
                    "SELECT strftime('%H:%M', ?1 / 1000.0, 'unixepoch', 'localtime')",
                    params![unix_ms],
                    |row| row.get::<_, String>(0),
                )
                .ok()
            })
            .filter(|s| s.len() == 5);
        local_hh_mm.unwrap_or_else(|| format_utc_time(unix_ms))
    }

    pub(super) fn default_recording_title(&self, created_at_ms: i64, ui_language: &str) -> String {
        let hh_mm = self.format_local_time_hh_mm(created_at_ms);
        if ui_language.eq_ignore_ascii_case("en") {
            format!("Recording {hh_mm}")
        } else {
            format!("Запись {hh_mm}")
        }
    }

    pub fn list_storage_items(&self) -> Vec<StorageItem> {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut items = Vec::new();

        for model in self.assets.installed_models() {
            let bytes = self.assets.model_size_bytes(model);
            if bytes > 0 {
                items.push(StorageItem {
                    id: format!("model:{}", model.id_str()),
                    kind: "model".to_owned(),
                    label: model.spec().display_name.to_owned(),
                    bytes,
                    active: settings.model_id == model,
                });
            }
        }

        for diar_id in self.assets.installed_diarization_models() {
            let bytes = self.assets.diarization_model_size_bytes(&diar_id);
            if bytes > 0 {
                let label = voxi_whisper::find_diarization_model(&diar_id)
                    .map(|m| m.display_name.to_owned())
                    .unwrap_or_else(|| diar_id.clone());
                let active = settings.diarization.segmentation_model_id == diar_id
                    || settings.diarization.embedding_model_id == diar_id;
                items.push(StorageItem {
                    id: format!("diarization:{diar_id}"),
                    kind: "model".to_owned(),
                    label,
                    bytes,
                    active,
                });
            }
        }

        let whisper_bytes = path_size_bytes(&self.assets.managed_whisper_engine_dir());
        if whisper_bytes > 0 {
            items.push(StorageItem {
                id: "engine:whisper".to_owned(),
                kind: "engine".to_owned(),
                label: "whisper.cpp".to_owned(),
                bytes: whisper_bytes,
                active: settings.asr_engine == AsrEngine::Whisper,
            });
        }

        let sherpa_bytes = path_size_bytes(&self.assets.managed_sherpa_engine_dir());
        if sherpa_bytes > 0 {
            items.push(StorageItem {
                id: "engine:sherpa".to_owned(),
                kind: "engine".to_owned(),
                label: "sherpa-onnx (GigaAM)".to_owned(),
                bytes: sherpa_bytes,
                active: settings.asr_engine == AsrEngine::GigaAm,
            });
        }

        let spool_bytes = if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            path_size_bytes(&self.data_root.join(SPOOL_DIR))
                + path_size_bytes(&self.data_root.join(SPOOL_VISUAL_DIR))
        } else {
            0
        };
        let cache_bytes = spool_bytes + self.assets.part_files_size_bytes();
        if cache_bytes > 0 {
            items.push(StorageItem {
                id: "cache:spool".to_owned(),
                kind: "cache".to_owned(),
                label: "Temp cache & spool".to_owned(),
                bytes: cache_bytes,
                active: false,
            });
        }

        let filmstrip_bytes: u64 = fs::read_dir(self.data_root.join(RECORDINGS_DIR))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| path_size_bytes(&entry.path().join("filmstrip")))
            .sum();
        if filmstrip_bytes > 0 {
            items.push(StorageItem {
                id: "cache:filmstrip".to_owned(),
                kind: "cache".to_owned(),
                label: "Screen filmstrip cache".to_owned(),
                bytes: filmstrip_bytes,
                active: false,
            });
        }

        items
    }

    pub fn delete_storage_items(&self, item_ids: Vec<String>) -> Result<DesktopViewState, String> {
        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Stop active recording before cleaning storage".to_owned());
        }
        if self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Wait for transcription to finish before cleaning storage".to_owned());
        }
        if self
            .download_progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Cancel active downloads before cleaning storage".to_owned());
        }

        enum CleanupTarget {
            Model(ModelId),
            DiarizationModel(String),
            WhisperEngine,
            SherpaEngine,
            TempCache,
            FilmstripCache,
        }

        let mut targets = Vec::with_capacity(item_ids.len());
        for raw_id in &item_ids {
            let trimmed = raw_id.trim();
            if let Some(model_str) = trimmed.strip_prefix("model:") {
                let model = ModelId::from_id_str(model_str)
                    .ok_or_else(|| format!("Unknown model id: {trimmed}"))?;
                targets.push(CleanupTarget::Model(model));
            } else if let Some(diar_id) = trimmed.strip_prefix("diarization:") {
                if voxi_whisper::find_diarization_model(diar_id).is_none() {
                    return Err(format!("Unknown diarization model id: {trimmed}"));
                }
                targets.push(CleanupTarget::DiarizationModel(diar_id.to_owned()));
            } else if trimmed == "engine:whisper" {
                targets.push(CleanupTarget::WhisperEngine);
            } else if trimmed == "engine:sherpa" {
                targets.push(CleanupTarget::SherpaEngine);
            } else if trimmed == "cache:spool" {
                targets.push(CleanupTarget::TempCache);
            } else if trimmed == "cache:filmstrip" {
                targets.push(CleanupTarget::FilmstripCache);
            } else {
                return Err(format!("Unknown storage item id: {trimmed}"));
            }
        }

        self.server_manager.stop();
        self.universal_manager.unload();

        let mut removed_models: Vec<ModelId> = Vec::new();

        for target in targets {
            match target {
                CleanupTarget::Model(model) => {
                    self.assets
                        .remove_model(model)
                        .map_err(|e| format!("Failed to delete model {}: {e}", model.id_str()))?;
                    removed_models.push(model);
                }
                CleanupTarget::DiarizationModel(diar_id) => {
                    self.assets
                        .remove_diarization_model(&diar_id)
                        .map_err(|e| {
                            format!("Failed to delete diarization model {diar_id}: {e}")
                        })?;
                }
                CleanupTarget::WhisperEngine => {
                    self.assets
                        .remove_managed_whisper_engine()
                        .map_err(|e| format!("Failed to remove whisper.cpp engine: {e}"))?;
                }
                CleanupTarget::SherpaEngine => {
                    self.assets
                        .remove_managed_sherpa_engine()
                        .map_err(|e| format!("Failed to remove sherpa-onnx engine: {e}"))?;
                }
                CleanupTarget::TempCache => {
                    let spool_dir = self.data_root.join(SPOOL_DIR);
                    if spool_dir.exists() {
                        fs::remove_dir_all(&spool_dir)
                            .map_err(|e| format!("Failed to clean spool dir: {e}"))?;
                    }
                    fs::create_dir_all(&spool_dir).map_err(|e| e.to_string())?;
                    let visual_dir = self.data_root.join(SPOOL_VISUAL_DIR);
                    if visual_dir.exists() {
                        fs::remove_dir_all(&visual_dir)
                            .map_err(|e| format!("Failed to clean visual spool dir: {e}"))?;
                    }
                    fs::create_dir_all(&visual_dir).map_err(|e| e.to_string())?;
                    self.assets
                        .remove_part_files()
                        .map_err(|e| format!("Failed to clean partial files: {e}"))?;
                }
                CleanupTarget::FilmstripCache => {
                    if let Ok(entries) = fs::read_dir(self.data_root.join(RECORDINGS_DIR)) {
                        for entry in entries.filter_map(Result::ok) {
                            let film = entry.path().join("filmstrip");
                            if film.is_dir() {
                                let _ = fs::remove_dir_all(&film);
                            }
                            if let Some(id_str) = entry.file_name().to_str() {
                                if let Ok(conv_id) = ConversationId::parse(id_str) {
                                    let mut shots = self.load_screenshots(id_str);
                                    let before_len = shots.len();
                                    let mut touched = false;
                                    // Drop orphaned filmstrip-only entries whose files were just deleted,
                                    // and clear filmstrip_path on retained promoted entries.
                                    shots.retain(|shot| {
                                        shot.status != ScreenshotStatus::Filmstrip
                                            && !shot.relative_path.starts_with("filmstrip/")
                                    });
                                    if shots.len() != before_len {
                                        touched = true;
                                    }
                                    for shot in &mut shots {
                                        if shot.filmstrip_path.is_some() {
                                            shot.filmstrip_path = None;
                                            touched = true;
                                        }
                                    }
                                    if touched {
                                        let doc = ScreenshotsV1::new(conv_id, shots);
                                        let _ = self.save_screenshots_doc(id_str, &doc);
                                    }
                                }
                                self.refresh_recording_storage_bytes(id_str);
                            }
                        }
                    }
                }
            }
        }

        if !removed_models.is_empty() {
            let installed = self.assets.installed_models();
            return self.mutate_settings(|s| {
                let mut active_removed = false;
                for model in &removed_models {
                    s.engine_models.retain(|_, selected| selected != model);
                    if s.model_id == *model {
                        active_removed = true;
                    }
                }
                if active_removed {
                    if let Some(fallback) = installed
                        .iter()
                        .copied()
                        .find(|m| m.engine() == s.asr_engine)
                    {
                        s.model_id = fallback;
                    }
                }
            });
        }

        Ok(self.refresh_preflight())
    }
}

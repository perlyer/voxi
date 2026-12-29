use std::{
    fs::{self},
    path::PathBuf,
    sync::PoisonError,
};

use rusqlite::params;
use voxi_domain::ConversationId;
use voxi_whisper::render_markdown;

use super::{types::*, *};
use crate::{
    ai::{self, AiProvider},
    graph::{self},
    llama::{self},
    platform,
};

impl AppBackend {
    pub fn refresh_preflight(&self) -> DesktopViewState {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let preflight = self.assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        *self
            .cached_preflight
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = preflight;
        *self
            .cached_llama_bin
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            llama::find_llama_server_binary(&self.data_root);
        self.invalidate_recordings_cache();
        self.emit_current()
    }

    pub fn select_recording(&self, conversation_id: String) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        self.prewarm_audio(&conversation_id);
        *self
            .selected_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(conversation_id);
        Ok(self.emit_current())
    }

    pub fn rename_recording(
        &self,
        conversation_id: String,
        title: Option<String>,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let cleaned = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(200).collect::<String>());
        let final_title = cleaned.unwrap_or_else(|| "Без названия".to_owned());
        {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            conn.execute(
                "UPDATE recordings SET title = ?1 WHERE id = ?2",
                params![final_title, conversation_id],
            )
            .map_err(|e| e.to_string())?;
            let _ = graph::update_conversation_title(&conn, &conversation_id, &final_title);
        }
        // Keep the leading `# Title` line in transcript.md synced with renames.
        let md_path = self.recording_dir(&conversation_id).join("transcript.md");
        if let Ok(existing_md) = fs::read_to_string(&md_path) {
            let updated_md = if existing_md.starts_with("# ") {
                if let Some(newline_pos) = existing_md.find('\n') {
                    format!("# {final_title}{}", &existing_md[newline_pos..])
                } else {
                    format!("# {final_title}\n")
                }
            } else {
                existing_md
            };
            let _ = write_file_atomic(&md_path, updated_md.as_bytes());
        }
        self.invalidate_recordings_cache();
        Ok(self.emit_current())
    }

    pub fn delete_recording(&self, conversation_id: String) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|ctx| ctx.conversation_id.to_string() == conversation_id)
        {
            return Err("Cannot delete an active recording".to_owned());
        }
        if self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|p| p.conversation_id == conversation_id)
        {
            return Err("Wait for transcription to finish before deleting".to_owned());
        }
        if self
            .analyzing_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(conversation_id.as_str())
        {
            return Err("Wait for AI analysis to finish before deleting".to_owned());
        }
        if self
            .batch_progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Wait for batch AI analysis to finish before deleting".to_owned());
        }
        {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            graph::remove_conversation(&tx, &conversation_id)?;
            tx.execute(
                "DELETE FROM analyses WHERE conversation_id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM screenshots WHERE conversation_id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM recordings WHERE id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_dir_all(self.recording_dir(&conversation_id));
        let _ = fs::remove_dir_all(self.data_root.join(SPOOL_DIR).join(&conversation_id));
        let _ = fs::remove_dir_all(self.data_root.join(SPOOL_VISUAL_DIR).join(&conversation_id));
        let _ = fs::remove_dir_all(self.data_root.join("audio-cache").join(&conversation_id));

        let next_selected = {
            let sel = self
                .selected_id
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            sel.as_deref() == Some(conversation_id.as_str())
        };
        if next_selected {
            let fallback = self
                .list_recordings()
                .into_iter()
                .next()
                .map(|r| r.conversation_id);
            *self
                .selected_id
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = fallback;
        }
        self.invalidate_recordings_cache();
        Ok(self.emit_current())
    }

    pub fn update_user_notes(
        &self,
        conversation_id: String,
        markdown: String,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let bounded: String = markdown.chars().take(128_000).collect();
        let rec_dir = self.recording_dir(&conversation_id);
        if !rec_dir.is_dir() {
            return Err("Recording folder does not exist".to_owned());
        }
        write_file_atomic(&rec_dir.join("memo.md"), bounded.as_bytes())?;
        {
            let conn = lock_or_recover(&self.db);
            conn.execute(
                "UPDATE recordings SET user_notes = ?1 WHERE id = ?2",
                params![&bounded, &conversation_id],
            )
            .map_err(|e| e.to_string())?;
            let _ = graph::sync_memo_fts(&conn, &conversation_id, &bounded);
        }
        self.invalidate_recordings_cache();
        Ok(self.emit_current())
    }

    pub fn set_recording_project(
        &self,
        conversation_id: String,
        project_id: Option<String>,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let cleaned = project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        {
            let conn = lock_or_recover(&self.db);
            conn.execute(
                "UPDATE recordings SET project_id = ?1 WHERE id = ?2",
                params![cleaned, conversation_id],
            )
            .map_err(|e| e.to_string())?;
        }
        self.invalidate_recordings_cache();
        Ok(self.emit_current())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_recordings(
        &self,
        query: String,
        project_filter: Option<String>,
        date_from_ms: Option<i64>,
        date_to_ms: Option<i64>,
        only_unanalyzed: bool,
        include_ocr: bool,
    ) -> Vec<graph::SearchRecordingHit> {
        let rules = lock_or_recover(&self.settings).ai.project_rules.clone();
        let conn = lock_or_recover(&self.db);
        graph::search_recordings_fts(
            &conn,
            &self.data_root.join(RECORDINGS_DIR),
            &query,
            project_filter.as_deref(),
            date_from_ms,
            date_to_ms,
            only_unanalyzed,
            include_ocr,
            &rules,
            100,
        )
    }

    pub fn rename_speaker(
        &self,
        conversation_id: String,
        old_speaker: String,
        new_speaker: String,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let next_name = new_speaker.trim();
        if next_name.is_empty() {
            return Err("Speaker name cannot be empty".to_owned());
        }
        let target = old_speaker.trim();
        let mut turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns found".to_owned());
        }
        let mut changed = false;
        for turn in &mut turns {
            if turn.speaker.trim() == target {
                turn.speaker = next_name.to_owned();
                changed = true;
            }
        }
        if !changed {
            return Ok(self.emit_current());
        }
        let title = self
            .get_recording_title(&conversation_id)
            .unwrap_or_else(|| "Запись".to_owned());
        self.save_transcript_files(&conversation_id, &title, &turns, false)?;
        self.upsert_person(next_name, None);
        Ok(self.emit_current())
    }

    pub(super) fn resolve_target_id(
        &self,
        conversation_id: Option<&str>,
    ) -> Result<String, String> {
        let id = match conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => explicit.to_owned(),
            None => self
                .selected_id
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
                .ok_or_else(|| "No recording selected".to_owned())?,
        };
        ConversationId::parse(&id).map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn transcript_markdown_for(&self, conversation_id: Option<&str>) -> Result<String, String> {
        let id = self.resolve_target_id(conversation_id)?;
        let md_path = self.recording_dir(&id).join("transcript.md");
        if md_path.exists() {
            return fs::read_to_string(md_path).map_err(|e| e.to_string());
        }
        let turns = self.load_turns(&id);
        let title = self
            .get_recording_title(&id)
            .unwrap_or_else(|| "Voxi".to_owned());
        Ok(render_markdown(&title, &turns))
    }

    pub fn selected_analysis_markdown(&self) -> Result<String, String> {
        let id = self.resolve_target_id(None)?;
        let ui_lang = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();
        if let Some(analysis) = self.load_analysis(&id) {
            return Ok(ai::render_analysis_markdown(&analysis, &ui_lang));
        }
        let md_path = self.recording_dir(&id).join("analysis.md");
        if md_path.exists() {
            return fs::read_to_string(md_path).map_err(|e| e.to_string());
        }
        if let Some(primary) = self.load_notes(&id).into_iter().next() {
            return Ok(primary.markdown);
        }
        Err("No AI analysis exists for this recording yet".to_owned())
    }

    #[cfg(test)]
    pub fn selected_full_note_markdown(&self) -> Result<String, String> {
        self.selected_full_note_markdown_for(None)
    }

    pub fn selected_full_note_markdown_for(&self, note_id: Option<&str>) -> Result<String, String> {
        let id = self.resolve_target_id(None)?;
        let ui_lang = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();
        let is_en = ui_lang.eq_ignore_ascii_case("en");
        let title = self
            .get_recording_title(&id)
            .unwrap_or_else(|| "Voxi".to_owned());
        let turns = self.load_turns(&id);

        let notes = self.load_notes(&id);
        let from_notes = if let Some(target_id) = note_id.filter(|s| !s.trim().is_empty()) {
            notes
                .iter()
                .find(|n| n.id == target_id)
                .map(|n| n.markdown.clone())
        } else if notes.len() == 1 {
            Some(notes[0].markdown.clone())
        } else if notes.len() > 1 {
            Some(
                notes
                    .iter()
                    .map(|n| format!("## {}\n\n{}", n.title.trim(), n.markdown.trim()))
                    .collect::<Vec<_>>()
                    .join("\n\n---\n\n"),
            )
        } else {
            None
        };

        let analysis_md = from_notes
            .or_else(|| {
                self.load_analysis(&id)
                    .map(|a| ai::render_analysis_markdown(&a, &ui_lang))
            })
            .or_else(|| {
                let md_path = self.recording_dir(&id).join("analysis.md");
                fs::read_to_string(md_path).ok()
            });

        let Some(analysis_body) = analysis_md.filter(|s| !s.trim().is_empty()) else {
            return self.transcript_markdown_for(Some(&id));
        };

        let user_notes = self.load_user_notes(&id);
        let memo_section = if !user_notes.trim().is_empty() {
            let heading = if is_en {
                "## My Notes"
            } else {
                "## Мои заметки"
            };
            format!("{heading}\n\n{}\n\n---\n\n", user_notes.trim())
        } else {
            String::new()
        };
        let transcript_heading = if is_en {
            "## Transcript"
        } else {
            "## Расшифровка"
        };
        let mut out = format!(
            "# {title}\n\n{memo_section}{analysis_body}\n\n---\n\n{transcript_heading}\n\n"
        );
        if turns.is_empty() {
            out.push_str(if is_en {
                "_No speech detected._\n"
            } else {
                "_Речь не распознана._\n"
            });
        } else {
            for turn in &turns {
                let mm_ss = voxi_whisper::format_timestamp_mm_ss(turn.start_ms);
                out.push_str(&format!(
                    "- **[{mm_ss}] {}:** {}\n",
                    turn.speaker, turn.text
                ));
            }
        }
        Ok(out)
    }

    pub fn selected_result_path(&self, kind: &str) -> Result<PathBuf, String> {
        let id = self
            .selected_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| "No recording selected".to_owned())?;
        ConversationId::parse(&id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(&id);
        let target = match kind {
            "markdown" => dir.join("transcript.md"),
            "json" => dir.join("transcript.json"),
            "analysis_md" => dir.join("analysis.md"),
            "analysis_json" => dir.join("analysis.json"),
            "microphone" => dir.join("microphone.flac"),
            "system" => dir.join("system.flac"),
            _ => dir,
        };
        if !target.exists() {
            return Err("Requested artifact does not exist yet".to_owned());
        }
        Ok(target)
    }

    pub fn result_folder_for(&self, conversation_id: Option<&str>) -> Result<PathBuf, String> {
        let id = self.resolve_target_id(conversation_id)?;
        let dir = self.recording_dir(&id);
        if !dir.exists() {
            return Err("Recording folder does not exist".to_owned());
        }
        Ok(dir)
    }

    pub fn diagnostics_report(&self) -> String {
        let settings = lock_or_recover(&self.settings).clone();
        let preflight = self.assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        let installed = self.assets.installed_models();
        let rec_count = self.list_recordings().len();
        let ai_log_tail: Vec<String> = fs::read_to_string(self.data_root.join("ai.log"))
            .map(|text| {
                let mut lines: Vec<String> = text
                    .lines()
                    .rev()
                    .take(20)
                    .map(|line| sanitize_ai_log_line(&platform::redact_home_paths(line)))
                    .collect();
                lines.reverse();
                lines
            })
            .unwrap_or_default();
        let raw = serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "asr_engine": settings.asr_engine,
            "backend": settings.backend,
            "model": settings.model_id,
            "language": settings.language,
            "transcription_mode": settings.transcription_mode,
            "ai_provider": settings.ai.provider,
            "ai_model": settings.ai.model,
            "ai_configured": settings.ai.provider != AiProvider::Disabled,
            "ai_auto_analyze": settings.ai.auto_analyze,
            "ai_auto_title": settings.ai.auto_title,
            "installed_models": installed,
            "server_found": preflight.server_path.is_some(),
            "whisper_found": preflight.whisper_path.is_some(),
            "sherpa_found": preflight.sherpa_path.is_some(),
            "server_path": preflight.server_path.map(|p| platform::redact_home_paths(&p)),
            "preflight_issues": preflight.issues,
            "recordings_count": rec_count,
            "ai_log_tail": ai_log_tail,
        });
        serde_json::to_string_pretty(&raw).unwrap_or_default()
    }
}

fn sanitize_ai_log_line(line: &str) -> String {
    if let Some(idx) = line.find(" preview=") {
        format!("{} [redacted]", &line[..idx])
    } else {
        line.to_owned()
    }
}

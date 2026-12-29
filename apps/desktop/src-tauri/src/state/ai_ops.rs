use std::{
    path::PathBuf,
    sync::{atomic::Ordering, Arc, PoisonError},
};

use rusqlite::params;
use voxi_domain::{ConversationId, TranscriptTurn};

use super::{types::*, *};
use crate::{
    ai::{
        self, AiProvider, AnalysisPreset, AskAnswer, AskChunkPayload, AskHistoryTurn, AskScope,
        AskSessionDetail, AskSessionSummary,
    },
    ai_types::is_local_url,
    graph::{self, ObsidianExportResult},
};

impl AppBackend {
    pub(super) fn is_active_analysis_run(&self, run_id: u64) -> bool {
        self.analysis_run_id.load(Ordering::Acquire) == run_id
    }

    pub(super) fn is_active_batch_run(&self, run_id: u64) -> bool {
        self.batch_run_id.load(Ordering::Acquire) == run_id
    }

    pub fn analyze_recording(
        self: &Arc<Self>,
        conversation_id: String,
        preset: Option<AnalysisPreset>,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Stop recording before running AI analysis".to_owned());
        }
        if self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Wait for transcription to finish first".to_owned());
        }
        if self
            .batch_progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Batch analysis is already running".to_owned());
        }
        *self
            .last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .selected_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(conversation_id.clone());
        self.spawn_analysis(conversation_id, true, preset)?;
        Ok(self.emit_current())
    }

    pub(super) fn apply_completed_analysis(
        &self,
        conversation_id: &str,
        turns: &[TranscriptTurn],
        output: ai::AnalysisOutput,
    ) -> Result<(), String> {
        let ui_lang = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();
        let analysis = output.analysis;
        let payload_json = serde_json::to_string(&analysis).map_err(|e| e.to_string())?;

        // Persist files only after verifying the recording still exists.
        let exists_before: bool = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM recordings WHERE id = ?1)",
                params![conversation_id],
                |row| row.get(0),
            )
            .unwrap_or(false);
        if !exists_before {
            return Ok(());
        }

        // Single atomic SQLite transaction re-checking existence before mutating DB.
        let committed = {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            let still_exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM recordings WHERE id = ?1)",
                    params![conversation_id],
                    |row| row.get(0),
                )
                .unwrap_or(false);
            if !still_exists {
                let _ = tx.rollback();
                false
            } else {
                tx.execute(
                    "INSERT OR REPLACE INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        analysis.conversation_id.to_string(),
                        analysis.generated_at_ms,
                        analysis.model,
                        analysis.title,
                        analysis.summary,
                        payload_json
                    ],
                )
                .map_err(|e| e.to_string())?;
                let existing_title: Option<String> = tx
                    .query_row(
                        "SELECT title FROM recordings WHERE id = ?1",
                        params![conversation_id],
                        |row| row.get(0),
                    )
                    .ok()
                    .flatten();
                let effective_title = if !analysis.title.trim().is_empty()
                    && is_default_title(existing_title.as_deref())
                {
                    let new_title = analysis.title.trim().to_owned();
                    tx.execute(
                        "UPDATE recordings SET title = ?1 WHERE id = ?2",
                        params![new_title, conversation_id],
                    )
                    .map_err(|e| e.to_string())?;
                    new_title
                } else {
                    existing_title.unwrap_or_else(|| "Запись".to_owned())
                };
                graph::index_conversation_analysis(
                    &tx,
                    conversation_id,
                    &effective_title,
                    &analysis,
                    turns,
                    &output.related_links,
                )?;
                tx.commit().map_err(|e| e.to_string())?;
                true
            }
        };

        if committed {
            self.save_analysis_files(conversation_id, &analysis, &ui_lang)?;
            self.invalidate_recordings_cache();
            let hooks = lock_or_recover(&self.settings).webhooks.clone();
            if !hooks.is_empty() {
                let payload = self.build_webhook_payload(
                    "analysis_ready",
                    conversation_id,
                    &analysis.title,
                    Some(analysis.summary.clone()),
                    analysis.action_items.clone(),
                    Some(ai::render_analysis_markdown(&analysis, &ui_lang)),
                    Some(turns),
                );
                crate::webhooks::dispatch_webhooks(
                    hooks,
                    crate::settings_store::WebhookTrigger::Analysis,
                    payload,
                );
            }
        }
        Ok(())
    }

    pub(super) fn maybe_trigger_post_transcription_ai(
        self: &Arc<Self>,
        conversation_id: String,
        turns: &[TranscriptTurn],
        settings: &AppSettings,
    ) {
        if turns.is_empty() || settings.ai.provider == AiProvider::Disabled {
            return;
        }
        let existing_title = self
            .get_recording_title(&conversation_id)
            .unwrap_or_default();
        let matched_rule =
            ai::match_project_rule(&settings.ai.project_rules, &existing_title, turns);
        if let Some(rule) = matched_rule {
            let conn = lock_or_recover(&self.db);
            let _ = conn.execute(
                "UPDATE recordings SET project_id = ?1 WHERE id = ?2 AND (project_id IS NULL OR trim(project_id) = '')",
                params![rule.id, conversation_id],
            );
        }
        if settings.ai.auto_analyze || matched_rule.is_some() {
            let template_ids: Vec<String> = matched_rule
                .filter(|r| !r.template_ids.is_empty())
                .map(|r| r.template_ids.clone())
                .unwrap_or_else(|| {
                    settings
                        .ai
                        .templates
                        .iter()
                        .filter(|t| t.run_by_default)
                        .map(|t| t.id.clone())
                        .collect()
                });
            let _ = self.spawn_template_run(conversation_id, template_ids, None, None, false);
        } else if settings.ai.auto_title {
            self.spawn_auto_title(conversation_id);
        }
    }

    pub(super) fn run_auto_title_sync(&self, conversation_id: &str) {
        let mut settings = lock_or_recover(&self.settings).clone();
        if !settings.ai.auto_title || settings.ai.provider == AiProvider::Disabled {
            return;
        }
        if !is_default_title(self.get_recording_title(conversation_id).as_deref()) {
            return;
        }
        let turns = self.load_turns(conversation_id);
        if turns.is_empty() {
            return;
        }
        let ai_log_path = self.data_root.join("ai.log");
        if let Err(err) = self.ensure_managed_llama_running(&mut settings.ai, settings.backend) {
            ai::append_ai_log(
                Some(&ai_log_path),
                &format!("auto_title_llama_err id={conversation_id} err={err}"),
            );
            return;
        }
        match ai::generate_call_title(
            &turns,
            &settings.ai,
            &settings.ui_language,
            Some(&ai_log_path),
        ) {
            Ok(new_title) => {
                if !is_default_title(self.get_recording_title(conversation_id).as_deref()) {
                    return;
                }
                {
                    let conn = lock_or_recover(&self.db);
                    let _ = conn.execute(
                        "UPDATE recordings SET title = ?1 WHERE id = ?2",
                        params![new_title, conversation_id],
                    );
                    let _ = graph::update_conversation_title(&conn, conversation_id, &new_title);
                }
                self.invalidate_recordings_cache();
                self.emit_current();
            }
            Err(err) => {
                ai::append_ai_log(
                    Some(&ai_log_path),
                    &format!("auto_title_err id={conversation_id} err={err}"),
                );
            }
        }
    }

    pub(super) fn spawn_auto_title(self: &Arc<Self>, conversation_id: String) {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            this.run_auto_title_sync(&conversation_id);
        });
    }

    pub(super) fn spawn_analysis(
        self: &Arc<Self>,
        conversation_id: String,
        report_error_as_last_error: bool,
        preset: Option<AnalysisPreset>,
    ) -> Result<(), String> {
        let mut settings = lock_or_recover(&self.settings).clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns available to analyze".to_owned());
        }

        let run_id = {
            let _claim = lock_or_recover(&self.analysis_claim_lock);
            if lock_or_recover(&self.batch_progress).is_some() {
                return Err("Batch analysis is already running".to_owned());
            }
            let mut slot = lock_or_recover(&self.analyzing_id);
            if slot.is_some() {
                return Err("AI analysis is already running".to_owned());
            }
            let next_run = self.analysis_run_id.fetch_add(1, Ordering::AcqRel) + 1;
            self.analysis_cancel.reset();
            *slot = Some(conversation_id.clone());
            *lock_or_recover(&self.analysis_stage) = None;
            next_run
        };

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let finish_if_active = |backend: &Arc<AppBackend>| {
                let _claim = lock_or_recover(&backend.analysis_claim_lock);
                if backend.is_active_analysis_run(run_id) {
                    *lock_or_recover(&backend.analyzing_id) = None;
                    *lock_or_recover(&backend.analysis_stage) = None;
                    drop(_claim);
                    backend.emit_current();
                }
            };

            if let Some(p) = preset {
                settings.ai.analysis_preset = p;
            }
            if let Err(err) = this.ensure_managed_llama_running(&mut settings.ai, settings.backend)
            {
                if report_error_as_last_error && this.is_active_analysis_run(run_id) {
                    *lock_or_recover(&this.last_error) = Some(err);
                }
                finish_if_active(&this);
                return;
            }
            let existing_title = this.get_recording_title(&conversation_id);
            let hint_title = existing_title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty() && !is_default_title(Some(t)))
                .map(str::to_owned);
            let mut memory = {
                let conn = this.db.lock().unwrap_or_else(PoisonError::into_inner);
                graph::build_memory_context(&conn, &conversation_id, hint_title.as_deref(), &turns)
            };
            let user_notes = this.load_user_notes(&conversation_id);
            memory.user_notes = (!user_notes.trim().is_empty()).then_some(user_notes);
            if settings.screen_capture.auto_link_ai {
                memory.visual_context = this.build_visual_context_lines(&conversation_id);
            }
            let stage_this = Arc::clone(&this);
            let on_stage = move |stage: String| {
                if stage_this.is_active_analysis_run(run_id) {
                    *lock_or_recover(&stage_this.analysis_stage) = Some(stage);
                    stage_this.emit_current();
                }
            };
            let ai_log_path = this.data_root.join("ai.log");
            let result = ai::analyze_transcript_with_controls(
                conv_id,
                now_unix_ms(),
                &turns,
                &settings.ai,
                &settings.ui_language,
                hint_title.as_deref(),
                &memory,
                Some(&this.analysis_cancel),
                Some(&on_stage),
                Some(&ai_log_path),
            );

            if this.is_active_analysis_run(run_id) && !this.analysis_cancel.is_canceled() {
                match result {
                    Ok(output) => {
                        let final_title = output.analysis.title.clone();
                        match this.apply_completed_analysis(&conversation_id, &turns, output) {
                            Ok(()) => {
                                let (title, body) = if settings.ui_language == "en" {
                                    ("AI analysis ready", final_title)
                                } else {
                                    ("Разбор ИИ готов", final_title)
                                };
                                this.emitter.notify_if_unfocused(title, &body);
                            }
                            Err(err) => {
                                if report_error_as_last_error {
                                    *lock_or_recover(&this.last_error) = Some(err);
                                }
                            }
                        }
                    }
                    Err(err) => {
                        if err != "AI_ANALYSIS_CANCELED" && report_error_as_last_error {
                            *lock_or_recover(&this.last_error) = Some(err);
                        }
                    }
                }
            }

            finish_if_active(&this);
        });

        Ok(())
    }

    pub fn cancel_analysis(&self) -> DesktopViewState {
        {
            let _claim = lock_or_recover(&self.analysis_claim_lock);
            self.analysis_run_id.fetch_add(1, Ordering::AcqRel);
            self.analysis_cancel.cancel();
            *lock_or_recover(&self.analyzing_id) = None;
            *lock_or_recover(&self.analysis_stage) = None;
        }
        self.emit_current()
    }

    pub fn batch_analyze_unanalyzed(
        self: &Arc<Self>,
        preset: Option<AnalysisPreset>,
    ) -> Result<DesktopViewState, String> {
        if lock_or_recover(&self.active_recording).is_some() {
            return Err("Stop recording before running batch analysis".to_owned());
        }
        if lock_or_recover(&self.processing).is_some() {
            return Err("Wait for transcription to finish first".to_owned());
        }
        let mut settings = lock_or_recover(&self.settings).clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }

        // Atomically claim batch slot before list_recordings() I/O so concurrent single/batch calls cannot race.
        {
            let _claim = lock_or_recover(&self.analysis_claim_lock);
            if lock_or_recover(&self.analyzing_id).is_some() {
                return Err("AI analysis is already running".to_owned());
            }
            let mut batch_slot = lock_or_recover(&self.batch_progress);
            if batch_slot.is_some() {
                return Err("Batch analysis is already running".to_owned());
            }
            *batch_slot = Some(BatchProgressView {
                total: 0,
                completed: 0,
                failed: 0,
                current_title: String::new(),
            });
        }

        let targets: Vec<(String, String)> = self
            .list_recordings()
            .into_iter()
            .filter(|r| r.has_transcript && !r.has_analysis)
            .map(|r| (r.conversation_id, r.title))
            .collect();
        if targets.is_empty() {
            *lock_or_recover(&self.batch_progress) = None;
            return Ok(self.emit_current());
        }

        let batch_run_id = {
            let _claim = lock_or_recover(&self.analysis_claim_lock);
            let next_run = self.batch_run_id.fetch_add(1, Ordering::AcqRel) + 1;
            self.batch_cancel.reset();
            *lock_or_recover(&self.last_error) = None;
            *lock_or_recover(&self.batch_progress) = Some(BatchProgressView {
                total: targets.len(),
                completed: 0,
                failed: 0,
                current_title: targets[0].1.clone(),
            });
            next_run
        };
        let initial = self.emit_current();

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            if let Some(p) = preset {
                settings.ai.analysis_preset = p;
            }
            if let Err(err) = this.ensure_managed_llama_running(&mut settings.ai, settings.backend)
            {
                let _claim = lock_or_recover(&this.analysis_claim_lock);
                if this.is_active_batch_run(batch_run_id) {
                    *lock_or_recover(&this.last_error) = Some(err);
                    *lock_or_recover(&this.batch_progress) = None;
                    drop(_claim);
                    this.emit_current();
                }
                return;
            }
            let total = targets.len();
            let mut completed = 0usize;
            let mut failed = 0usize;
            let mut first_err: Option<String> = None;

            for (conv_str, title) in targets {
                if !this.is_active_batch_run(batch_run_id) || this.batch_cancel.is_canceled() {
                    break;
                }
                *lock_or_recover(&this.batch_progress) = Some(BatchProgressView {
                    total,
                    completed,
                    failed,
                    current_title: title.clone(),
                });
                this.emit_current();

                let Ok(conv_id) = ConversationId::parse(&conv_str) else {
                    failed += 1;
                    completed += 1;
                    continue;
                };
                let turns = this.load_turns(&conv_str);
                if turns.is_empty() {
                    failed += 1;
                    completed += 1;
                    continue;
                }

                let hint_title =
                    Some(title.trim()).filter(|t| !t.is_empty() && !is_default_title(Some(t)));
                let mut memory = {
                    let conn = this.db.lock().unwrap_or_else(PoisonError::into_inner);
                    graph::build_memory_context(&conn, &conv_str, hint_title, &turns)
                };
                let user_notes = this.load_user_notes(&conv_str);
                memory.user_notes = (!user_notes.trim().is_empty()).then_some(user_notes);
                let ai_log_path = this.data_root.join("ai.log");
                match ai::analyze_transcript_with_controls(
                    conv_id,
                    now_unix_ms(),
                    &turns,
                    &settings.ai,
                    &settings.ui_language,
                    hint_title,
                    &memory,
                    Some(&this.batch_cancel),
                    None,
                    Some(&ai_log_path),
                ) {
                    Ok(output) => {
                        if !this.is_active_batch_run(batch_run_id)
                            || this.batch_cancel.is_canceled()
                        {
                            break;
                        }
                        if let Err(err) = this.apply_completed_analysis(&conv_str, &turns, output) {
                            failed += 1;
                            if first_err.is_none() {
                                first_err = Some(err);
                            }
                        }
                    }
                    Err(err) => {
                        if err == "AI_ANALYSIS_CANCELED" {
                            break;
                        }
                        failed += 1;
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                }
                completed += 1;
            }

            let was_active = {
                let _claim = lock_or_recover(&this.analysis_claim_lock);
                if this.is_active_batch_run(batch_run_id) {
                    if failed > 0 {
                        if let Some(err) = first_err {
                            *lock_or_recover(&this.last_error) = Some(err);
                        }
                    }
                    *lock_or_recover(&this.batch_progress) = None;
                    true
                } else {
                    false
                }
            };
            if was_active {
                if completed > 0 && !this.batch_cancel.is_canceled() {
                    let (title, body) = if settings.ui_language == "en" {
                        (
                            "Batch analysis finished",
                            format!("{completed}/{total} processed"),
                        )
                    } else {
                        (
                            "Пакетный разбор завершён",
                            format!("Обработано: {completed}/{total}"),
                        )
                    };
                    this.emitter.notify_if_unfocused(title, &body);
                }
                this.emit_current();
            }
        });

        Ok(initial)
    }

    pub fn cancel_batch(&self) -> DesktopViewState {
        {
            let _claim = lock_or_recover(&self.analysis_claim_lock);
            self.batch_run_id.fetch_add(1, Ordering::AcqRel);
            self.batch_cancel.cancel();
            *lock_or_recover(&self.batch_progress) = None;
        }
        self.emit_current()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ask_voxi(
        &self,
        question: String,
        scope_conversation_id: Option<String>,
        scope: Option<AskScope>,
        session_id: Option<String>,
        request_id: Option<String>,
        history: Vec<AskHistoryTurn>,
    ) -> Result<AskAnswer, String> {
        let resolved_scope = if let Some(mut s) = scope {
            if s.mode.trim().is_empty() {
                s.mode = if s.conversation_id.is_some() {
                    "current".to_owned()
                } else {
                    "all".to_owned()
                };
            }
            if let Some(cid) = s.conversation_id.as_deref() {
                if !cid.trim().is_empty() {
                    ConversationId::parse(cid).map_err(|e| e.to_string())?;
                }
            }
            for cid in &s.conversation_ids {
                if !cid.trim().is_empty() {
                    ConversationId::parse(cid).map_err(|e| e.to_string())?;
                }
            }
            s
        } else if let Some(conv_id) = scope_conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ConversationId::parse(conv_id).map_err(|e| e.to_string())?;
            AskScope {
                mode: "current".to_owned(),
                conversation_id: Some(conv_id.to_owned()),
                ..Default::default()
            }
        } else {
            AskScope {
                mode: "all".to_owned(),
                ..Default::default()
            }
        };

        let mut settings = lock_or_recover(&self.settings).clone();
        self.ensure_managed_llama_running(&mut settings.ai, settings.backend)?;
        let is_local_model = settings.ai.provider == AiProvider::AppleIntelligence
            || is_local_url(&settings.ai.base_url);
        let contexts = {
            let conn = lock_or_recover(&self.db);
            graph::gather_ask_context_scoped(
                &conn,
                &self.data_root.join(RECORDINGS_DIR),
                &question,
                &resolved_scope,
                &settings.ai.project_rules,
                &settings.ui_language,
                is_local_model,
            )
        };

        self.ask_cancel.reset();
        let mut answer = if let Some(req_id) = request_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let emitter = Arc::clone(&self.emitter);
            let req_id_owned = req_id.to_owned();
            let res = ai::answer_question_streaming(
                &settings.ai,
                &question,
                &history,
                &contexts,
                &settings.ui_language,
                Some(&self.ask_cancel),
                |delta| {
                    emitter.emit_ask_chunk(&AskChunkPayload {
                        request_id: req_id_owned.clone(),
                        delta: delta.to_owned(),
                        done: false,
                    });
                },
            );
            emitter.emit_ask_chunk(&AskChunkPayload {
                request_id: req_id.to_owned(),
                delta: String::new(),
                done: true,
            });
            res?
        } else {
            ai::answer_question(
                &settings.ai,
                &question,
                &history,
                &contexts,
                &settings.ui_language,
            )?
        };

        let persisted_sid = {
            let conn = lock_or_recover(&self.db);
            graph::upsert_ask_session_turn(
                &conn,
                session_id.as_deref(),
                &resolved_scope,
                &question,
                &answer.answer,
                &answer.citations,
                &answer.model,
                now_unix_ms(),
            )
            .ok()
        };
        answer.session_id = persisted_sid;
        Ok(answer)
    }

    pub fn cancel_ask(&self) {
        self.ask_cancel.cancel();
    }

    pub fn list_ask_sessions(&self) -> Vec<AskSessionSummary> {
        let conn = lock_or_recover(&self.db);
        graph::list_ask_sessions(&conn)
    }

    pub fn get_ask_session(&self, session_id: &str) -> Result<AskSessionDetail, String> {
        let conn = lock_or_recover(&self.db);
        graph::get_ask_session(&conn, session_id)
    }

    pub fn delete_ask_session(&self, session_id: &str) -> Result<(), String> {
        let conn = lock_or_recover(&self.db);
        graph::delete_ask_session(&conn, session_id)
    }

    pub fn export_obsidian(
        &self,
        target_dir: Option<String>,
        conversation_id: Option<String>,
    ) -> Result<ObsidianExportResult, String> {
        let dir = match target_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(custom) => PathBuf::from(custom),
            None => self.data_root.join("obsidian-export"),
        };
        let ui_lang = lock_or_recover(&self.settings).ui_language.clone();
        let export_data = {
            let conn = lock_or_recover(&self.db);
            graph::collect_obsidian_export_data_for_lang(
                &conn,
                conversation_id.as_deref(),
                &ui_lang,
            )?
        };
        graph::write_obsidian_export_data(export_data, &self.data_root.join(RECORDINGS_DIR), &dir)
    }
}

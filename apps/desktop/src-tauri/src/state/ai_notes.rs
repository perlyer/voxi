use std::{
    fs::{self},
    path::Path,
    sync::{atomic::Ordering, Arc, PoisonError},
};

use rusqlite::params;
use voxi_domain::{AnalysisNoteV1, AnalysisNotesV1, ConversationId};

use super::{types::*, *};
use crate::ai::{self, AiProvider};

impl AppBackend {
    pub fn run_ai_templates(
        self: &Arc<Self>,
        conversation_id: String,
        template_ids: Vec<String>,
        custom_prompt: Option<String>,
        custom_title: Option<String>,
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
        self.spawn_template_run(
            conversation_id,
            template_ids,
            custom_prompt,
            custom_title,
            true,
        )?;
        Ok(self.emit_current())
    }

    pub fn enhance_user_notes(
        self: &Arc<Self>,
        conversation_id: String,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        if lock_or_recover(&self.active_recording).is_some() {
            return Err("Stop recording before running AI analysis".to_owned());
        }
        if lock_or_recover(&self.processing).is_some() {
            return Err("Wait for transcription to finish first".to_owned());
        }
        if lock_or_recover(&self.batch_progress).is_some() {
            return Err("Batch analysis is already running".to_owned());
        }
        let user_notes = self.load_user_notes(&conversation_id);
        if user_notes.trim().is_empty() {
            return Err("Write some notes first before enhancing with AI".to_owned());
        }
        let is_en = lock_or_recover(&self.settings)
            .ui_language
            .eq_ignore_ascii_case("en");
        let (title, prompt) = if is_en {
            (
                "Enhanced Notes".to_owned(),
                "Enhance and expand the USER MEMO above using the transcript and on-screen OCR context. \
                 Keep the user's structure, bullet ordering, and exact numbers/names intact. \
                 Verify each point against the transcript, fill in missing details, owners, decisions, \
                 and add [MM:SS] timestamp citations for every verified fact and bookmark. \
                 If a user note is contradicted or clarified in the call, call it out explicitly. \
                 Output clean GitHub-flavored Markdown."
                    .to_owned(),
            )
        } else {
            (
                "Улучшенные заметки".to_owned(),
                "Дополни и улучши блок USER MEMO выше на основе транскрипта и контекста экрана (OCR). \
                 Сохрани структуру, порядок пунктов, формулировки и точные цифры/имена пользователя. \
                 Сверь каждый пункт со звонком, допиши недостающие детали, ответственных, решения \
                 и добавь таймкоды [MM:SS] к каждому подтверждённому факту и закладке. \
                 Если заметка расходится с тем, что сказали на созвоне, явно отметь это. \
                 Выведи аккуратный GitHub-flavored Markdown."
                    .to_owned(),
            )
        };
        *lock_or_recover(&self.last_error) = None;
        *lock_or_recover(&self.selected_id) = Some(conversation_id.clone());
        let jobs = vec![(
            "enhanced_memo".to_owned(),
            None,
            title,
            "enhanced-notes.md".to_owned(),
            prompt,
        )];
        self.spawn_template_jobs(conversation_id, jobs, true)?;
        Ok(self.emit_current())
    }

    pub(super) fn spawn_template_run(
        self: &Arc<Self>,
        conversation_id: String,
        template_ids: Vec<String>,
        custom_prompt: Option<String>,
        custom_title: Option<String>,
        report_error_as_last_error: bool,
    ) -> Result<(), String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }
        let turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns available to analyze".to_owned());
        }

        let mut jobs: Vec<(String, Option<String>, String, String, String)> = Vec::new();
        for tid in &template_ids {
            if let Some(tpl) = settings.ai.templates.iter().find(|t| &t.id == tid) {
                let filename = ai::sanitize_template_filename(&tpl.filename, &tpl.id);
                jobs.push((
                    tpl.id.clone(),
                    Some(tpl.id.clone()),
                    tpl.name.clone(),
                    filename,
                    tpl.prompt.clone(),
                ));
            }
        }
        if let Some(raw_custom) = custom_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ts = now_unix_ms();
            let title = custom_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if settings.ui_language == "en" {
                        "Custom Note".to_owned()
                    } else {
                        "Свой запрос".to_owned()
                    }
                });
            let id = format!("custom_{ts}");
            let base_filename = ai::sanitize_template_filename(&title, &id);
            let existing_names: std::collections::HashSet<String> = self
                .load_notes(&conversation_id)
                .iter()
                .map(|n| ai::sanitize_template_filename(&n.filename, &n.id).to_ascii_lowercase())
                .collect();
            let mut filename = base_filename;
            if existing_names.contains(&filename.to_ascii_lowercase()) {
                let stem = filename.strip_suffix(".md").unwrap_or(&filename).to_owned();
                let mut n = 2usize;
                loop {
                    let cand = format!("{stem}-{n}.md");
                    if !existing_names.contains(&cand.to_ascii_lowercase()) {
                        filename = cand;
                        break;
                    }
                    n += 1;
                }
            }
            jobs.push((id, None, title, filename, raw_custom.to_owned()));
        }
        if jobs.is_empty() {
            let defaults: Vec<_> = settings
                .ai
                .templates
                .iter()
                .filter(|t| t.run_by_default)
                .collect();
            let fallback: Vec<_> = if defaults.is_empty() {
                settings.ai.templates.iter().take(1).collect()
            } else {
                defaults
            };
            for tpl in fallback {
                let filename = ai::sanitize_template_filename(&tpl.filename, &tpl.id);
                jobs.push((
                    tpl.id.clone(),
                    Some(tpl.id.clone()),
                    tpl.name.clone(),
                    filename,
                    tpl.prompt.clone(),
                ));
            }
        }
        if jobs.is_empty() {
            return Err("No AI templates configured in Settings".to_owned());
        }
        self.spawn_template_jobs(conversation_id, jobs, report_error_as_last_error)
    }

    pub(super) fn spawn_template_jobs(
        self: &Arc<Self>,
        conversation_id: String,
        jobs: Vec<(String, Option<String>, String, String, String)>,
        report_error_as_last_error: bool,
    ) -> Result<(), String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }
        let turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns available to analyze".to_owned());
        }
        if jobs.is_empty() {
            return Err("No AI templates configured in Settings".to_owned());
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

            if let Err(err) = this.ensure_managed_llama_running(&mut settings.ai, settings.backend)
            {
                if report_error_as_last_error && this.is_active_analysis_run(run_id) {
                    *lock_or_recover(&this.last_error) = Some(err);
                }
                finish_if_active(&this);
                return;
            }

            let existing_title = this
                .get_recording_title(&conversation_id)
                .unwrap_or_else(|| "Запись".to_owned());
            let visual_context = if settings.screen_capture.auto_link_ai {
                this.build_visual_context_lines(&conversation_id)
            } else {
                Vec::new()
            };
            let user_notes = this.load_user_notes(&conversation_id);
            let user_notes_opt = (!user_notes.trim().is_empty()).then_some(user_notes.as_str());
            let ai_log_path = this.data_root.join("ai.log");
            let total = jobs.len();
            let mut generated_any = false;

            // Run each selected template with its own full output budget and automatic
            // continuation so long prompts (and reasoning models) never truncate.
            // Because the transcript sits at the start of the prompt, providers with
            // prefix caching (DeepSeek, OpenAI, Anthropic, llama-server) reuse it automatically.
            for (idx, (note_id, template_id, title, filename, prompt)) in jobs.iter().enumerate() {
                if !this.is_active_analysis_run(run_id) || this.analysis_cancel.is_canceled() {
                    break;
                }
                let stage_label = if total > 1 {
                    format!("{}/{} · {title}…", idx + 1, total)
                } else {
                    format!("{title}…")
                };
                if this.is_active_analysis_run(run_id) {
                    *lock_or_recover(&this.analysis_stage) = Some(stage_label);
                    this.emit_current();
                }

                match ai::generate_template_markdown_with_memo(
                    &settings.ai,
                    title,
                    prompt,
                    &existing_title,
                    &turns,
                    &visual_context,
                    user_notes_opt,
                    Some(&this.analysis_cancel),
                    Some(&ai_log_path),
                ) {
                    Ok((markdown, model_used)) => {
                        let save_res = {
                            let _notes_guard = lock_or_recover(&this.notes_io_lock);
                            if !this.is_active_analysis_run(run_id)
                                || this.analysis_cancel.is_canceled()
                            {
                                break;
                            }
                            let mut existing_notes = this.load_notes(&conversation_id);
                            let new_note = AnalysisNoteV1 {
                                id: note_id.clone(),
                                template_id: template_id.clone(),
                                title: title.clone(),
                                filename: filename.clone(),
                                model: model_used,
                                generated_at_ms: now_unix_ms(),
                                prompt_used: prompt.clone(),
                                markdown,
                            };
                            if let Some(pos) = existing_notes.iter().position(|n| n.id == *note_id)
                            {
                                existing_notes[pos] = new_note;
                            } else {
                                existing_notes.push(new_note);
                            }
                            let doc = AnalysisNotesV1::new(conv_id, existing_notes);
                            this.save_notes_doc(&conversation_id, &doc)
                        };
                        if let Err(err) = save_res {
                            if report_error_as_last_error && this.is_active_analysis_run(run_id) {
                                *lock_or_recover(&this.last_error) = Some(err);
                            }
                            break;
                        }
                        this.refresh_recording_storage_bytes(&conversation_id);
                        generated_any = true;
                        this.emit_current();
                    }
                    Err(err) => {
                        if err != "AI_ANALYSIS_CANCELED"
                            && report_error_as_last_error
                            && this.is_active_analysis_run(run_id)
                        {
                            *lock_or_recover(&this.last_error) = Some(err);
                        }
                        break;
                    }
                }
            }

            if generated_any
                && this.is_active_analysis_run(run_id)
                && !this.analysis_cancel.is_canceled()
                && settings.ai.auto_title
                && is_default_title(Some(&existing_title))
            {
                let title_stage = if settings.ui_language == "en" {
                    "Generating title…".to_owned()
                } else {
                    "Подбор заголовка…".to_owned()
                };
                *lock_or_recover(&this.analysis_stage) = Some(title_stage);
                this.emit_current();
                this.run_auto_title_sync(&conversation_id);
            }

            let current_title = this
                .get_recording_title(&conversation_id)
                .unwrap_or(existing_title);

            if generated_any
                && this.is_active_analysis_run(run_id)
                && !this.analysis_cancel.is_canceled()
            {
                let matched_rule =
                    ai::match_project_rule(&settings.ai.project_rules, &current_title, &turns);
                if let Some(rule) = matched_rule {
                    let conn = lock_or_recover(&this.db);
                    let _ = conn.execute(
                        "UPDATE recordings SET project_id = ?1 WHERE id = ?2 AND (project_id IS NULL OR trim(project_id) = '')",
                        params![rule.id, conversation_id],
                    );
                    this.invalidate_recordings_cache();
                }
                let rule_export = matched_rule.filter(|r| r.auto_export).and_then(|r| {
                    r.export_folder
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                });
                let global_export = if settings.ai.auto_export_notes {
                    settings
                        .ai
                        .export_folder
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                };
                if let Some(folder) = rule_export.or(global_export) {
                    let _ = this.export_notes_to_folder(&conversation_id, Path::new(folder));
                }
                if !settings.webhooks.is_empty() {
                    let notes_md = this
                        .load_notes(&conversation_id)
                        .iter()
                        .map(|n| format!("## {}\n\n{}", n.title, n.markdown))
                        .collect::<Vec<_>>()
                        .join("\n\n---\n\n");
                    let payload = this.build_webhook_payload(
                        "analysis_ready",
                        &conversation_id,
                        &current_title,
                        None,
                        Vec::new(),
                        (!notes_md.is_empty()).then_some(notes_md),
                        Some(&turns),
                    );
                    crate::webhooks::dispatch_webhooks(
                        settings.webhooks.clone(),
                        crate::settings_store::WebhookTrigger::Analysis,
                        payload,
                    );
                }
            }

            if generated_any
                && this.is_active_analysis_run(run_id)
                && !this.analysis_cancel.is_canceled()
            {
                let (title, body) = if settings.ui_language == "en" {
                    ("AI notes ready", current_title)
                } else {
                    ("Разбор ИИ готов", current_title)
                };
                this.emitter.notify_if_unfocused(title, &body);
            }

            finish_if_active(&this);
        });

        Ok(())
    }

    pub fn delete_ai_note(
        &self,
        conversation_id: String,
        note_id: String,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        {
            let _notes_guard = lock_or_recover(&self.notes_io_lock);
            let mut notes = self.load_notes(&conversation_id);
            let Some(pos) = notes.iter().position(|n| n.id == note_id) else {
                return Err("AI note not found".to_owned());
            };
            let removed = notes.remove(pos);
            let removed_fname = ai::sanitize_template_filename(&removed.filename, &removed.id);
            let still_referenced = notes.iter().any(|n| {
                ai::sanitize_template_filename(&n.filename, &n.id)
                    .eq_ignore_ascii_case(&removed_fname)
            });
            if !still_referenced {
                let note_file = self
                    .recording_dir(&conversation_id)
                    .join(NOTES_DIR)
                    .join(&removed_fname);
                if note_file.is_file() {
                    let _ = fs::remove_file(&note_file);
                }
            }
            let doc = AnalysisNotesV1::new(conv_id, notes);
            self.save_notes_doc(&conversation_id, &doc)?;
        }
        self.refresh_recording_storage_bytes(&conversation_id);
        Ok(self.emit_current())
    }

    pub fn update_ai_note(
        &self,
        conversation_id: String,
        note_id: String,
        markdown: String,
    ) -> Result<DesktopViewState, String> {
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        {
            let _notes_guard = lock_or_recover(&self.notes_io_lock);
            let mut notes = self.load_notes(&conversation_id);
            let Some(note) = notes.iter_mut().find(|n| n.id == note_id) else {
                return Err("AI note not found".to_owned());
            };
            note.markdown = markdown;
            let doc = AnalysisNotesV1::new(conv_id, notes);
            self.save_notes_doc(&conversation_id, &doc)?;
        }
        self.refresh_recording_storage_bytes(&conversation_id);
        Ok(self.emit_current())
    }

    pub fn export_ai_notes(
        &self,
        conversation_id: String,
        target_dir: Option<String>,
    ) -> Result<String, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let folder = match target_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(explicit) => {
                let explicit_owned = explicit.to_owned();
                let _ = self.mutate_settings(|s| {
                    if s.ai.export_folder.as_deref() != Some(explicit_owned.as_str()) {
                        s.ai.export_folder = Some(explicit_owned.clone());
                    }
                });
                explicit_owned
            }
            None => {
                let settings = self
                    .settings
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let title = self
                    .get_recording_title(&conversation_id)
                    .unwrap_or_default();
                let turns = self.load_turns(&conversation_id);
                let rule_folder =
                    ai::match_project_rule(&settings.ai.project_rules, &title, &turns).and_then(
                        |r| {
                            r.export_folder
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                        },
                    );
                rule_folder
                    .or_else(|| {
                        settings
                            .ai
                            .export_folder
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                    })
                    .ok_or_else(|| "EXPORT_FOLDER_NOT_SET".to_owned())?
            }
        };
        self.export_notes_to_folder(&conversation_id, Path::new(&folder))
    }

    pub(super) fn export_notes_to_folder(
        &self,
        conversation_id: &str,
        base_dir: &Path,
    ) -> Result<String, String> {
        let notes = self.load_notes(conversation_id);
        let legacy_analysis = self.load_analysis(conversation_id);
        let title = self
            .get_recording_title(conversation_id)
            .unwrap_or_else(|| "meeting".to_owned());
        let created_ms: i64 = self
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .query_row(
                "SELECT created_at_ms FROM recordings WHERE id = ?1",
                params![conversation_id],
                |row| row.get(0),
            )
            .unwrap_or_else(|_| now_unix_ms());
        let ui_lang = lock_or_recover(&self.settings).ui_language.clone();
        let legacy_md = legacy_analysis
            .as_ref()
            .map(|a| ai::render_analysis_markdown(a, &ui_lang));
        write_notes_export_dir(
            base_dir,
            conversation_id,
            &title,
            created_ms,
            &notes,
            legacy_md.as_deref(),
        )
    }

    pub fn propose_ai_config(
        &self,
        instruction: String,
        ai_override: Option<ai::AiSettings>,
    ) -> Result<ai::AiConfigProposal, String> {
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(ai_cfg) = ai_override {
            settings.ai = ai_cfg;
        }
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI provider is disabled in Settings".to_owned());
        }
        self.ensure_managed_llama_running(&mut settings.ai, settings.backend)?;
        let ai_log_path = self.data_root.join("ai.log");
        ai::propose_settings_patch(
            &settings,
            &instruction,
            &settings.ui_language,
            Some(&ai_log_path),
        )
    }

    pub fn build_ai_config_prompt(&self, ui_language: Option<String>) -> String {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let lang = ui_language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.ui_language);
        ai::build_external_config_prompt(lang)
    }
}

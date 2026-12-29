use std::{
    fs::{self},
    path::PathBuf,
    sync::{Arc, PoisonError},
    time::{Duration, UNIX_EPOCH},
};

use rusqlite::params;
use voxi_domain::{ConversationId, TranscriptTurn};
use voxi_recorder::materialize_dual_track;
use voxi_whisper::{
    decode_audio_file, is_valid_gguf_file, path_size_bytes, transcribe_dual_track_flac,
    transcribe_single_track_pcm, write_mono_48k_flac, AsrEngine, ModelId, SherpaModelKind,
    TranscribeEngine, TranscribeOptions,
};

use super::{screenshots::load_recovered_visual_session, types::*, *};
use crate::ai::{self, AiProvider};

impl AppBackend {
    pub fn re_transcribe(
        self: &Arc<Self>,
        conversation_id: String,
    ) -> Result<DesktopViewState, String> {
        ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Stop recording before transcribing".to_owned());
        }
        if self
            .analyzing_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(conversation_id.as_str())
        {
            return Err("Wait for AI analysis to finish".to_owned());
        }
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(opts) = self.build_transcribe_options(&settings) else {
            return Err(
                "Whisper engine or selected model is not ready. Open Settings to configure."
                    .to_owned(),
            );
        };
        {
            let mut proc_slot = self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if proc_slot.is_some() {
                return Err("Transcription is already running".to_owned());
            }
            let ui_lang = &settings.ui_language;
            *proc_slot = Some(ProcessingStatusView {
                conversation_id: conversation_id.clone(),
                stage_label: if ui_lang == "en" {
                    "Preparing audio…".to_owned()
                } else {
                    "Подготовка аудио…".to_owned()
                },
                completed_segments: 0,
                total_segments: 1,
                percent: 5,
            });
        }
        *self
            .selected_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(conversation_id.clone());
        if let Err(err) = self.update_recording_status(&conversation_id, "processing", None) {
            *lock_or_recover(&self.processing) = None;
            *lock_or_recover(&self.last_error) = Some(err.clone());
            self.emit_current();
            return Err(err);
        }
        self.invalidate_recordings_cache();
        self.spawn_post_call_transcription(conversation_id, opts, settings.ui_language);
        Ok(self.emit_current())
    }

    pub(super) fn spawn_post_call_transcription(
        self: &Arc<Self>,
        conversation_id: String,
        mut options: TranscribeOptions,
        ui_lang: String,
    ) {
        for att in self.load_attendees(&conversation_id) {
            let name = att.name.trim();
            if !name.is_empty()
                && !options
                    .vocabulary
                    .iter()
                    .any(|v| v.eq_ignore_ascii_case(name))
            {
                options.vocabulary.push(name.to_owned());
            }
        }

        *self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
            conversation_id: conversation_id.clone(),
            stage_label: if ui_lang == "en" {
                "Preparing audio…".to_owned()
            } else {
                "Подготовка аудио…".to_owned()
            },
            completed_segments: 0,
            total_segments: 1,
            percent: 5,
        });

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            struct PostCallProcessingGuard {
                backend: Arc<AppBackend>,
                conversation_id: String,
                cleared: bool,
            }
            impl Drop for PostCallProcessingGuard {
                fn drop(&mut self) {
                    if !self.cleared {
                        *lock_or_recover(&self.backend.processing) = None;
                        let msg = "Transcription worker terminated unexpectedly".to_owned();
                        let _ = self.backend.update_recording_status(
                            &self.conversation_id,
                            "error",
                            Some(&msg),
                        );
                        *lock_or_recover(&self.backend.last_error) = Some(msg);
                        self.backend.invalidate_recordings_cache();
                        self.backend.emit_current();
                    }
                }
            }

            let mut guard = PostCallProcessingGuard {
                backend: Arc::clone(&this),
                conversation_id: conversation_id.clone(),
                cleared: false,
            };
            let rec_dir = this.recording_dir(&conversation_id);
            let mic_flac = rec_dir.join("microphone.flac");
            let sys_flac = rec_dir.join("system.flac");
            let id_for_progress = conversation_id.clone();
            let this_for_progress = Arc::clone(&this);

            let result = transcribe_dual_track_flac(
                &this.server_manager,
                &mic_flac,
                &sys_flac,
                &options,
                move |progress| {
                    let pct = if progress.total_segments == 0 {
                        100
                    } else {
                        ((progress.completed_segments as f32 / progress.total_segments as f32)
                            * 90.0)
                            .round() as u8
                            + 5
                    };
                    *this_for_progress
                        .processing
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
                        conversation_id: id_for_progress.clone(),
                        stage_label: progress.stage_label,
                        completed_segments: progress.completed_segments,
                        total_segments: progress.total_segments,
                        percent: pct.min(99),
                    });
                    this_for_progress.emit_current();
                },
            );

            *this
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            match result {
                Ok(mut turns) => {
                    let current_settings = lock_or_recover(&this.settings).clone();
                    if current_settings.diarization.enabled
                        && current_settings.diarization.use_calendar_names
                    {
                        let attendees = this.load_attendees(&conversation_id);
                        if !attendees.is_empty() {
                            let prefix = if current_settings.ui_language.eq_ignore_ascii_case("en")
                            {
                                "Speaker "
                            } else {
                                "Собеседник "
                            };
                            let mut speaker_names: Vec<String> = Vec::new();
                            for t in &turns {
                                if t.track == voxi_domain::TrackRole::System
                                    && t.speaker.starts_with(prefix)
                                    && !speaker_names.contains(&t.speaker)
                                {
                                    speaker_names.push(t.speaker.clone());
                                }
                            }
                            if !speaker_names.is_empty() {
                                for t in &mut turns {
                                    if let Some(pos) =
                                        speaker_names.iter().position(|n| n == &t.speaker)
                                    {
                                        if let Some(att) = attendees.get(pos) {
                                            if !att.name.trim().is_empty() {
                                                t.speaker = att.name.trim().to_owned();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let title = this
                        .get_recording_title(&conversation_id)
                        .unwrap_or_else(|| "Запись".to_owned());
                    if let Err(err) =
                        this.save_transcript_files(&conversation_id, &title, &turns, true)
                    {
                        let _ = this.update_recording_status(&conversation_id, "error", Some(&err));
                        *this
                            .last_error
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = Some(err);
                    } else {
                        let _ = this.align_recording_screenshots(&conversation_id, &turns);
                        let _ = this.update_recording_status(&conversation_id, "ready", None);
                        let current_settings = this
                            .settings
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .clone();
                        let (notif_title, notif_body) = if current_settings.ui_language == "en" {
                            ("Transcription ready", title.clone())
                        } else {
                            ("Транскрипция готова", title.clone())
                        };
                        this.emitter.notify_if_unfocused(notif_title, &notif_body);
                        this.maybe_trigger_post_transcription_ai(
                            conversation_id.clone(),
                            &turns,
                            &current_settings,
                        );
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    let _ = this.update_recording_status(&conversation_id, "error", Some(&msg));
                    *this
                        .last_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(msg.clone());
                    let current_lang = this
                        .settings
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .ui_language
                        .clone();
                    let notif_title = if current_lang == "en" {
                        "Transcription failed"
                    } else {
                        "Ошибка транскрипции"
                    };
                    this.emitter.notify_if_unfocused(notif_title, &msg);
                }
            }
            guard.cleared = true;
            this.invalidate_recordings_cache();
            this.emit_current();
        });
    }

    /// Imports external audio/video files (`.mp3`, `.m4a`, `.mp4`, `.wav`, `.flac`, `.ogg`, `.aiff`),
    /// stores them as native Voxi recordings, and transcribes them in a background queue.
    pub fn import_audio_files(
        self: &Arc<Self>,
        paths: Vec<String>,
    ) -> Result<DesktopViewState, String> {
        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Stop recording before importing audio files".to_owned());
        }
        let clean_paths: Vec<PathBuf> = paths
            .into_iter()
            .map(|p| PathBuf::from(p.trim()))
            .filter(|p| p.is_file())
            .collect();
        if clean_paths.is_empty() {
            return Err("No valid audio files selected".to_owned());
        }
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(opts) = self.build_transcribe_options(&settings) else {
            return Err(
                "Speech engine or selected model is not ready. Open Settings to configure."
                    .to_owned(),
            );
        };

        let first_id = ConversationId::new().to_string();
        {
            let mut proc_slot = self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if proc_slot.is_some() {
                return Err("Wait for current transcription to finish".to_owned());
            }
            *self
                .last_error
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            *proc_slot = Some(ProcessingStatusView {
                conversation_id: first_id.clone(),
                stage_label: "Importing audio...".to_owned(),
                completed_segments: 0,
                total_segments: clean_paths.len() as u32,
                percent: 2,
            });
        }
        let initial_state = self.emit_current();

        let this = Arc::clone(self);
        let work = move || {
            struct ClearProcessingGuard {
                backend: Arc<AppBackend>,
                last_imported_id: Option<String>,
                last_err: Option<String>,
                cleared: bool,
            }
            impl Drop for ClearProcessingGuard {
                fn drop(&mut self) {
                    if !self.cleared {
                        *self
                            .backend
                            .processing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = None;
                        if let Some(id) = self.last_imported_id.take() {
                            *self
                                .backend
                                .selected_id
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner) = Some(id);
                        }
                        if let Some(err) = self.last_err.take() {
                            *self
                                .backend
                                .last_error
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner) = Some(err);
                        }
                        self.backend.invalidate_recordings_cache();
                        self.backend.emit_current();
                    }
                }
            }

            let mut guard = ClearProcessingGuard {
                backend: Arc::clone(&this),
                last_imported_id: None,
                last_err: None,
                cleared: false,
            };
            let total_files = clean_paths.len();
            let mut imported_for_ai: Vec<(String, Vec<TranscriptTurn>)> = Vec::new();

            for (idx, path) in clean_paths.into_iter().enumerate() {
                let conv_id = if idx == 0 {
                    ConversationId::parse(&first_id).unwrap_or_else(|_| ConversationId::new())
                } else {
                    ConversationId::new()
                };
                let id_str = conv_id.to_string();
                let title = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Imported Audio")
                    .to_owned();

                *this
                    .processing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
                    conversation_id: id_str.clone(),
                    stage_label: format!("Decoding ({}/{}) {title}...", idx + 1, total_files),
                    completed_segments: 0,
                    total_segments: 1,
                    percent: 5,
                });
                this.emit_current();

                let decoded = match decode_audio_file(&path) {
                    Ok(d) => d,
                    Err(err) => {
                        guard.last_err = Some(format!("{title}: {err}"));
                        continue;
                    }
                };

                let dir = this.recording_dir(&id_str);
                if let Err(err) = fs::create_dir_all(&dir) {
                    guard.last_err = Some(format!("{title}: {err}"));
                    continue;
                }
                let sys_flac = dir.join("system.flac");
                if let Err(err) = write_mono_48k_flac(&sys_flac, &decoded.pcm_48k_mono) {
                    guard.last_err = Some(format!("{title}: {err}"));
                    continue;
                }
                let storage_bytes = path_size_bytes(&dir);
                let created_at_ms = now_unix_ms();
                if let Err(err) = this.upsert_recording_row(
                    &id_str,
                    &title,
                    created_at_ms,
                    decoded.duration_ms,
                    "processing",
                    storage_bytes,
                    None,
                ) {
                    guard.last_err = Some(format!("{title}: {err}"));
                    continue;
                }

                let speaker = if settings.ui_language.eq_ignore_ascii_case("en") {
                    "Audio"
                } else {
                    "Аудио"
                };

                let progress_backend = Arc::clone(&this);
                let progress_id = id_str.clone();
                let transcribed = transcribe_single_track_pcm(
                    &this.server_manager,
                    &decoded.pcm_16k_i16,
                    speaker,
                    &opts,
                    move |prog| {
                        let pct = prog
                            .completed_segments
                            .saturating_mul(90)
                            .checked_div(prog.total_segments)
                            .map(|v| (v.min(95) as u8) + 5)
                            .unwrap_or(10);
                        *progress_backend
                            .processing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
                            conversation_id: progress_id.clone(),
                            stage_label: prog.stage_label,
                            completed_segments: prog.completed_segments,
                            total_segments: prog.total_segments,
                            percent: pct,
                        });
                        progress_backend.emit_current();
                    },
                );

                match transcribed {
                    Ok(turns) => {
                        if let Err(err) = this.save_transcript_files(&id_str, &title, &turns, true)
                        {
                            let _ = this.update_recording_status(&id_str, "error", Some(&err));
                            guard.last_err = Some(err);
                            continue;
                        }
                        let _ = this.update_recording_status(&id_str, "ready", None);
                        this.refresh_recording_storage_bytes(&id_str);
                        this.invalidate_recordings_cache();
                        this.prewarm_audio(&id_str);
                        if !turns.is_empty() && settings.ai.provider != AiProvider::Disabled {
                            imported_for_ai.push((id_str.clone(), turns));
                        }
                        guard.last_imported_id = Some(id_str);
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = this.update_recording_status(&id_str, "error", Some(&msg));
                        this.invalidate_recordings_cache();
                        guard.last_err = Some(msg);
                    }
                }
            }

            *this
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            if let Some(id) = guard.last_imported_id.take() {
                *this
                    .selected_id
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(id);
            }
            if let Some(err) = guard.last_err.take() {
                *this
                    .last_error
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(err);
            }
            guard.cleared = true;
            this.invalidate_recordings_cache();
            this.emit_current();

            // Reset any stale cancellation flag from an earlier unrelated AI run
            // before starting this import batch's post-transcription AI loop.
            if !imported_for_ai.is_empty() {
                let _claim = lock_or_recover(&this.analysis_claim_lock);
                if lock_or_recover(&this.analyzing_id).is_none() {
                    this.analysis_cancel.reset();
                }
            }

            // Run post-transcription AI sequentially so files #2..N aren't dropped by `analyzing_id`,
            // respecting user cancellation across the whole batch and reloading fresh settings.
            for (conv_id, turns) in imported_for_ai {
                if this.analysis_cancel.is_canceled() {
                    break;
                }
                let fresh_settings = lock_or_recover(&this.settings).clone();
                if turns.is_empty() || fresh_settings.ai.provider == AiProvider::Disabled {
                    continue;
                }
                let existing_title = this.get_recording_title(&conv_id).unwrap_or_default();
                let matched_rule = ai::match_project_rule(
                    &fresh_settings.ai.project_rules,
                    &existing_title,
                    &turns,
                );
                if fresh_settings.ai.auto_analyze || matched_rule.is_some() {
                    this.maybe_trigger_post_transcription_ai(conv_id, &turns, &fresh_settings);
                    while lock_or_recover(&this.analyzing_id).is_some() {
                        if this.analysis_cancel.is_canceled() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(120));
                    }
                    if this.analysis_cancel.is_canceled() {
                        break;
                    }
                } else if fresh_settings.ai.auto_title {
                    this.run_auto_title_sync(&conv_id);
                }
            }
        };

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(work);
        } else {
            let _ = std::thread::Builder::new()
                .name("voxi-audio-import".to_owned())
                .spawn(work)
                .map_err(|e| format!("Failed to start audio import worker: {e}"))?;
        }

        Ok(initial_state)
    }

    pub(super) fn build_transcribe_options(
        &self,
        settings: &AppSettings,
    ) -> Option<TranscribeOptions> {
        let engine = match settings.asr_engine {
            AsrEngine::Universal => {
                let model_path = if let Some(custom) = settings
                    .custom_gguf_model_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let p = PathBuf::from(custom);
                    if is_valid_gguf_file(&p) {
                        p
                    } else {
                        return None;
                    }
                } else {
                    let chosen_model = if settings.model_id.engine() == AsrEngine::Universal
                        && self.assets.has_model(settings.model_id)
                    {
                        settings.model_id
                    } else {
                        self.assets
                            .installed_models()
                            .into_iter()
                            .find(|m| m.engine() == AsrEngine::Universal)?
                    };
                    self.assets.model_path(chosen_model)
                };
                TranscribeEngine::Universal {
                    manager: self.universal_manager.clone(),
                    model_path,
                    backend: settings.backend,
                    language: settings.language.clone(),
                }
            }
            AsrEngine::Whisper => {
                let chosen_model = if settings.model_id.engine() == AsrEngine::Whisper
                    && self.assets.has_model(settings.model_id)
                {
                    settings.model_id
                } else {
                    self.assets
                        .installed_models()
                        .into_iter()
                        .find(|m| m.engine() == AsrEngine::Whisper)?
                };
                let server_path = self
                    .assets
                    .find_server_binary(settings.backend, settings.custom_binary_path.as_deref())?;
                TranscribeEngine::Whisper {
                    server_path,
                    model_path: self.assets.model_path(chosen_model),
                    backend: settings.backend,
                    language: settings.language.clone(),
                }
            }
            AsrEngine::GigaAm => {
                let chosen_model = if settings.model_id.engine() == AsrEngine::GigaAm
                    && self.assets.has_model(settings.model_id)
                {
                    settings.model_id
                } else {
                    self.assets
                        .installed_models()
                        .into_iter()
                        .find(|m| m.engine() == AsrEngine::GigaAm)?
                };
                let binary_path = self
                    .assets
                    .find_sherpa_binary(settings.custom_sherpa_path.as_deref())?;
                let dir = self.assets.model_path(chosen_model);
                let model = match chosen_model {
                    ModelId::GigaAmV3E2eCtc => SherpaModelKind::GigaAmCtc {
                        model_path: dir.join("model.int8.onnx"),
                        tokens_path: dir.join("tokens.txt"),
                    },
                    ModelId::GigaAmV3E2eRnnt => SherpaModelKind::GigaAmRnnt {
                        encoder_path: dir.join("encoder.int8.onnx"),
                        decoder_path: dir.join("decoder.onnx"),
                        joiner_path: dir.join("joiner.onnx"),
                        tokens_path: dir.join("tokens.txt"),
                    },
                    _ => return None,
                };
                let threads = std::thread::available_parallelism()
                    .map(usize::from)
                    .unwrap_or(4)
                    .clamp(2, 6);
                TranscribeEngine::Sherpa {
                    binary_path,
                    model,
                    threads,
                }
            }
        };

        let d = &settings.diarization;
        let custom_dir_buf = d
            .custom_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let seg_model = d
            .custom_segmentation_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                self.assets
                    .has_diarization_model(&d.segmentation_model_id)
                    .then(|| self.assets.diarization_model_path(&d.segmentation_model_id))
                    .flatten()
            });
        let emb_model = d
            .custom_embedding_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                self.assets
                    .has_diarization_model(&d.embedding_model_id)
                    .then(|| self.assets.diarization_model_path(&d.embedding_model_id))
                    .flatten()
            });
        let sherpa_bin = self
            .assets
            .find_sherpa_diarizer_binary(custom_dir_buf.as_deref());
        // Map UI sensitivity percent (5..95, higher = more sensitive = lower distance threshold)
        let threshold = 0.24_f32 - (f32::from(d.threshold_percent.clamp(5, 95)) / 100.0) * 0.21_f32;
        let diarization = voxi_whisper::DiarizationOptions {
            enabled: d.enabled,
            provider: d.provider,
            scope: d.scope,
            min_speakers: d.min_speakers,
            max_speakers: d.max_speakers.max(2),
            threshold: threshold.clamp(0.02, 0.40),
            min_segment_ms: d.min_segment_ms,
            sherpa_binary: sherpa_bin,
            segmentation_model: seg_model,
            embedding_model: emb_model,
            custom_dir: custom_dir_buf.clone(),
            endpoint_url: d.endpoint_url.clone(),
            api_key: d.api_key.clone(),
        };

        Some(TranscribeOptions {
            engine,
            vocabulary: settings.custom_vocabulary.clone(),
            remove_filler_words: settings.remove_filler_words,
            deduplicate_echo: settings.deduplicate_echo,
            echo_cancellation_dsp: settings.echo_cancellation_dsp,
            diarize_other_track: diarization.enabled,
            diarization_max_speakers: diarization.max_speakers,
            custom_diarization_dir: custom_dir_buf,
            diarization: Some(diarization),
            speaker_other_prefix: if settings.ui_language.eq_ignore_ascii_case("en") {
                "Speaker".to_owned()
            } else {
                "Собеседник".to_owned()
            },
        })
    }

    pub fn unload_asr_model(&self) {
        self.universal_manager.unload();
        self.server_manager.stop();
    }

    pub(super) fn recover_interrupted_spools(&self) {
        let spool_root = self.data_root.join(SPOOL_DIR);
        let Ok(recovered) = voxi_storage::recover_all(&spool_root) else {
            return;
        };
        let recordings_root = self.data_root.join(RECORDINGS_DIR);
        let ui_lang = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();

        for item in recovered {
            let id_str = item.conversation_id.to_string();
            let already_recorded = self
                .db
                .lock()
                .ok()
                .and_then(|conn| {
                    conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM recordings WHERE id = ?1)",
                        params![id_str],
                        |row| row.get::<_, bool>(0),
                    )
                    .ok()
                })
                .unwrap_or(false);
            if already_recorded || item.state == voxi_storage::RecoveryState::Empty {
                let _ = fs::remove_dir_all(&item.root);
                let _ = fs::remove_dir_all(self.data_root.join(SPOOL_VISUAL_DIR).join(&id_str));
                continue;
            }
            let Ok(storage_sealed) = voxi_storage::seal_recovered(&item) else {
                continue;
            };
            let sealed = voxi_recorder::SealedConversation {
                conversation_id: item.conversation_id,
                root: storage_sealed.root,
                manifest: storage_sealed.manifest,
            };
            let earliest_ms = sealed
                .manifest
                .artifacts
                .iter()
                .filter_map(|art| fs::metadata(item.root.join(&art.relative_path)).ok())
                .filter_map(|m| m.modified().ok())
                .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .min()
                .unwrap_or_else(now_unix_ms);
            if let Ok(materialized) = materialize_dual_track(&sealed, &recordings_root) {
                let visual_spool = self.data_root.join(SPOOL_VISUAL_DIR).join(&id_str);
                let mut remove_visual_spool = true;
                if let Some(recovered_visual) = load_recovered_visual_session(&visual_spool) {
                    if self
                        .finalize_visual_mvp(item.conversation_id, &recovered_visual)
                        .is_err()
                    {
                        remove_visual_spool = false;
                    }
                }
                let rec_dir = self.recording_dir(&id_str);
                let spool_memo_path = item.root.join("memo.md");
                let recovered_memo = fs::read_to_string(&spool_memo_path)
                    .ok()
                    .filter(|s| !s.trim().is_empty());
                if let Some(ref memo) = recovered_memo {
                    let _ = write_file_atomic(&rec_dir.join("memo.md"), memo.as_bytes());
                }
                let title = self.default_recording_title(earliest_ms, &ui_lang);
                let storage_bytes = materialized.microphone.bytes
                    + materialized.system.bytes
                    + path_size_bytes(&rec_dir.join("screenshots"));
                let _ = self.upsert_recording_row(
                    &id_str,
                    &title,
                    earliest_ms,
                    materialized.duration_ms,
                    "recorded",
                    storage_bytes,
                    None,
                );
                if let Some(ref memo) = recovered_memo {
                    let conn = lock_or_recover(&self.db);
                    let _ = conn.execute(
                        "UPDATE recordings SET user_notes = ?1 WHERE id = ?2",
                        params![memo, &id_str],
                    );
                    let _ = crate::graph::sync_memo_fts(&conn, &id_str, memo);
                }
                let _ = fs::remove_dir_all(&item.root);
                if remove_visual_spool {
                    let _ = fs::remove_dir_all(&visual_spool);
                }
                self.invalidate_recordings_cache();
            }
        }
    }
}

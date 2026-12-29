use std::{
    fs::{self},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::Instant,
};

use voxi_capture_api::PcmFrame;
use voxi_domain::{ConversationId, TrackRole};
use voxi_recorder::{materialize_dual_track, RecordRequest};
use voxi_screen_capture::{
    backend::PlatformScreenProvider, session::ScreenCaptureSession, ScreenCaptureMode,
};
use voxi_whisper::{assemble_dialogue, path_size_bytes, LiveTranscriber};

use super::{types::*, *};
use crate::platform;

impl AppBackend {
    pub(super) fn acquire_recording_transition(&self) -> Result<ResetFlag<'_>, String> {
        if self
            .recording_starting
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Recording transition is already in progress".to_owned());
        }
        Ok(ResetFlag(&self.recording_starting))
    }

    pub(super) fn sample_recording_levels(&self) {
        let update_track = |peak: &AtomicU8, level: &AtomicU8| {
            let held = peak.swap(0, Ordering::AcqRel);
            let next = if held > 0 {
                held
            } else {
                let decayed = level.load(Ordering::Acquire).saturating_mul(55) / 100;
                if decayed < 3 {
                    0
                } else {
                    decayed
                }
            };
            level.store(next, Ordering::Release);
        };
        update_track(&self.activity.mic_peak, &self.activity.mic_level);
        update_track(&self.activity.sys_peak, &self.activity.sys_level);
    }

    pub fn is_recording(&self) -> bool {
        lock_or_recover(&self.active_recording).is_some()
    }

    pub async fn start_recording(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        self.start_recording_with_meeting(None).await
    }

    pub async fn start_recording_with_meeting(
        self: &Arc<Self>,
        meeting: Option<crate::calendar::CalendarMeeting>,
    ) -> Result<DesktopViewState, String> {
        let _flag_guard = self.acquire_recording_transition()?;

        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Recording is already in progress".to_owned());
        }
        if self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return Err("Wait for current transcription to finish".to_owned());
        }
        if self.is_dictation_active() {
            return Err("Finish or cancel voice dictation before recording".to_owned());
        }
        *self
            .last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;

        let conversation_id = ConversationId::new();
        let created_at_ms = now_unix_ms();
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        self.activity.mic_level.store(0, Ordering::Release);
        self.activity.sys_level.store(0, Ordering::Release);
        self.activity.mic_peak.store(0, Ordering::Release);
        self.activity.sys_peak.store(0, Ordering::Release);
        self.activity.mic_last_ms.store(0, Ordering::Release);
        self.activity.sys_last_ms.store(0, Ordering::Release);

        let initial_memo = meeting
            .as_ref()
            .and_then(|m| {
                m.brief_markdown.clone().or_else(|| {
                    let conn = lock_or_recover(&self.db);
                    crate::calendar::load_cached_brief(&conn, &m.uid)
                })
            })
            .unwrap_or_default();
        let live_turns = Arc::new(Mutex::new(Vec::new()));
        let live_memo = Arc::new(Mutex::new(initial_memo));
        let live_transcriber = if settings.transcription_mode == TranscriptionMode::Live {
            if let Some(mut opts) = self.build_transcribe_options(&settings) {
                if let Some(ref m) = meeting {
                    for att in &m.attendees {
                        let name = att.name.trim();
                        if !name.is_empty()
                            && !opts.vocabulary.iter().any(|v| v.eq_ignore_ascii_case(name))
                        {
                            opts.vocabulary.push(name.to_owned());
                        }
                    }
                }
                let turns_sink = Arc::clone(&live_turns);
                let transcriber =
                    LiveTranscriber::start(self.server_manager.clone(), opts, move |turn| {
                        let mut guard = turns_sink.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.push(turn);
                        let merged = assemble_dialogue(guard.clone());
                        *guard = merged;
                    });
                Some(transcriber)
            } else {
                None
            }
        } else {
            None
        };

        let live_transcriber_slot = Arc::new(Mutex::new(live_transcriber));
        let stop_ticker = Arc::new(AtomicBool::new(false));
        let screen_session = if settings.screen_capture.mode != ScreenCaptureMode::Off {
            let spool_visual = self
                .data_root
                .join(SPOOL_VISUAL_DIR)
                .join(conversation_id.to_string());
            ScreenCaptureSession::start(
                spool_visual,
                settings.screen_capture.clone(),
                Box::new(PlatformScreenProvider),
            )
            .ok()
            .map(Arc::new)
        } else {
            None
        };

        let activity = Arc::clone(&self.activity);
        let start_instant = self.start_instant;
        let tap_transcriber = Arc::clone(&live_transcriber_slot);
        let tap_screen = screen_session.clone();
        let rec_started_at = Instant::now();

        {
            let mut recorder = self.recorder.lock().await;
            recorder.set_live_tap(Some(Arc::new(move |frame: &PcmFrame| {
                let now_ms = start_instant.elapsed().as_millis() as u64;
                let level = rms_percent(&frame.samples);
                match frame.role {
                    TrackRole::Microphone => {
                        activity.mic_peak.fetch_max(level, Ordering::AcqRel);
                        activity.mic_last_ms.store(now_ms, Ordering::Release);
                    }
                    TrackRole::System => {
                        activity.sys_peak.fetch_max(level, Ordering::AcqRel);
                        activity.sys_last_ms.store(now_ms, Ordering::Release);
                    }
                }
                if level >= 8 {
                    if let Some(screen) = tap_screen.as_ref() {
                        screen.record_vad_speech(
                            frame.role,
                            rec_started_at.elapsed().as_millis() as u64,
                        );
                    }
                }
                if let Ok(guard) = tap_transcriber.lock() {
                    if let Some(live) = guard.as_ref() {
                        live.try_push_audio(frame.role, &frame.samples);
                    }
                }
            })));

            let chosen_mic = if platform::is_clamshell_closed() {
                settings
                    .clamshell_microphone
                    .clone()
                    .or_else(|| settings.preferred_microphone.clone())
            } else {
                settings.preferred_microphone.clone()
            };
            if let Err(err) = recorder
                .record(RecordRequest::new(conversation_id).with_microphone(chosen_mic))
                .await
            {
                recorder.set_live_tap(None);
                if let Some(live) = live_transcriber_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    live.abort();
                }
                if let Some(screen) = screen_session {
                    let captured = screen.stop();
                    let _ = fs::remove_dir_all(captured.spool_dir);
                }
                return Err(err.to_string());
            }
        }

        let keep_awake = platform::KeepAwakeGuard::acquire();
        *self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(ActiveRecordingContext {
            conversation_id,
            started_at: rec_started_at,
            created_at_ms,
            live_turns,
            live_memo,
            meeting,
            live_transcriber: live_transcriber_slot,
            screen_session,
            stop_ticker: Arc::clone(&stop_ticker),
            _keep_awake: keep_awake,
        });

        let this = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(90));
            let mut silent_ticks = 0_u64;
            let mut silence_prompted = false;
            while !stop_ticker.load(Ordering::Acquire) {
                interval.tick().await;
                if stop_ticker.load(Ordering::Acquire) {
                    break;
                }
                this.sample_recording_levels();
                let mic_lv = this.activity.mic_level.load(Ordering::Acquire);
                let sys_lv = this.activity.sys_level.load(Ordering::Acquire);
                let silence_mins = lock_or_recover(&this.settings).silence_auto_stop_minutes;
                if silence_mins > 0 && rec_started_at.elapsed().as_secs() >= 30 {
                    if mic_lv <= 2 && sys_lv <= 2 {
                        silent_ticks = silent_ticks.saturating_add(1);
                        let threshold_ticks = u64::from(silence_mins) * 60 * 1000 / 90;
                        if silent_ticks >= threshold_ticks && !silence_prompted {
                            silence_prompted = true;
                            this.emitter.emit_silence_prompt(silent_ticks * 90 / 1000);
                        }
                    } else {
                        silent_ticks = 0;
                        silence_prompted = false;
                    }
                }
                this.emit_current();
            }
        });

        Ok(self.emit_current())
    }

    pub async fn stop_recording(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        self.stop_recording_inner(true).await
    }

    pub async fn stop_recording_for_shutdown(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        self.stop_recording_inner(false).await
    }

    pub(super) async fn stop_recording_inner(
        self: &Arc<Self>,
        auto_transcribe: bool,
    ) -> Result<DesktopViewState, String> {
        let _flag_guard = self.acquire_recording_transition()?;

        if self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            return Err("No active recording".to_owned());
        }

        let stop_res = {
            let mut recorder = self.recorder.lock().await;
            recorder.set_live_tap(None);
            recorder.stop().await.map_err(|e| e.to_string())
        };

        let ctx = lock_or_recover(&self.active_recording)
            .take()
            .ok_or_else(|| "No active recording".to_owned())?;
        ctx.stop_ticker.store(true, Ordering::Release);
        let captured_visual = match ctx.screen_session.clone() {
            Some(screen) => tokio::task::spawn_blocking(move || screen.stop())
                .await
                .ok(),
            None => None,
        };

        let sealed = match stop_res {
            Ok(sealed) => sealed,
            Err(err) => {
                if let Some(live) = ctx
                    .live_transcriber
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    live.abort();
                }
                if let Some(visual) = captured_visual {
                    let _ = fs::remove_dir_all(&visual.spool_dir);
                }
                *self
                    .processing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                *self
                    .last_error
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(err.clone());
                self.emit_current();
                return Err(err);
            }
        };

        let id_str = sealed.conversation_id.to_string();
        let ui_lang = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_language
            .clone();
        *self
            .processing
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
            conversation_id: id_str.clone(),
            stage_label: if ui_lang == "en" {
                "Finalizing audio…".to_owned()
            } else {
                "Финализация аудио…".to_owned()
            },
            completed_segments: 0,
            total_segments: 1,
            percent: 10,
        });
        self.emit_current();

        let recordings_root = self.data_root.join(RECORDINGS_DIR);
        let mat_root = recordings_root.clone();
        let mat_res =
            tokio::task::spawn_blocking(move || materialize_dual_track(&sealed, &mat_root))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("Failed to finalize audio tracks: {e}")));
        let materialized = match mat_res {
            Ok(m) => m,
            Err(err) => {
                if let Some(live) = ctx
                    .live_transcriber
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    live.abort();
                }
                if let Some(visual) = captured_visual {
                    let _ = fs::remove_dir_all(&visual.spool_dir);
                }
                *self
                    .processing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                *self
                    .last_error
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(err.clone());
                self.emit_current();
                return Err(err);
            }
        };

        let live_memo_text = {
            let mem = lock_or_recover(&ctx.live_memo).clone();
            if mem.trim().is_empty() {
                fs::read_to_string(self.data_root.join(SPOOL_DIR).join(&id_str).join("memo.md"))
                    .unwrap_or_default()
            } else {
                mem
            }
        };
        let _ = fs::remove_dir_all(self.data_root.join(SPOOL_DIR).join(&id_str));
        if let Some(visual) = captured_visual {
            if !visual.vad_markers.is_empty() {
                lock_or_recover(&self.pending_vad_markers)
                    .insert(id_str.clone(), visual.vad_markers.clone());
            }
            if self
                .finalize_visual_mvp(ctx.conversation_id, &visual)
                .is_ok()
            {
                let _ = fs::remove_dir_all(&visual.spool_dir);
            }
        }
        let rec_dir = self.recording_dir(&id_str);
        if !live_memo_text.trim().is_empty() {
            let _ = write_file_atomic(&rec_dir.join("memo.md"), live_memo_text.as_bytes());
        }
        let storage_bytes = materialized.microphone.bytes
            + materialized.system.bytes
            + path_size_bytes(&rec_dir.join("screenshots"))
            + path_size_bytes(&rec_dir.join("filmstrip"));
        let default_title = ctx
            .meeting
            .as_ref()
            .map(|m| m.title.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.default_recording_title(ctx.created_at_ms, &ui_lang));

        let initial_status = if auto_transcribe {
            "processing"
        } else {
            "recorded"
        };
        if let Err(err) = self.upsert_recording_row(
            &id_str,
            &default_title,
            ctx.created_at_ms,
            materialized.duration_ms,
            initial_status,
            storage_bytes,
            None,
        ) {
            if let Some(live) = ctx
                .live_transcriber
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            {
                live.abort();
            }
            *self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            self.invalidate_recordings_cache();
            self.emit_current();
            return Err(err);
        }
        if let Some(ref meeting) = ctx.meeting {
            let attendees_json =
                serde_json::to_string(&meeting.attendees).unwrap_or_else(|_| "[]".to_owned());
            {
                let conn = lock_or_recover(&self.db);
                let _ = conn.execute(
                    "UPDATE recordings SET calendar_event_uid = ?1, attendees_json = ?2 WHERE id = ?3",
                    rusqlite::params![&meeting.uid, &attendees_json, &id_str],
                );
            }
            for att in &meeting.attendees {
                self.upsert_person(&att.name, att.email.as_deref());
            }
        }
        if !live_memo_text.trim().is_empty() {
            let conn = lock_or_recover(&self.db);
            let _ = conn.execute(
                "UPDATE recordings SET user_notes = ?1 WHERE id = ?2",
                rusqlite::params![&live_memo_text, &id_str],
            );
            let _ = crate::graph::sync_memo_fts(&conn, &id_str, &live_memo_text);
        }
        self.invalidate_recordings_cache();
        *self
            .selected_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(id_str.clone());

        let live_opt = ctx
            .live_transcriber
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if !auto_transcribe {
            if let Some(live) = live_opt {
                live.abort();
            }
            *self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            return Ok(self.emit_current());
        }

        if let Some(live) = live_opt {
            *self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(ProcessingStatusView {
                conversation_id: id_str.clone(),
                stage_label: if ui_lang == "en" {
                    "Finishing transcription…".to_owned()
                } else {
                    "Завершение транскрипции…".to_owned()
                },
                completed_segments: 0,
                total_segments: 1,
                percent: 85,
            });
            self.emit_current();

            let finished = match tokio::task::spawn_blocking(move || live.finish()).await {
                Ok(res) => res,
                Err(err) => {
                    *self
                        .processing
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = None;
                    let msg = err.to_string();
                    let _ = self.update_recording_status(&id_str, "error", Some(&msg));
                    *self
                        .last_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(msg.clone());
                    self.invalidate_recordings_cache();
                    self.emit_current();
                    return Err(msg);
                }
            };
            *self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;

            match finished {
                Ok(turns) => {
                    if let Err(err) =
                        self.save_transcript_files(&id_str, &default_title, &turns, true)
                    {
                        let _ = self.update_recording_status(&id_str, "error", Some(&err));
                        *lock_or_recover(&self.last_error) = Some(err.clone());
                        self.invalidate_recordings_cache();
                        self.emit_current();
                        return Err(err);
                    }
                    let _ = self.align_recording_screenshots(&id_str, &turns);
                    if let Err(err) = self.update_recording_status(&id_str, "ready", None) {
                        *lock_or_recover(&self.last_error) = Some(err.clone());
                        self.invalidate_recordings_cache();
                        self.emit_current();
                        return Err(err);
                    }
                    self.invalidate_recordings_cache();
                    let settings = self
                        .settings
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone();
                    self.maybe_trigger_post_transcription_ai(id_str.clone(), &turns, &settings);
                }
                Err(err) => {
                    self.update_recording_status(&id_str, "error", Some(&err.to_string()))?;
                    self.invalidate_recordings_cache();
                    *self
                        .last_error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(err.to_string());
                }
            }
            return Ok(self.emit_current());
        }

        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(opts) = self.build_transcribe_options(&settings) {
            self.spawn_post_call_transcription(id_str, opts, settings.ui_language);
        } else {
            *self
                .processing
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            self.update_recording_status(&id_str, "recorded", None)?;
            self.invalidate_recordings_cache();
        }

        Ok(self.emit_current())
    }

    pub fn save_live_memo(&self, markdown: String) -> Result<(), String> {
        let (conv_id_str, bounded) = {
            let active = lock_or_recover(&self.active_recording);
            let Some(ctx) = active.as_ref() else {
                return Err("No active recording".to_owned());
            };
            let bounded: String = markdown.chars().take(64_000).collect();
            *lock_or_recover(&ctx.live_memo) = bounded.clone();
            (ctx.conversation_id.to_string(), bounded)
        };
        let memo_path = self
            .data_root
            .join(SPOOL_DIR)
            .join(conv_id_str)
            .join("memo.md");
        write_file_atomic(&memo_path, bounded.as_bytes())
    }

    pub fn add_live_bookmark(
        self: &Arc<Self>,
        label: Option<String>,
    ) -> Result<LiveBookmarkResult, String> {
        let (conv_id_str, elapsed_ms, next_memo, has_active_screen) = {
            let active = lock_or_recover(&self.active_recording);
            let Some(ctx) = active.as_ref() else {
                return Err("No active recording".to_owned());
            };
            let elapsed_ms = ctx.started_at.elapsed().as_millis() as u64;
            let mm_ss = voxi_whisper::format_timestamp_mm_ss(elapsed_ms);
            let text = label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Bookmark");
            let line = format!("- [{mm_ss}] {text}");
            let mut memo = lock_or_recover(&ctx.live_memo);
            if !memo.is_empty() && !memo.ends_with('\n') {
                memo.push('\n');
            }
            memo.push_str(&line);
            memo.push('\n');
            let screen_on = ctx
                .screen_session
                .as_ref()
                .is_some_and(|s| !s.status().paused);
            (
                ctx.conversation_id.to_string(),
                elapsed_ms,
                memo.clone(),
                screen_on,
            )
        };
        let memo_path = self
            .data_root
            .join(SPOOL_DIR)
            .join(conv_id_str)
            .join("memo.md");
        write_file_atomic(&memo_path, next_memo.as_bytes())?;
        if has_active_screen {
            let _ = self.capture_screenshot_now();
        }
        self.emit_current();
        Ok(LiveBookmarkResult {
            timestamp_ms: elapsed_ms,
            memo: next_memo,
        })
    }

    pub(super) fn prewarm_audio(&self, conversation_id: &str) {
        if let (Some(server), Ok(conv_id)) =
            (&self.audio_server, ConversationId::parse(conversation_id))
        {
            server.prewarm(conv_id);
        }
    }
}

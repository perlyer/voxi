mod ai_notes;
mod ai_ops;
mod dictation;
mod library;
mod llama_ops;
mod persistence;
mod recording;
mod screenshots;
mod settings;
#[cfg(test)]
mod tests;
mod transcription;
mod types;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::{Instant, SystemTime},
};

use rusqlite::Connection;
use voxi_recorder::RecorderService;
use voxi_whisper::{
    is_valid_gguf_file, AsrEngine, DownloadProgress, PreflightReport, UniversalAsrManager,
    WhisperAssets, WhisperServerManager,
};

pub use self::dictation::{
    DictationHistoryItem, DictationPhase, DictationStatusView, DICTATION_STATE_EVENT,
};
use self::types::{ActiveRecordingContext, ActivityMetrics, ACTIVITY_WINDOW_MS};
pub use self::types::{
    AudioTracksAvailability, BatchProgressView, CallDetectedPayload, DesktopStage,
    DesktopViewState, EngineStatusView, LiveBookmarkResult, NullEmitter, ProcessingStatusView,
    RecordingStatusView, RecordingSummary, StateEmitter, StorageItem, TauriEmitter,
    ASK_CHUNK_EVENT, CALL_DETECTED_EVENT, CALL_SILENCE_PROMPT_EVENT, STATE_EVENT,
};
pub(crate) use crate::settings_store::{load_settings, save_settings_atomic};
pub use crate::settings_store::{AppSettings, ShortcutsSettings, TranscriptionMode};
pub(crate) use crate::storage_io::{
    create_private_dir_all, load_turns_from_dir, lock_or_recover, notes_json_has_entries,
    read_file_fingerprint, resolve_safe_recording_path, set_private_file_permissions,
    write_file_atomic, write_notes_export_dir, DB_FILE, NOTES_DIR, NOTES_FILE, RECORDINGS_DIR,
    SCREENSHOTS_FILE, SETTINGS_FILE, SPOOL_DIR, SPOOL_VISUAL_DIR, WHISPER_DIR,
};
use crate::{
    ai::{self, CancelSignal},
    audio_stream::AudioStreamServer,
    capture::PlatformCaptureAdapter,
    graph,
    llama::{self, LlamaServerManager, LlamaStatusView},
    storage_io::now_unix_ms,
};
use voxi_screen_capture::{align::prune_filmstrip_storage, VadSpeechMarker};

pub struct AppBackend {
    pub(in crate::state) data_root: PathBuf,
    pub(in crate::state) assets: WhisperAssets,
    pub(in crate::state) universal_manager: UniversalAsrManager,
    pub(in crate::state) server_manager: WhisperServerManager,
    pub(in crate::state) llama_manager: LlamaServerManager,
    pub(in crate::state) audio_server: Option<AudioStreamServer>,
    pub(in crate::state) emitter: Arc<dyn StateEmitter>,
    pub(in crate::state) db: Mutex<Connection>,
    pub(in crate::state) settings: Mutex<AppSettings>,
    pub(in crate::state) settings_fingerprint: Mutex<Option<(SystemTime, u64)>>,
    pub(in crate::state) settings_write_lock: Mutex<()>,
    pub(in crate::state) notes_io_lock: Mutex<()>,
    pub(in crate::state) snapshot_emit_lock: Mutex<()>,
    pub(in crate::state) analysis_claim_lock: Mutex<()>,
    pub(in crate::state) cached_preflight: Mutex<PreflightReport>,
    pub(in crate::state) cached_llama_bin: Mutex<Option<PathBuf>>,
    pub(in crate::state) cached_recordings: Mutex<Vec<RecordingSummary>>,
    pub(in crate::state) recordings_cache_dirty: AtomicBool,
    pub(in crate::state) recorder: tokio::sync::Mutex<RecorderService<PlatformCaptureAdapter>>,
    pub(in crate::state) recording_starting: AtomicBool,
    pub(in crate::state) active_recording: Mutex<Option<ActiveRecordingContext>>,
    pub(in crate::state) activity: Arc<ActivityMetrics>,
    pub(in crate::state) start_instant: Instant,
    pub(in crate::state) download_cancel: Arc<AtomicBool>,
    pub(in crate::state) download_progress: Mutex<Option<DownloadProgress>>,
    pub(in crate::state) batch_cancel: Arc<CancelSignal>,
    pub(in crate::state) batch_run_id: AtomicU64,
    pub(in crate::state) batch_progress: Mutex<Option<BatchProgressView>>,
    pub(in crate::state) processing: Mutex<Option<ProcessingStatusView>>,
    pub(in crate::state) analyzing_id: Mutex<Option<String>>,
    pub(in crate::state) analysis_stage: Mutex<Option<String>>,
    pub(in crate::state) analysis_cancel: Arc<CancelSignal>,
    pub(in crate::state) analysis_run_id: AtomicU64,
    pub(in crate::state) ask_cancel: Arc<CancelSignal>,
    pub(in crate::state) dismissed_call_key: Mutex<Option<String>>,
    pub(in crate::state) dictation: dictation::DictationState,
    pub(in crate::state) selected_id: Mutex<Option<String>>,
    pub(in crate::state) pending_vad_markers: Mutex<HashMap<String, Vec<VadSpeechMarker>>>,
    pub(in crate::state) last_error: Mutex<Option<String>>,
    pub(in crate::state) revision: AtomicU64,
}

impl AppBackend {
    pub fn open(data_root: PathBuf, emitter: Arc<dyn StateEmitter>) -> Result<Arc<Self>, String> {
        create_private_dir_all(&data_root).map_err(|e| e.to_string())?;
        create_private_dir_all(&data_root.join(RECORDINGS_DIR)).map_err(|e| e.to_string())?;
        create_private_dir_all(&data_root.join(SPOOL_DIR)).map_err(|e| e.to_string())?;
        create_private_dir_all(&data_root.join(SPOOL_VISUAL_DIR)).map_err(|e| e.to_string())?;

        let assets = WhisperAssets::new(data_root.join(WHISPER_DIR));
        let db_path = data_root.join(DB_FILE);
        let conn = Connection::open(&db_path).map_err(|e| e.to_string())?;
        set_private_file_permissions(&db_path);
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            CREATE TABLE IF NOT EXISTS recordings (
                id TEXT PRIMARY KEY,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL,
                error_message TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_recordings_created_at ON recordings(created_at_ms DESC);
            CREATE TABLE IF NOT EXISTS analyses (
                conversation_id TEXT PRIMARY KEY,
                generated_at_ms INTEGER NOT NULL,
                model TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS screenshots (
                id TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                end_timestamp_ms INTEGER NOT NULL,
                relative_path TEXT NOT NULL,
                filmstrip_path TEXT,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                app_name TEXT,
                window_title TEXT,
                trigger TEXT NOT NULL,
                status TEXT NOT NULL,
                score_bps INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                caption TEXT,
                ocr_text TEXT,
                linked_turn_index INTEGER,
                annotations_json TEXT NOT NULL,
                has_redaction INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (conversation_id, id)
            );
            CREATE INDEX IF NOT EXISTS idx_screenshots_conv_ts ON screenshots(conversation_id, timestamp_ms ASC);",
        )
        .map_err(|e| e.to_string())?;
        let settings_path = data_root.join(SETTINGS_FILE);
        let settings = load_settings(&settings_path);
        graph::init_graph_schema(&conn)?;
        graph::backfill_from_storage_for_lang(
            &conn,
            &data_root.join(RECORDINGS_DIR),
            &settings.ui_language,
        )?;
        let settings_fingerprint = read_file_fingerprint(&settings_path);
        let universal_manager = UniversalAsrManager::new(settings.model_unload_timeout_secs);
        let cached_preflight = assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        let cached_llama_bin = llama::find_llama_server_binary(&data_root);
        let recorder =
            RecorderService::new(PlatformCaptureAdapter::default(), data_root.join(SPOOL_DIR));
        let activity = Arc::new(ActivityMetrics::default());
        let start_instant = Instant::now();
        let audio_server = AudioStreamServer::start(data_root.clone()).ok();

        let backend = Arc::new(Self {
            data_root,
            assets,
            universal_manager,
            server_manager: WhisperServerManager::new(),
            llama_manager: LlamaServerManager::new(),
            audio_server,
            emitter,
            db: Mutex::new(conn),
            settings: Mutex::new(settings),
            settings_fingerprint: Mutex::new(settings_fingerprint),
            settings_write_lock: Mutex::new(()),
            notes_io_lock: Mutex::new(()),
            snapshot_emit_lock: Mutex::new(()),
            analysis_claim_lock: Mutex::new(()),
            cached_preflight: Mutex::new(cached_preflight),
            cached_llama_bin: Mutex::new(cached_llama_bin),
            cached_recordings: Mutex::new(Vec::new()),
            recordings_cache_dirty: AtomicBool::new(true),
            recorder: tokio::sync::Mutex::new(recorder),
            recording_starting: AtomicBool::new(false),
            active_recording: Mutex::new(None),
            activity,
            start_instant,
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_progress: Mutex::new(None),
            batch_cancel: Arc::new(CancelSignal::new()),
            batch_run_id: AtomicU64::new(0),
            batch_progress: Mutex::new(None),
            processing: Mutex::new(None),
            analyzing_id: Mutex::new(None),
            analysis_stage: Mutex::new(None),
            analysis_cancel: Arc::new(CancelSignal::new()),
            analysis_run_id: AtomicU64::new(0),
            ask_cancel: Arc::new(CancelSignal::new()),
            dismissed_call_key: Mutex::new(None),
            dictation: dictation::DictationState::default(),
            selected_id: Mutex::new(None),
            pending_vad_markers: Mutex::new(HashMap::new()),
            last_error: Mutex::new(None),
            revision: AtomicU64::new(1),
        });

        backend.recover_interrupted_spools();
        backend.apply_retention_policy();
        {
            let sc = lock_or_recover(&backend.settings).screen_capture.clone();
            let _ = prune_filmstrip_storage(
                &backend.data_root.join(RECORDINGS_DIR),
                sc.filmstrip_retention_days,
                sc.disk_budget_mb,
            );
        }

        // Select newest recording if one exists.
        if let Some(first) = backend.list_recordings().into_iter().next() {
            backend.prewarm_audio(&first.conversation_id);
            *lock_or_recover(&backend.selected_id) = Some(first.conversation_id);
        }

        Ok(backend)
    }

    pub fn start_idle_reaper(backend: &Arc<Self>) {
        let weak = Arc::downgrade(backend);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                interval.tick().await;
                let Some(backend) = weak.upgrade() else {
                    break;
                };
                if lock_or_recover(&backend.active_recording).is_some()
                    || lock_or_recover(&backend.processing).is_some()
                {
                    continue;
                }
                backend.server_manager.stop_if_idle();
            }
        });
    }

    /// Background active-call detector (reads OS mic-in-use metadata only — never records audio).
    pub fn start_call_detector(backend: &Arc<Self>) {
        let weak = Arc::downgrade(backend);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(2_500));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut consecutive_key: Option<String> = None;
            let mut consecutive_hits = 0_u8;
            let mut notified_key: Option<String> = None;
            loop {
                interval.tick().await;
                let Some(backend) = weak.upgrade() else {
                    break;
                };
                let (enabled, auto_start, ignored, ui_lang) = {
                    let s = lock_or_recover(&backend.settings);
                    (
                        s.call_detection_enabled,
                        s.call_detection_auto_start,
                        s.call_detection_ignored_apps.clone(),
                        s.ui_language.clone(),
                    )
                };
                if !enabled
                    || backend.is_recording()
                    || lock_or_recover(&backend.processing).is_some()
                {
                    consecutive_hits = 0;
                    consecutive_key = None;
                    continue;
                }
                let detected =
                    tokio::task::spawn_blocking(crate::platform::detect_external_mic_session)
                        .await
                        .ok()
                        .flatten();
                let Some(session) = detected else {
                    consecutive_hits = 0;
                    consecutive_key = None;
                    notified_key = None;
                    *lock_or_recover(&backend.dismissed_call_key) = None;
                    continue;
                };
                if crate::platform::is_app_ignored(&session.app_name, &ignored) {
                    continue;
                }
                if lock_or_recover(&backend.dismissed_call_key).as_deref()
                    == Some(session.session_key.as_str())
                {
                    continue;
                }
                if consecutive_key.as_deref() == Some(session.session_key.as_str()) {
                    consecutive_hits = consecutive_hits.saturating_add(1);
                } else {
                    consecutive_key = Some(session.session_key.clone());
                    consecutive_hits = 1;
                }
                if consecutive_hits >= 2
                    && notified_key.as_deref() != Some(session.session_key.as_str())
                {
                    notified_key = Some(session.session_key.clone());
                    let payload = crate::state::types::CallDetectedPayload {
                        app_name: session.app_name.clone(),
                        session_key: session.session_key.clone(),
                        auto_start_secs: if auto_start { Some(5) } else { None },
                    };
                    backend.emitter.emit_call_detected(&payload);
                    let (title, body) = if ui_lang.eq_ignore_ascii_case("en") {
                        (
                            "Call detected — start recording?",
                            format!("{} is using your microphone.", session.app_name),
                        )
                    } else {
                        (
                            "Обнаружен созвон — начать запись?",
                            format!("{} использует ваш микрофон.", session.app_name),
                        )
                    };
                    backend.emitter.notify_if_unfocused(title, &body);
                }
            }
        });
    }

    pub fn dismiss_detected_call(&self, session_key: String) {
        *lock_or_recover(&self.dismissed_call_key) = Some(session_key);
    }

    pub fn ignore_call_detection_app(&self, app_name: String) -> Result<DesktopViewState, String> {
        let clean = app_name.trim().to_owned();
        if clean.is_empty() {
            return Ok(self.emit_current());
        }
        self.mutate_settings(|s| {
            if !crate::platform::is_app_ignored(&clean, &s.call_detection_ignored_apps) {
                s.call_detection_ignored_apps.push(clean);
            }
        })
    }

    pub fn is_tray_memory_saver_enabled(&self) -> bool {
        lock_or_recover(&self.settings).tray_memory_saver
    }

    pub fn dictation_hud_position(&self) -> String {
        lock_or_recover(&self.settings)
            .dictation_hud_position
            .clone()
    }

    pub fn is_idle_for_tray_saver(&self) -> bool {
        lock_or_recover(&self.active_recording).is_none()
            && lock_or_recover(&self.processing).is_none()
            && lock_or_recover(&self.analyzing_id).is_none()
            && lock_or_recover(&self.batch_progress).is_none()
            && !self.is_dictation_active()
    }

    pub fn get_upcoming_meetings(
        &self,
        request_access: bool,
    ) -> Result<Vec<crate::calendar::CalendarMeeting>, String> {
        let cal_settings = lock_or_recover(&self.settings).calendar.clone();
        let now_ms = now_unix_ms();
        let from_ms = now_ms.saturating_sub(30 * 60 * 1000);
        let to_ms = now_ms.saturating_add(48 * 3600 * 1000);
        let mut meetings = crate::calendar::fetch_upcoming_meetings_unlocked(
            &cal_settings,
            from_ms,
            to_ms,
            request_access,
        )?;
        let conn = lock_or_recover(&self.db);
        crate::calendar::attach_cached_briefs(&conn, &mut meetings);
        Ok(meetings)
    }

    pub fn generate_meeting_brief(
        &self,
        meeting: crate::calendar::CalendarMeeting,
    ) -> Result<(String, Vec<String>), String> {
        let mut settings = lock_or_recover(&self.settings).clone();
        if settings.ai.provider != crate::ai::AiProvider::Disabled {
            let _ = self.ensure_managed_llama_running(&mut settings.ai, settings.backend);
        }
        let ai_log_path = self.data_root.join("ai.log");
        let ctx = {
            let conn = lock_or_recover(&self.db);
            crate::calendar::brief::collect_brief_context(&conn, &meeting)
        };
        let brief = crate::calendar::brief::render_pre_meeting_brief(
            &meeting,
            &ctx,
            &settings.ai,
            &settings.ui_language,
            Some(&ai_log_path),
        )?;
        {
            let conn = lock_or_recover(&self.db);
            crate::calendar::brief::save_cached_brief(&conn, &meeting, &brief, &ctx.related_ids)?;
        }
        Ok((brief, ctx.related_ids))
    }

    /// Periodically generates pre-meeting briefs for upcoming meetings with attendees.
    pub fn start_calendar_brief_scheduler(backend: &Arc<Self>) {
        let weak = Arc::downgrade(backend);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let Some(backend) = weak.upgrade() else {
                    break;
                };
                let (enabled, auto_brief, mins_before, ui_lang) = {
                    let s = lock_or_recover(&backend.settings);
                    (
                        s.calendar.enabled,
                        s.calendar.auto_brief_enabled,
                        s.calendar.auto_brief_minutes_before,
                        s.ui_language.clone(),
                    )
                };
                if !enabled || !auto_brief {
                    continue;
                }
                let cloned = Arc::clone(&backend);
                let _ = tokio::task::spawn_blocking(move || {
                    let Ok(meetings) = cloned.get_upcoming_meetings(false) else {
                        return;
                    };
                    let now_ms = now_unix_ms();
                    let window_ms = i64::from(mins_before.max(5)) * 60 * 1000;
                    for m in meetings {
                        if m.attendees.is_empty() || m.brief_markdown.is_some() {
                            continue;
                        }
                        if m.start_ms >= now_ms
                            && m.start_ms <= now_ms + window_ms
                            && cloned.generate_meeting_brief(m.clone()).is_ok()
                        {
                            let (title, body) = if ui_lang.eq_ignore_ascii_case("en") {
                                ("Pre-meeting brief ready", m.title)
                            } else {
                                ("Бриф к встрече готов", m.title)
                            };
                            cloned.emitter.notify_if_unfocused(title, &body);
                        }
                    }
                })
                .await;
            }
        });
    }

    /// Watches `settings.json` for external updates (for example via `Voxi --mcp`)
    /// so new templates, project rules, and flags appear in the open UI immediately
    /// without restarting the application.
    pub fn start_settings_watcher(backend: &Arc<Self>) {
        let weak = Arc::downgrade(backend);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(1500));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let Some(backend) = weak.upgrade() else {
                    break;
                };
                if lock_or_recover(&backend.active_recording).is_some() {
                    continue;
                }
                let _ = tokio::task::spawn_blocking(move || {
                    backend.sync_external_settings_and_emit();
                })
                .await;
            }
        });
    }

    pub fn snapshot(&self) -> DesktopViewState {
        let _guard = lock_or_recover(&self.snapshot_emit_lock);
        self.snapshot_unlocked()
    }

    pub(super) fn snapshot_unlocked(&self) -> DesktopViewState {
        let is_live_recording = lock_or_recover(&self.active_recording).is_some();
        if !is_live_recording {
            self.sync_external_settings_if_changed();
        }
        let settings = lock_or_recover(&self.settings).clone();
        let preflight = lock_or_recover(&self.cached_preflight).clone();
        let installed_models = self.assets.installed_models();
        let has_custom_gguf = settings.asr_engine == AsrEngine::Universal
            && settings
                .custom_gguf_model_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some_and(|p| is_valid_gguf_file(Path::new(p)));
        let active_model_installed = has_custom_gguf
            || (settings.model_id.engine() == settings.asr_engine
                && installed_models.contains(&settings.model_id));
        let download_progress = lock_or_recover(&self.download_progress).clone();

        let engine = EngineStatusView {
            platform: preflight.platform,
            server_found: preflight.server_path.is_some(),
            server_path: preflight.server_path,
            can_auto_download_engine: preflight.can_auto_download_engine,
            universal_found: true,
            apple_intelligence_available: ai::is_apple_intelligence_available(),
            whisper_found: preflight.whisper_path.is_some(),
            whisper_path: preflight.whisper_path,
            sherpa_found: preflight.sherpa_path.is_some(),
            sherpa_path: preflight.sherpa_path,
            can_auto_download_sherpa: preflight.can_auto_download_sherpa,
            sherpa_diarizer_found: self
                .assets
                .find_sherpa_diarizer_binary(
                    settings.diarization.custom_dir.as_deref().map(Path::new),
                )
                .is_some(),
            installed_diarization_models: self.assets.installed_diarization_models(),
            installed_models,
            active_model_installed,
            download_progress,
            preflight_issues: preflight.issues,
        };

        let recordings =
            if is_live_recording && !self.recordings_cache_dirty.load(Ordering::Acquire) {
                lock_or_recover(&self.cached_recordings).clone()
            } else {
                let fresh = self.list_recordings();
                *lock_or_recover(&self.cached_recordings) = fresh.clone();
                self.recordings_cache_dirty.store(false, Ordering::Release);
                fresh
            };
        let processing = lock_or_recover(&self.processing).clone();
        let error_message = lock_or_recover(&self.last_error).clone();

        let recording = {
            let active = lock_or_recover(&self.active_recording);
            active.as_ref().map(|ctx| {
                let now_ms = self.start_instant.elapsed().as_millis() as u64;
                let mic_last = self.activity.mic_last_ms.load(Ordering::Acquire);
                let sys_last = self.activity.sys_last_ms.load(Ordering::Acquire);
                RecordingStatusView {
                    conversation_id: ctx.conversation_id.to_string(),
                    elapsed_ms: ctx.started_at.elapsed().as_millis() as u64,
                    microphone_active: mic_last > 0
                        && now_ms.saturating_sub(mic_last) <= ACTIVITY_WINDOW_MS,
                    system_active: sys_last > 0
                        && now_ms.saturating_sub(sys_last) <= ACTIVITY_WINDOW_MS,
                    microphone_level: self.activity.mic_level.load(Ordering::Acquire),
                    system_level: self.activity.sys_level.load(Ordering::Acquire),
                    live_turns: lock_or_recover(&ctx.live_turns).clone(),
                    live_memo: lock_or_recover(&ctx.live_memo).clone(),
                    screen_capture: ctx.screen_session.as_ref().map(|s| s.status()),
                }
            })
        };

        let selected_id = lock_or_recover(&self.selected_id).clone();
        let selected_record = selected_id
            .as_ref()
            .and_then(|id| recordings.iter().find(|r| &r.conversation_id == id));

        let analyzing_conversation_id = lock_or_recover(&self.analyzing_id).clone();
        let analysis_stage = lock_or_recover(&self.analysis_stage).clone();
        let batch_progress = lock_or_recover(&self.batch_progress).clone();
        let llama_bin = lock_or_recover(&self.cached_llama_bin).clone();
        let llama = if is_live_recording {
            LlamaStatusView {
                server_found: llama_bin.is_some(),
                server_path: llama_bin.map(|p| p.to_string_lossy().into_owned()),
                running: settings.ai.managed_gguf_path.as_deref().is_some_and(|p| {
                    self.llama_manager
                        .running_base_url_for(Path::new(p))
                        .is_some()
                }),
                active_model_path: None,
                active_model_name: None,
                base_url: None,
                installed_models: Vec::new(),
                catalog: llama::catalog_for_lang(&settings.ui_language),
                last_error: None,
            }
        } else {
            self.llama_manager.status(
                &self.data_root,
                settings.ai.managed_gguf_path.as_deref(),
                llama_bin.as_deref(),
                &settings.ui_language,
            )
        };

        let (
            turns,
            recording_title,
            analysis,
            notes,
            user_notes,
            project_id,
            attendees,
            screenshots,
            audio_tracks,
        ) = if recording.is_some() || processing.is_some() {
            (
                Vec::new(),
                selected_record.map(|rec| rec.title.clone()),
                None,
                Vec::new(),
                String::new(),
                None,
                Vec::new(),
                Vec::new(),
                AudioTracksAvailability::default(),
            )
        } else {
            match selected_record {
                Some(rec) => {
                    let rec_dir = self.recording_dir(&rec.conversation_id);
                    let tracks = AudioTracksAvailability {
                        microphone: fs::metadata(rec_dir.join("microphone.flac"))
                            .is_ok_and(|m| m.is_file() && m.len() > 0),
                        system: fs::metadata(rec_dir.join("system.flac"))
                            .is_ok_and(|m| m.is_file() && m.len() > 0),
                    };
                    (
                        self.load_turns(&rec.conversation_id),
                        Some(rec.title.clone()),
                        self.load_analysis(&rec.conversation_id),
                        self.load_notes(&rec.conversation_id),
                        self.load_user_notes(&rec.conversation_id),
                        rec.project_id.clone(),
                        self.load_attendees(&rec.conversation_id),
                        self.load_screenshots(&rec.conversation_id),
                        tracks,
                    )
                }
                None => (
                    Vec::new(),
                    None,
                    None,
                    Vec::new(),
                    String::new(),
                    None,
                    Vec::new(),
                    Vec::new(),
                    AudioTracksAvailability::default(),
                ),
            }
        };

        let stage = if recording.is_some() {
            DesktopStage::Recording
        } else if processing.is_some() {
            DesktopStage::Processing
        } else if error_message.is_some() && selected_record.is_none() {
            DesktopStage::Error
        } else if selected_record.is_some() {
            DesktopStage::ResultReady
        } else {
            DesktopStage::Ready
        };

        DesktopViewState {
            revision: self.revision.fetch_add(1, Ordering::AcqRel),
            stage,
            engine,
            settings,
            recording,
            processing,
            recordings,
            selected_conversation_id: selected_id,
            recording_title,
            turns,
            analysis,
            notes,
            user_notes,
            project_id,
            attendees,
            screenshots,
            audio_base_url: self
                .audio_server
                .as_ref()
                .map(|server| server.base_url().to_owned()),
            audio_tracks,
            analyzing_conversation_id,
            analysis_stage,
            batch_progress,
            llama,
            error_message,
        }
    }

    pub fn emit_current(&self) -> DesktopViewState {
        let _guard = lock_or_recover(&self.snapshot_emit_lock);
        let view = self.snapshot_unlocked();
        self.emitter.emit_state(&view);
        view
    }

    pub fn shutdown(&self) {
        self.download_cancel.store(true, Ordering::Release);
        self.batch_cancel.cancel();
        self.analysis_cancel.cancel();
        self.ask_cancel.cancel();
        self.shutdown_dictation();
        if let Some(ctx) = self
            .active_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            ctx.stop_ticker.store(true, Ordering::Release);
            if let Some(live) = ctx
                .live_transcriber
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            {
                live.abort();
            }
            if let Some(screen) = ctx.screen_session {
                let _ = screen.stop();
            }
        }
        self.server_manager.stop();
        self.universal_manager.unload();
        self.llama_manager.shutdown();
        if let Some(server) = &self.audio_server {
            server.shutdown();
        }
    }
}

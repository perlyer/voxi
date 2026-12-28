use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use voxi_capture_api::PcmFrame;
use voxi_domain::{
    AnalysisNoteV1, AnalysisNotesV1, AnalysisV1, AnnotationsV1, ConversationId, ScreenshotEntry,
    ScreenshotStatus, ScreenshotsV1, TrackRole, TranscriptTurn, TranscriptV1,
};
use voxi_recorder::{materialize_dual_track, RecordRequest, RecorderService};
use voxi_screen_capture::{
    align::{align_and_prune_recording_dir, prune_filmstrip_storage},
    backend::PlatformScreenProvider,
    render::{flatten_annotated_image, flatten_annotated_jpeg},
    session::{CapturedVisualSession, ScreenCaptureSession, SpoolVisualFrame},
    RecordingScreenStatus, ScreenCaptureMode, ScreenCaptureSettings, VadSpeechMarker,
};
use voxi_whisper::{
    assemble_dialogue, decode_audio_file, is_valid_gguf_file, path_size_bytes, render_json,
    render_markdown, transcribe_dual_track_flac, transcribe_single_track_pcm, write_mono_48k_flac,
    AsrEngine, BackendMode, DownloadProgress, LiveTranscriber, ModelId, PreflightIssue,
    PreflightReport, SherpaModelKind, TranscribeEngine, TranscribeOptions, UniversalAsrManager,
    WhisperAssets, WhisperServerManager, WindowsEngineKind,
};

use crate::{
    ai::{self, AiProvider, AiSettings, AnalysisPreset, AskAnswer, AskHistoryTurn, CancelSignal},
    audio_stream::AudioStreamServer,
    capture::PlatformCaptureAdapter,
    graph::{self, ObsidianExportResult},
    llama::{self, LlamaServerManager, LlamaStatusView},
    platform,
};

pub const STATE_EVENT: &str = "voxi://state";
const ACTIVITY_WINDOW_MS: u64 = 500;
const SETTINGS_FILE: &str = "settings.json";
const DB_FILE: &str = "voxi.db";
const RECORDINGS_DIR: &str = "recordings";
const SPOOL_DIR: &str = "spool";
const SPOOL_VISUAL_DIR: &str = "spool-visual";
const SCREENSHOTS_FILE: &str = "screenshots.json";
const NOTES_FILE: &str = "notes.json";
const NOTES_DIR: &str = "notes";
const WHISPER_DIR: &str = "whisper";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Live,
    PostCall,
}

fn default_true() -> bool {
    true
}

fn default_unload_timeout_secs() -> u64 {
    300
}

fn default_shortcut_record() -> String {
    "CmdOrCtrl+Shift+0".to_owned()
}

fn default_shortcut_snap() -> String {
    "CmdOrCtrl+Shift+9".to_owned()
}

fn default_shortcut_annotate() -> String {
    "CmdOrCtrl+Shift+8".to_owned()
}

fn default_shortcut_pause_screen() -> String {
    "CmdOrCtrl+Shift+7".to_owned()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsSettings {
    #[serde(default = "default_shortcut_record")]
    pub toggle_recording: String,
    #[serde(default = "default_shortcut_snap")]
    pub quick_screenshot: String,
    #[serde(default = "default_shortcut_annotate")]
    pub quick_annotate: String,
    #[serde(default = "default_shortcut_pause_screen")]
    pub toggle_screen_pause: String,
}

impl Default for ShortcutsSettings {
    fn default() -> Self {
        Self {
            toggle_recording: default_shortcut_record(),
            quick_screenshot: default_shortcut_snap(),
            quick_annotate: default_shortcut_annotate(),
            toggle_screen_pause: default_shortcut_pause_screen(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub asr_engine: AsrEngine,
    pub model_id: ModelId,
    pub backend: BackendMode,
    pub language: String,
    pub transcription_mode: TranscriptionMode,
    pub custom_vocabulary: Vec<String>,
    pub custom_binary_path: Option<String>,
    pub custom_sherpa_path: Option<String>,
    #[serde(default)]
    pub custom_gguf_model_path: Option<String>,
    #[serde(default = "default_unload_timeout_secs")]
    pub model_unload_timeout_secs: u64,
    #[serde(default)]
    pub remove_filler_words: bool,
    #[serde(default)]
    pub preferred_microphone: Option<String>,
    #[serde(default)]
    pub clamshell_microphone: Option<String>,
    pub ui_language: String,
    #[serde(default = "default_true")]
    pub global_shortcut_enabled: bool,
    #[serde(default)]
    pub shortcuts: ShortcutsSettings,
    #[serde(default)]
    pub autostart_enabled: bool,
    #[serde(default)]
    pub start_hidden: bool,
    #[serde(default = "default_true")]
    pub audio_feedback_enabled: bool,
    #[serde(default)]
    pub retention_days: Option<u32>,
    #[serde(default = "default_true")]
    pub show_whats_new_on_update: bool,
    #[serde(default)]
    pub last_seen_version: Option<String>,
    #[serde(default)]
    pub post_transcription_hook_enabled: bool,
    #[serde(default)]
    pub post_transcription_hook_path: Option<String>,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_install_updates: bool,
    #[serde(default)]
    pub engine_models: BTreeMap<String, ModelId>,
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default)]
    pub screen_capture: ScreenCaptureSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            asr_engine: AsrEngine::Universal,
            model_id: ModelId::ParakeetTdtV3,
            backend: BackendMode::Auto,
            language: "auto".to_owned(),
            transcription_mode: TranscriptionMode::Live,
            custom_vocabulary: Vec::new(),
            custom_binary_path: None,
            custom_sherpa_path: None,
            custom_gguf_model_path: None,
            model_unload_timeout_secs: default_unload_timeout_secs(),
            remove_filler_words: false,
            preferred_microphone: None,
            clamshell_microphone: None,
            ui_language: "ru".to_owned(),
            global_shortcut_enabled: true,
            shortcuts: ShortcutsSettings::default(),
            autostart_enabled: false,
            start_hidden: false,
            audio_feedback_enabled: true,
            retention_days: None,
            show_whats_new_on_update: true,
            last_seen_version: None,
            post_transcription_hook_enabled: false,
            post_transcription_hook_path: None,
            auto_check_updates: true,
            auto_install_updates: false,
            engine_models: BTreeMap::new(),
            ai: AiSettings::default(),
            screen_capture: ScreenCaptureSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BatchProgressView {
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub current_title: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopStage {
    Ready,
    Recording,
    Processing,
    ResultReady,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EngineStatusView {
    pub platform: String,
    pub server_found: bool,
    pub server_path: Option<String>,
    pub can_auto_download_engine: bool,
    pub universal_found: bool,
    pub apple_intelligence_available: bool,
    pub whisper_found: bool,
    pub whisper_path: Option<String>,
    pub sherpa_found: bool,
    pub sherpa_path: Option<String>,
    pub can_auto_download_sherpa: bool,
    pub installed_models: Vec<ModelId>,
    pub active_model_installed: bool,
    pub download_progress: Option<DownloadProgress>,
    pub preflight_issues: Vec<PreflightIssue>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StorageItem {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub bytes: u64,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordingStatusView {
    pub conversation_id: String,
    pub elapsed_ms: u64,
    pub microphone_active: bool,
    pub system_active: bool,
    pub microphone_level: u8,
    pub system_level: u8,
    pub live_turns: Vec<TranscriptTurn>,
    pub screen_capture: Option<RecordingScreenStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProcessingStatusView {
    pub conversation_id: String,
    pub stage_label: String,
    pub completed_segments: u32,
    pub total_segments: u32,
    pub percent: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordingSummary {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub status: String,
    pub storage_bytes: u64,
    pub has_transcript: bool,
    pub has_analysis: bool,
    pub error_message: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct AudioTracksAvailability {
    pub microphone: bool,
    pub system: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DesktopViewState {
    pub revision: u64,
    pub stage: DesktopStage,
    pub engine: EngineStatusView,
    pub settings: AppSettings,
    pub recording: Option<RecordingStatusView>,
    pub processing: Option<ProcessingStatusView>,
    pub recordings: Vec<RecordingSummary>,
    pub selected_conversation_id: Option<String>,
    pub recording_title: Option<String>,
    pub turns: Vec<TranscriptTurn>,
    pub analysis: Option<AnalysisV1>,
    pub notes: Vec<AnalysisNoteV1>,
    pub screenshots: Vec<ScreenshotEntry>,
    pub audio_base_url: Option<String>,
    pub audio_tracks: AudioTracksAvailability,
    pub analyzing_conversation_id: Option<String>,
    pub analysis_stage: Option<String>,
    pub batch_progress: Option<BatchProgressView>,
    pub llama: LlamaStatusView,
    pub error_message: Option<String>,
}

pub trait StateEmitter: Send + Sync + 'static {
    fn emit_state(&self, view: &DesktopViewState);
    fn notify_if_unfocused(&self, _title: &str, _body: &str) {}
}

pub struct TauriEmitter(pub AppHandle);

impl StateEmitter for TauriEmitter {
    fn emit_state(&self, view: &DesktopViewState) {
        let _ = self.0.emit(STATE_EVENT, view);
        crate::sync_tray_and_window(&self.0, view);
    }

    fn notify_if_unfocused(&self, title: &str, body: &str) {
        use tauri::Manager;
        let focused = self
            .0
            .get_webview_window("main")
            .and_then(|w| w.is_focused().ok())
            .unwrap_or(false);
        if !focused {
            platform::send_os_notification(title, body);
        }
    }
}

#[doc(hidden)]
#[derive(Default)]
pub struct NullEmitter;

impl StateEmitter for NullEmitter {
    fn emit_state(&self, _view: &DesktopViewState) {}
}

struct ResetFlag<'a>(&'a AtomicBool);
impl Drop for ResetFlag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

static ATOMIC_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("Missing parent directory for {}", dest.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("Create {}: {e}", parent.display()))?;
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!("{name}.{}.{seq}.part", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Write {}: {err}", dest.display()));
    }
    Ok(())
}

pub(crate) fn load_turns_from_dir(recordings_root: &Path, id: &str) -> Vec<TranscriptTurn> {
    if ConversationId::parse(id).is_err() {
        return Vec::new();
    }
    let path = recordings_root.join(id).join("transcript.json");
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<TranscriptV1>(&bytes)
        .map(|doc| doc.turns)
        .unwrap_or_default()
}

pub(crate) fn resolve_safe_recording_path(rec_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err("Empty relative path".to_owned());
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute()
        || !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("Invalid relative path".to_owned());
    }
    let canon_root =
        fs::canonicalize(rec_dir).map_err(|e| format!("Recording directory unavailable: {e}"))?;

    // Reject any symlink along existing components (including the leaf file itself).
    let mut cur = rec_dir.to_path_buf();
    let mut deepest_existing = canon_root.clone();
    for comp in rel_path.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("Symlink path inside recording directory rejected".to_owned());
                }
                let canon_cur = fs::canonicalize(&cur)
                    .map_err(|e| format!("Canonicalize recording path: {e}"))?;
                if !canon_cur.starts_with(&canon_root) {
                    return Err("Path escapes recording directory".to_owned());
                }
                deepest_existing = canon_cur;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("Inspect recording path: {err}")),
        }
    }
    if !deepest_existing.starts_with(&canon_root) {
        return Err("Path escapes recording directory".to_owned());
    }
    Ok(rec_dir.join(rel_path))
}

pub(crate) fn save_settings_atomic(data_root: &Path, settings: &AppSettings) -> Result<(), String> {
    fs::create_dir_all(data_root).map_err(|e| format!("Create data_root: {e}"))?;
    let path = data_root.join(SETTINGS_FILE);
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = data_root.join(format!("{SETTINGS_FILE}.{}.{seq}.part", std::process::id()));
    let serialized = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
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
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Save settings.json: {err}"));
    }
    Ok(())
}

fn notes_json_has_entries(rec_dir: &Path) -> bool {
    fs::read(rec_dir.join(NOTES_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AnalysisNotesV1>(&bytes).ok())
        .is_some_and(|doc| !doc.items.is_empty())
}

#[derive(Default)]
struct ActivityMetrics {
    mic_level: AtomicU8,
    sys_level: AtomicU8,
    mic_peak: AtomicU8,
    sys_peak: AtomicU8,
    mic_last_ms: AtomicU64,
    sys_last_ms: AtomicU64,
}

struct ActiveRecordingContext {
    conversation_id: ConversationId,
    started_at: Instant,
    created_at_ms: i64,
    live_turns: Arc<Mutex<Vec<TranscriptTurn>>>,
    live_transcriber: Arc<Mutex<Option<LiveTranscriber>>>,
    screen_session: Option<Arc<ScreenCaptureSession>>,
    stop_ticker: Arc<AtomicBool>,
    _keep_awake: Option<platform::KeepAwakeGuard>,
}

struct DownloadSlotGuard<'a>(&'a AppBackend);

impl Drop for DownloadSlotGuard<'_> {
    fn drop(&mut self) {
        *lock_or_recover(&self.0.download_progress) = None;
    }
}

pub struct AppBackend {
    data_root: PathBuf,
    assets: WhisperAssets,
    universal_manager: UniversalAsrManager,
    server_manager: WhisperServerManager,
    llama_manager: LlamaServerManager,
    audio_server: Option<AudioStreamServer>,
    emitter: Arc<dyn StateEmitter>,
    db: Mutex<Connection>,
    settings: Mutex<AppSettings>,
    settings_fingerprint: Mutex<Option<(SystemTime, u64)>>,
    settings_write_lock: Mutex<()>,
    snapshot_emit_lock: Mutex<()>,
    analysis_claim_lock: Mutex<()>,
    cached_preflight: Mutex<PreflightReport>,
    cached_llama_bin: Mutex<Option<PathBuf>>,
    cached_recordings: Mutex<Vec<RecordingSummary>>,
    recordings_cache_dirty: AtomicBool,
    recorder: tokio::sync::Mutex<RecorderService<PlatformCaptureAdapter>>,
    recording_starting: AtomicBool,
    active_recording: Mutex<Option<ActiveRecordingContext>>,
    activity: Arc<ActivityMetrics>,
    start_instant: Instant,
    download_cancel: Arc<AtomicBool>,
    download_progress: Mutex<Option<DownloadProgress>>,
    batch_cancel: Arc<CancelSignal>,
    batch_run_id: AtomicU64,
    batch_progress: Mutex<Option<BatchProgressView>>,
    processing: Mutex<Option<ProcessingStatusView>>,
    analyzing_id: Mutex<Option<String>>,
    analysis_stage: Mutex<Option<String>>,
    analysis_cancel: Arc<CancelSignal>,
    analysis_run_id: AtomicU64,
    selected_id: Mutex<Option<String>>,
    pending_vad_markers: Mutex<HashMap<String, Vec<VadSpeechMarker>>>,
    last_error: Mutex<Option<String>>,
    revision: AtomicU64,
}

impl AppBackend {
    pub fn open(data_root: PathBuf, emitter: Arc<dyn StateEmitter>) -> Result<Arc<Self>, String> {
        fs::create_dir_all(&data_root).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_root.join(RECORDINGS_DIR)).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_root.join(SPOOL_DIR)).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_root.join(SPOOL_VISUAL_DIR)).map_err(|e| e.to_string())?;

        let assets = WhisperAssets::new(data_root.join(WHISPER_DIR));
        let conn = Connection::open(data_root.join(DB_FILE)).map_err(|e| e.to_string())?;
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

    pub fn sync_external_settings_and_emit(&self) -> bool {
        if lock_or_recover(&self.active_recording).is_some() {
            return false;
        }
        if self.sync_external_settings_if_changed() {
            self.emit_current();
            true
        } else {
            false
        }
    }

    fn sync_external_settings_if_changed(&self) -> bool {
        let path = self.data_root.join(SETTINGS_FILE);
        let disk_fp = read_file_fingerprint(&path);
        let reloaded_opt = {
            let mut tracked = lock_or_recover(&self.settings_fingerprint);
            if disk_fp.is_some() && *tracked != disk_fp {
                let reloaded = load_settings(&path);
                self.universal_manager
                    .set_unload_timeout_secs(reloaded.model_unload_timeout_secs);
                *lock_or_recover(&self.settings) = reloaded.clone();
                *tracked = disk_fp;
                Some(reloaded)
            } else {
                None
            }
        };
        if let Some(reloaded) = reloaded_opt {
            let preflight = self.assets.run_preflight(
                reloaded.asr_engine,
                reloaded.backend,
                reloaded.custom_binary_path.as_deref(),
                reloaded.custom_sherpa_path.as_deref(),
            );
            *lock_or_recover(&self.cached_preflight) = preflight;
            *lock_or_recover(&self.cached_llama_bin) =
                llama::find_llama_server_binary(&self.data_root);
            true
        } else {
            false
        }
    }

    fn is_active_analysis_run(&self, run_id: u64) -> bool {
        self.analysis_run_id.load(Ordering::Acquire) == run_id
    }

    fn is_active_batch_run(&self, run_id: u64) -> bool {
        self.batch_run_id.load(Ordering::Acquire) == run_id
    }

    fn invalidate_recordings_cache(&self) {
        self.recordings_cache_dirty.store(true, Ordering::Release);
    }

    pub fn snapshot(&self) -> DesktopViewState {
        let _guard = lock_or_recover(&self.snapshot_emit_lock);
        self.snapshot_unlocked()
    }

    fn snapshot_unlocked(&self) -> DesktopViewState {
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

        let (turns, recording_title, analysis, notes, screenshots, audio_tracks) =
            if recording.is_some() || processing.is_some() {
                (
                    Vec::new(),
                    selected_record.map(|rec| rec.title.clone()),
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
                            self.load_screenshots(&rec.conversation_id),
                            tracks,
                        )
                    }
                    None => (
                        Vec::new(),
                        None,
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

    fn sample_recording_levels(&self) {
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

    pub async fn start_recording(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        if self
            .recording_starting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Recording transition is already in progress".to_owned());
        }
        let _flag_guard = ResetFlag(&self.recording_starting);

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

        let live_turns = Arc::new(Mutex::new(Vec::new()));
        let live_transcriber = if settings.transcription_mode == TranscriptionMode::Live {
            if let Some(opts) = self.build_transcribe_options(&settings) {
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
            live_transcriber: live_transcriber_slot,
            screen_session,
            stop_ticker: Arc::clone(&stop_ticker),
            _keep_awake: keep_awake,
        });

        let this = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(90));
            while !stop_ticker.load(Ordering::Acquire) {
                interval.tick().await;
                if stop_ticker.load(Ordering::Acquire) {
                    break;
                }
                this.sample_recording_levels();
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

    async fn stop_recording_inner(
        self: &Arc<Self>,
        auto_transcribe: bool,
    ) -> Result<DesktopViewState, String> {
        if self
            .recording_starting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Recording transition is already in progress".to_owned());
        }
        let _flag_guard = ResetFlag(&self.recording_starting);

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
        let storage_bytes = materialized.microphone.bytes
            + materialized.system.bytes
            + path_size_bytes(&rec_dir.join("screenshots"))
            + path_size_bytes(&rec_dir.join("filmstrip"));
        let default_title = self.default_recording_title(ctx.created_at_ms, &ui_lang);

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
                    self.save_transcript_files(&id_str, &default_title, &turns, true)?;
                    let _ = self.align_recording_screenshots(&id_str, &turns);
                    self.update_recording_status(&id_str, "ready", None)?;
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
        if self.build_transcribe_options(&settings).is_some() {
            self.spawn_post_call_transcription(id_str);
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
        if self.build_transcribe_options(&settings).is_none() {
            return Err(
                "Whisper engine or selected model is not ready. Open Settings to configure."
                    .to_owned(),
            );
        }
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
        self.update_recording_status(&conversation_id, "processing", None)?;
        self.invalidate_recordings_cache();
        self.spawn_post_call_transcription(conversation_id);
        Ok(self.emit_current())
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

    fn ensure_managed_llama_running(
        &self,
        ai_cfg: &mut AiSettings,
        backend: BackendMode,
    ) -> Result<(), String> {
        if ai_cfg.provider != AiProvider::Local {
            return Ok(());
        }
        let Some(raw_gguf) = ai_cfg
            .managed_gguf_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(());
        };
        let gguf_path = Path::new(raw_gguf);
        if let Some(live_url) = self.llama_manager.running_base_url_for(gguf_path) {
            ai_cfg.base_url = live_url;
            return Ok(());
        }
        let bin = llama::find_llama_server_binary(&self.data_root).ok_or_else(|| {
            "llama-server binary not found (install via Homebrew or configure Ollama/LM Studio)"
                .to_owned()
        })?;
        *self
            .cached_llama_bin
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(bin.clone());
        let url =
            self.llama_manager
                .start_with_data_root(&self.data_root, &bin, gguf_path, backend)?;
        ai_cfg.base_url = url;
        Ok(())
    }

    fn apply_completed_analysis(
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
        }
        Ok(())
    }

    fn maybe_trigger_post_transcription_ai(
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

    fn spawn_template_run(
        self: &Arc<Self>,
        conversation_id: String,
        template_ids: Vec<String>,
        custom_prompt: Option<String>,
        custom_title: Option<String>,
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

                match ai::generate_template_markdown(
                    &settings.ai,
                    title,
                    prompt,
                    &existing_title,
                    &turns,
                    &visual_context,
                    Some(&this.analysis_cancel),
                    Some(&ai_log_path),
                ) {
                    Ok((markdown, model_used)) => {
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
                        if let Some(pos) = existing_notes.iter().position(|n| n.id == *note_id) {
                            existing_notes[pos] = new_note;
                        } else {
                            existing_notes.push(new_note);
                        }
                        let doc = AnalysisNotesV1::new(conv_id, existing_notes);
                        if let Err(err) = this.save_notes_doc(&conversation_id, &doc) {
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
        let mut notes = self.load_notes(&conversation_id);
        let Some(pos) = notes.iter().position(|n| n.id == note_id) else {
            return Err("AI note not found".to_owned());
        };
        let removed = notes.remove(pos);
        let removed_fname = ai::sanitize_template_filename(&removed.filename, &removed.id);
        let still_referenced = notes.iter().any(|n| {
            ai::sanitize_template_filename(&n.filename, &n.id).eq_ignore_ascii_case(&removed_fname)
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
        let mut notes = self.load_notes(&conversation_id);
        let Some(note) = notes.iter_mut().find(|n| n.id == note_id) else {
            return Err("AI note not found".to_owned());
        };
        note.markdown = markdown;
        let doc = AnalysisNotesV1::new(conv_id, notes);
        self.save_notes_doc(&conversation_id, &doc)?;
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

    fn export_notes_to_folder(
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
        write_notes_export_dir(
            base_dir,
            conversation_id,
            &title,
            created_ms,
            &notes,
            legacy_analysis.as_ref(),
            &ui_lang,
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

    fn run_auto_title_sync(&self, conversation_id: &str) {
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

    fn spawn_auto_title(self: &Arc<Self>, conversation_id: String) {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            this.run_auto_title_sync(&conversation_id);
        });
    }

    fn spawn_analysis(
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
                let memory = {
                    let conn = this.db.lock().unwrap_or_else(PoisonError::into_inner);
                    graph::build_memory_context(&conn, &conv_str, hint_title, &turns)
                };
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

    fn spawn_post_call_transcription(self: &Arc<Self>, conversation_id: String) {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(options) = self.build_transcribe_options(&settings) else {
            return;
        };

        let ui_lang = settings.ui_language.clone();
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
                Ok(turns) => {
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
            this.emit_current();
        });
    }

    fn prewarm_audio(&self, conversation_id: &str) {
        if let (Some(server), Ok(conv_id)) =
            (&self.audio_server, ConversationId::parse(conversation_id))
        {
            server.prewarm(conv_id);
        }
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
        Ok(self.emit_current())
    }

    pub fn start_llama_server(&self, model_path: String) -> Result<DesktopViewState, String> {
        let trimmed = model_path.trim().to_owned();
        if trimmed.is_empty() {
            return Err("Choose a .gguf model file first".to_owned());
        }
        let server_path = llama::find_llama_server_binary(&self.data_root).ok_or_else(|| {
            "llama-server binary not found (install via Homebrew: brew install llama.cpp)"
                .to_owned()
        })?;
        *self
            .cached_llama_bin
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(server_path.clone());
        let backend_mode = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backend;
        let base_url = self.llama_manager.start_with_data_root(
            &self.data_root,
            &server_path,
            Path::new(&trimmed),
            backend_mode,
        )?;
        let model_name = Path::new(&trimmed)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("local-gguf")
            .to_owned();

        self.mutate_settings(|s| {
            s.ai.provider = AiProvider::Local;
            s.ai.base_url = base_url.clone();
            s.ai.model = model_name.clone();
            s.ai.managed_gguf_path = Some(trimmed.clone());
        })
    }

    pub fn stop_llama_server(&self) -> DesktopViewState {
        self.llama_manager.stop();
        self.emit_current()
    }

    fn claim_download_slot(
        &self,
        item: String,
        total_bytes: u64,
    ) -> Result<DownloadSlotGuard<'_>, String> {
        let mut slot = lock_or_recover(&self.download_progress);
        if slot.is_some() {
            return Err("A download is already in progress".to_owned());
        }
        self.download_cancel.store(false, Ordering::Release);
        *slot = Some(DownloadProgress {
            item,
            received_bytes: 0,
            total_bytes,
        });
        Ok(DownloadSlotGuard(self))
    }

    pub fn download_llama_model(self: &Arc<Self>, model_id: String) -> Result<(), String> {
        let spec = llama::LLAMA_CATALOG
            .iter()
            .find(|m| m.id == model_id)
            .ok_or_else(|| format!("Unknown GGUF model id: {model_id}"))?;

        let _slot = self.claim_download_slot(spec.name.to_owned(), spec.size_mb * 1024 * 1024)?;
        self.emit_current();

        let data_root = self.data_root.clone();
        let cancel = Arc::clone(&self.download_cancel);
        let this = Arc::clone(self);
        let res = llama::download_gguf_model(&data_root, &model_id, &cancel, |rx, total| {
            *lock_or_recover(&this.download_progress) = Some(DownloadProgress {
                item: spec.name.to_owned(),
                received_bytes: rx,
                total_bytes: total,
            });
            this.emit_current();
        });
        drop(_slot);
        match res {
            Ok(path) => {
                let path_str = path.to_string_lossy().into_owned();
                let _ = self.mutate_settings(|s| {
                    s.ai.managed_gguf_path = Some(path_str.clone());
                });
                Ok(())
            }
            Err(err) => {
                self.emit_current();
                Err(err)
            }
        }
    }

    pub fn is_recording(&self) -> bool {
        lock_or_recover(&self.active_recording).is_some()
    }

    fn commit_settings_locked(&self, mut new_settings: AppSettings) -> Result<(), String> {
        let prev_lang = lock_or_recover(&self.settings).ui_language.clone();
        if (!prev_lang.eq_ignore_ascii_case(&new_settings.ui_language)
            && ai::is_untouched_default_templates(&new_settings.ai.templates))
            || new_settings.ai.templates.is_empty()
        {
            new_settings.ai.templates =
                ai::default_ai_templates_for_lang(&new_settings.ui_language);
        }

        let path = self.data_root.join(SETTINGS_FILE);
        save_settings_atomic(&self.data_root, &new_settings)?;
        *lock_or_recover(&self.settings_fingerprint) = read_file_fingerprint(&path);
        let preflight = self.assets.run_preflight(
            new_settings.asr_engine,
            new_settings.backend,
            new_settings.custom_binary_path.as_deref(),
            new_settings.custom_sherpa_path.as_deref(),
        );
        *lock_or_recover(&self.cached_llama_bin) = llama::find_llama_server_binary(&self.data_root);
        self.universal_manager
            .set_unload_timeout_secs(new_settings.model_unload_timeout_secs);
        *lock_or_recover(&self.settings) = new_settings;
        *lock_or_recover(&self.cached_preflight) = preflight;
        Ok(())
    }

    fn mutate_settings<F>(&self, mutate: F) -> Result<DesktopViewState, String>
    where
        F: FnOnce(&mut AppSettings),
    {
        {
            let _write_guard = lock_or_recover(&self.settings_write_lock);
            self.sync_external_settings_if_changed();
            let mut next = lock_or_recover(&self.settings).clone();
            mutate(&mut next);
            self.commit_settings_locked(next)?;
        }
        Ok(self.emit_current())
    }

    pub fn update_settings(&self, new_settings: AppSettings) -> Result<DesktopViewState, String> {
        {
            let _write_guard = lock_or_recover(&self.settings_write_lock);
            self.commit_settings_locked(new_settings)?;
        }
        Ok(self.emit_current())
    }

    pub fn unload_asr_model(&self) {
        self.universal_manager.unload();
        self.server_manager.stop();
    }

    /// Applies `settings.retention_days` by deleting recordings older than the configured cutoff.
    pub fn apply_retention_policy(&self) {
        let Some(days) = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retention_days
        else {
            return;
        };
        if days == 0 {
            return;
        }
        let cutoff_ms = now_unix_ms().saturating_sub(i64::from(days) * 86_400_000);
        let expired: Vec<String> = {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let Ok(mut stmt) = conn.prepare("SELECT id FROM recordings WHERE created_at_ms < ?1")
            else {
                return;
            };
            let Ok(rows) = stmt.query_map(params![cutoff_ms], |row| row.get::<_, String>(0)) else {
                return;
            };
            rows.filter_map(Result::ok).collect()
        };
        for id in expired {
            let _ = self.delete_recording(id);
        }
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

    pub async fn download_model(
        self: &Arc<Self>,
        model_id: ModelId,
    ) -> Result<DesktopViewState, String> {
        let _slot = self.claim_download_slot(
            model_id.spec().display_name.to_owned(),
            model_id.spec().size_mb * 1024 * 1024,
        )?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_model(model_id, Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        if let Err(err) = res {
            self.emit_current();
            return Err(err.to_string());
        }

        // Automatically switch active engine & model to the newly downloaded one.
        self.mutate_settings(|s| {
            s.asr_engine = model_id.engine();
            s.model_id = model_id;
        })
    }

    pub async fn download_engine(
        self: &Arc<Self>,
        kind: WindowsEngineKind,
    ) -> Result<DesktopViewState, String> {
        let (label, _, size_mb) = kind.asset_info();
        let _slot = self.claim_download_slot(label.to_owned(), size_mb * 1024 * 1024)?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_windows_engine(kind, Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub async fn download_sherpa_engine(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        let asset = voxi_whisper::assets::sherpa_engine_asset()
            .ok_or_else(|| "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned())?;
        let _slot = self.claim_download_slot(
            "sherpa-onnx (GigaAM)".to_owned(),
            asset.size_mb * 1024 * 1024,
        )?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_sherpa_engine(Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub fn cancel_download(&self) {
        self.download_cancel.store(true, Ordering::Release);
    }

    pub fn download_and_stage_update(
        &self,
        download_url: String,
        asset_name: String,
        sha256_url: Option<String>,
    ) -> Result<PathBuf, String> {
        if lock_or_recover(&self.active_recording).is_some() {
            return Err("Stop recording before updating Voxi".to_owned());
        }
        if lock_or_recover(&self.processing).is_some() {
            return Err("Wait for transcription to finish before updating".to_owned());
        }
        if !platform::is_allowed_release_url(&download_url) {
            return Err("Refusing update download from untrusted host".to_owned());
        }
        let sha256_url = match sha256_url {
            Some(url) if platform::is_allowed_release_url(&url) => url,
            Some(_) => return Err("Refusing checksum download from untrusted host".to_owned()),
            None => {
                return Err("Missing SHA-256 checksum URL for automatic update install".to_owned())
            }
        };
        let safe_file_name = asset_name.trim().to_owned();
        if !platform::is_safe_asset_name(&safe_file_name) {
            return Err("Invalid update asset file name".to_owned());
        }

        let _slot = self.claim_download_slot(format!("Voxi ({safe_file_name})"), 0)?;
        self.emit_current();

        let updates_dir = self.data_root.join("updates");
        let staged_path = updates_dir.join(&safe_file_name);
        let part_path = updates_dir.join(format!("{safe_file_name}.part"));

        let res: Result<PathBuf, String> = (|| {
            fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&staged_path);

            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(600))
                .redirect(platform::release_download_redirect_policy())
                .user_agent(format!("voxi-desktop/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|e| format!("Update HTTP client failed: {e}"))?;

            let mut resp = client
                .get(&download_url)
                .send()
                .map_err(|e| format!("Failed to download update: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Update download returned HTTP {}", resp.status()));
            }
            let total_bytes = resp.content_length().unwrap_or(0);
            *self
                .download_progress
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(DownloadProgress {
                item: format!("Voxi ({safe_file_name})"),
                received_bytes: 0,
                total_bytes,
            });
            self.emit_current();

            let mut out = File::create(&part_path).map_err(|e| e.to_string())?;
            let mut hasher = Sha256::new();
            let mut buf = [0_u8; 64 * 1024];
            let mut received: u64 = 0;
            let mut last_emitted: u64 = 0;

            loop {
                if self.download_cancel.load(Ordering::Acquire) {
                    return Err("Update download canceled".to_owned());
                }
                let n = resp
                    .read(&mut buf)
                    .map_err(|e| format!("Failed reading update stream: {e}"))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                hasher.update(&buf[..n]);
                received += n as u64;
                if received.saturating_sub(last_emitted) >= 256 * 1024 {
                    last_emitted = received;
                    *self
                        .download_progress
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(DownloadProgress {
                        item: format!("Voxi ({safe_file_name})"),
                        received_bytes: received,
                        total_bytes,
                    });
                    self.emit_current();
                }
            }
            out.flush().map_err(|e| e.to_string())?;
            drop(out);

            let sha_resp = client
                .get(&sha256_url)
                .send()
                .map_err(|e| format!("Failed to download SHA-256 checksum: {e}"))?;
            if !sha_resp.status().is_success() {
                return Err(format!(
                    "Checksum download returned HTTP {}",
                    sha_resp.status()
                ));
            }
            let sha_text = sha_resp.text().unwrap_or_default();
            let expected = platform::parse_sha256_text(&sha_text)
                .ok_or_else(|| "Invalid SHA-256 checksum file format".to_owned())?;
            let actual = format!("{:x}", hasher.finalize());
            if actual != expected {
                return Err("SHA-256 verification failed".to_owned());
            }

            fs::rename(&part_path, &staged_path).map_err(|e| e.to_string())?;
            Ok(staged_path)
        })();

        if res.is_err() {
            let _ = fs::remove_file(&part_path);
        }
        drop(_slot);
        self.emit_current();
        res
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

    fn resolve_target_id(&self, conversation_id: Option<&str>) -> Result<String, String> {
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

        let transcript_heading = if is_en {
            "## Transcript"
        } else {
            "## Расшифровка"
        };
        let mut out = format!("# {title}\n\n{analysis_body}\n\n---\n\n{transcript_heading}\n\n");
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

    pub fn ask_voxi(
        &self,
        question: String,
        scope_conversation_id: Option<String>,
        history: Vec<AskHistoryTurn>,
    ) -> Result<AskAnswer, String> {
        if let Some(scope) = scope_conversation_id.as_deref() {
            ConversationId::parse(scope).map_err(|e| e.to_string())?;
        }
        let mut settings = lock_or_recover(&self.settings).clone();
        self.ensure_managed_llama_running(&mut settings.ai, settings.backend)?;
        let contexts = {
            let conn = lock_or_recover(&self.db);
            graph::gather_ask_context_for_lang(
                &conn,
                &self.data_root.join(RECORDINGS_DIR),
                &question,
                scope_conversation_id.as_deref(),
                &settings.ui_language,
            )
        };
        ai::answer_question(
            &settings.ai,
            &question,
            &history,
            &contexts,
            &settings.ui_language,
        )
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

    pub fn shutdown(&self) {
        self.download_cancel.store(true, Ordering::Release);
        self.batch_cancel.cancel();
        self.analysis_cancel.cancel();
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

    fn build_transcribe_options(&self, settings: &AppSettings) -> Option<TranscribeOptions> {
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

        Some(TranscribeOptions {
            engine,
            vocabulary: settings.custom_vocabulary.clone(),
            remove_filler_words: settings.remove_filler_words,
        })
    }

    fn recording_dir(&self, id: &str) -> PathBuf {
        self.data_root.join(RECORDINGS_DIR).join(id)
    }

    fn save_transcript_files(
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
        let (hook_enabled, hook_path) = {
            let s = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
            (
                s.post_transcription_hook_enabled,
                s.post_transcription_hook_path.clone(),
            )
        };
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

    fn load_turns(&self, id: &str) -> Vec<TranscriptTurn> {
        load_turns_from_dir(&self.data_root.join(RECORDINGS_DIR), id)
    }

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
        entry.annotations = annotations;
        entry.caption = caption
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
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

    fn build_visual_context_lines(&self, conversation_id: &str) -> Vec<String> {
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

    fn promote_entry_file(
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

    fn finalize_visual_mvp(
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

    fn save_screenshots_doc(&self, id: &str, doc: &ScreenshotsV1) -> Result<(), String> {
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

    fn load_screenshots(&self, id: &str) -> Vec<ScreenshotEntry> {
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

    fn refresh_recording_storage_bytes(&self, id: &str) {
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

    fn save_analysis_files(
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

    fn load_notes(&self, id: &str) -> Vec<AnalysisNoteV1> {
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

    fn save_notes_doc(&self, id: &str, doc: &AnalysisNotesV1) -> Result<(), String> {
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

    fn load_analysis(&self, id: &str) -> Option<AnalysisV1> {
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

    fn get_recording_title(&self, id: &str) -> Option<String> {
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

    #[allow(clippy::too_many_arguments)]
    fn upsert_recording_row(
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
            .lock().unwrap_or_else(PoisonError::into_inner)
            .execute(
                "INSERT OR REPLACE INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, error_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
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

    fn update_recording_status(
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

    fn list_recordings(&self) -> Vec<RecordingSummary> {
        struct RawRow {
            id: String,
            title: Option<String>,
            created_at_ms: i64,
            duration_ms: i64,
            status: String,
            storage_bytes: i64,
            error_message: Option<String>,
            has_analysis: bool,
        }

        let raw_rows: Vec<RawRow> = {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let Ok(mut stmt) = conn.prepare(
                "SELECT r.id, r.title, r.created_at_ms, r.duration_ms, r.status, r.storage_bytes, r.error_message,
                        EXISTS(SELECT 1 FROM analyses a WHERE a.conversation_id = r.id) AS has_analysis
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
                RecordingSummary {
                    conversation_id: row.id,
                    title: row.title.unwrap_or_else(|| untitled.to_owned()),
                    created_at_ms: row.created_at_ms,
                    duration_ms: row.duration_ms.max(0) as u64,
                    status: row.status,
                    storage_bytes: row.storage_bytes.max(0) as u64,
                    has_transcript,
                    has_analysis: has_analysis_file,
                    error_message: row.error_message,
                }
            })
            .collect()
    }

    fn format_local_time_hh_mm(&self, unix_ms: i64) -> String {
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

    fn default_recording_title(&self, created_at_ms: i64, ui_language: &str) -> String {
        let hh_mm = self.format_local_time_hh_mm(created_at_ms);
        if ui_language.eq_ignore_ascii_case("en") {
            format!("Recording {hh_mm}")
        } else {
            format!("Запись {hh_mm}")
        }
    }

    fn recover_interrupted_spools(&self) {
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
                let _ = fs::remove_dir_all(&item.root);
                if remove_visual_spool {
                    let _ = fs::remove_dir_all(&visual_spool);
                }
                self.invalidate_recordings_cache();
            }
        }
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

fn load_recovered_visual_session(spool_dir: &Path) -> Option<CapturedVisualSession> {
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

fn sanitize_ai_log_line(line: &str) -> String {
    if let Some(idx) = line.find(" preview=") {
        format!("{} [redacted]", &line[..idx])
    } else {
        line.to_owned()
    }
}

fn spool_frame_to_entry(frame: &SpoolVisualFrame, relative_path: String) -> ScreenshotEntry {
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

fn read_file_fingerprint(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

pub(crate) fn load_settings(path: &Path) -> AppSettings {
    let mut settings = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AppSettings>(&bytes).ok())
        .unwrap_or_default();
    if settings.ai.templates.is_empty() {
        settings.ai.templates = ai::default_ai_templates_for_lang(&settings.ui_language);
    }
    settings
}

fn export_dir_belongs_to_conversation(dir: &Path, conversation_id: &str) -> bool {
    let marker = format!(
        "conversation_id: \"{}\"",
        graph::escape_yaml_quoted(conversation_id)
    );
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut has_any_file = false;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file() {
            has_any_file = true;
            if let Ok(text) = fs::read_to_string(&path) {
                if text.lines().take(10).any(|l| l.trim() == marker) {
                    return true;
                }
            }
        }
    }
    !has_any_file
}

pub(crate) fn write_notes_export_dir(
    base_dir: &Path,
    conversation_id: &str,
    title: &str,
    created_ms: i64,
    notes: &[AnalysisNoteV1],
    legacy_analysis: Option<&AnalysisV1>,
    ui_lang: &str,
) -> Result<String, String> {
    if notes.is_empty() && legacy_analysis.is_none() {
        return Err("No AI notes to export for this recording".to_owned());
    }

    let date_prefix = format_ymd_utc(created_ms);
    let safe_title = sanitize_folder_segment(title);
    let base_folder = format!("{date_prefix} - {safe_title}");
    let mut dest_dir = base_dir.join(&base_folder);
    if dest_dir.exists() && !export_dir_belongs_to_conversation(&dest_dir, conversation_id) {
        let tail_start = conversation_id.len().saturating_sub(8);
        let short = &conversation_id[tail_start..];
        let mut candidate = base_dir.join(format!("{base_folder} ({short})"));
        let mut n = 2usize;
        while candidate.exists() && !export_dir_belongs_to_conversation(&candidate, conversation_id)
        {
            candidate = base_dir.join(format!("{base_folder} ({short}-{n})"));
            n += 1;
        }
        dest_dir = candidate;
    }
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Create export folder: {e}"))?;

    if !notes.is_empty() {
        let mut used_names = std::collections::HashSet::new();
        for note in notes {
            let mut fname = ai::sanitize_template_filename(&note.filename, &note.id);
            if !used_names.insert(fname.to_lowercase()) {
                let stem = fname.strip_suffix(".md").unwrap_or(&fname);
                let mut n = 2usize;
                loop {
                    let cand = format!("{stem}-{n}.md");
                    if used_names.insert(cand.to_lowercase()) {
                        fname = cand;
                        break;
                    }
                    n += 1;
                }
            }
            let out_path = dest_dir.join(&fname);
            let content = format!(
                "---\nconversation_id: \"{}\"\ntitle: \"{}\"\nmeeting: \"{}\"\nmodel: \"{}\"\n---\n\n{}\n",
                graph::escape_yaml_quoted(conversation_id),
                graph::escape_yaml_quoted(&note.title),
                graph::escape_yaml_quoted(title),
                graph::escape_yaml_quoted(&note.model),
                note.markdown.trim()
            );
            fs::write(&out_path, content)
                .map_err(|e| format!("Write {}: {e}", out_path.display()))?;
        }
    } else if let Some(analysis) = legacy_analysis {
        let md = format!(
            "---\nconversation_id: \"{}\"\n---\n\n{}",
            graph::escape_yaml_quoted(conversation_id),
            ai::render_analysis_markdown(analysis, ui_lang)
        );
        let out_path = dest_dir.join("summary.md");
        fs::write(&out_path, md).map_err(|e| format!("Write {}: {e}", out_path.display()))?;
    }

    Ok(dest_dir.to_string_lossy().into_owned())
}

pub(crate) fn format_ymd_utc(unix_ms: i64) -> String {
    graph::format_date_iso(unix_ms)
}

fn sanitize_folder_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.trim().chars() {
        if ch.is_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push(' ');
        }
        if out.chars().count() >= 56 {
            break;
        }
    }
    let compact = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        "meeting".to_owned()
    } else {
        compact
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_default_title(title: Option<&str>) -> bool {
    let trimmed = title.unwrap_or("").trim();
    trimmed.is_empty()
        || trimmed == "Запись"
        || trimmed == "Без названия"
        || trimmed.starts_with("Запись ")
        || trimmed.starts_with("Recording ")
}

fn format_utc_time(unix_ms: i64) -> String {
    let secs = (unix_ms / 1000).rem_euclid(86_400);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn rms_percent(samples: &[f32]) -> u8 {
    if samples.is_empty() {
        return 0;
    }
    let sum_sq: f64 = samples
        .iter()
        .filter(|s| s.is_finite())
        .map(|&s| f64::from(s) * f64::from(s))
        .sum();
    let rms = (sum_sq / samples.len() as f64).sqrt();
    if rms <= 1e-6 {
        return 0;
    }
    // Map -54 dBFS (room noise floor) .. -12 dBFS (loud speech) perceptually into 0..=100.
    let db = 20.0 * rms.log10();
    let norm = ((db + 54.0) / 42.0).clamp(0.0, 1.0);
    (norm.powf(0.85) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::rms_percent;

    #[test]
    fn maps_speech_levels_perceptually() {
        assert_eq!(rms_percent(&[]), 0);
        assert_eq!(rms_percent(&[0.0; 64]), 0);
        assert_eq!(rms_percent(&[0.001; 64]), 0);
        let soft = rms_percent(&[0.01; 64]);
        let normal = rms_percent(&[0.025; 64]);
        let loud = rms_percent(&[0.3; 64]);
        assert!((35..=45).contains(&soft), "soft={soft}");
        assert!((52..=65).contains(&normal), "normal={normal}");
        assert_eq!(loud, 100);
    }

    #[test]
    fn renames_speaker_in_transcript_files_and_preserves_other_speakers() {
        use std::sync::Arc;
        use voxi_domain::{ConversationId, TrackRole, TranscriptTurn};

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();
        let id = ConversationId::new().to_string();
        let turns = vec![
            TranscriptTurn {
                start_ms: 0,
                end_ms: 2_000,
                speaker: "Я".to_owned(),
                track: TrackRole::Microphone,
                text: "Привет".to_owned(),
            },
            TranscriptTurn {
                start_ms: 2_500,
                end_ms: 5_000,
                speaker: "Собеседник 1".to_owned(),
                track: TrackRole::System,
                text: "Привет, обсудим план".to_owned(),
            },
        ];
        backend
            .save_transcript_files(&id, "Синк", &turns, false)
            .unwrap();
        backend
            .rename_speaker(id.clone(), "Собеседник 1".to_owned(), "Алексей".to_owned())
            .unwrap();

        let loaded = backend.load_turns(&id);
        assert_eq!(loaded[0].speaker, "Я");
        assert_eq!(loaded[1].speaker, "Алексей");
        let md = std::fs::read_to_string(backend.recording_dir(&id).join("transcript.md")).unwrap();
        assert!(md.contains("Алексей"));
        assert!(!md.contains("Собеседник 1"));

        // Reject path traversal in delete_recording and select_recording.
        assert!(backend.delete_recording("../etc".to_owned()).is_err());
        assert!(backend.select_recording("../../secret".to_owned()).is_err());

        // Local time formatting matches SQLite localtime and respects ui_language.
        let now_ms = super::now_unix_ms();
        let hh_mm = backend.format_local_time_hh_mm(now_ms);
        assert_eq!(hh_mm.len(), 5);
        assert_eq!(
            backend.default_recording_title(now_ms, "en"),
            format!("Recording {hh_mm}")
        );
        assert_eq!(
            backend.default_recording_title(now_ms, "ru"),
            format!("Запись {hh_mm}")
        );

        assert!(backend.selected_full_note_markdown().is_err());

        backend.select_recording(id.clone()).unwrap();
        let plain_note = backend.selected_full_note_markdown().unwrap();
        assert!(plain_note.contains("Алексей"));
        assert!(plain_note.contains("Привет, обсудим план"));

        let analysis = voxi_domain::AnalysisV1 {
            schema_version: 1,
            conversation_id: ConversationId::parse(&id).unwrap(),
            generated_at_ms: 1_700_000_000_000,
            model: "qwen3:8b".to_owned(),
            title: "Планёрка команды".to_owned(),
            summary: "Согласовали план релиза.".to_owned(),
            key_points: vec![],
            action_items: vec![],
            entities: vec![],
        };
        std::fs::write(
            backend.recording_dir(&id).join("analysis.json"),
            serde_json::to_string_pretty(&analysis).unwrap(),
        )
        .unwrap();
        let full_note = backend.selected_full_note_markdown().unwrap();
        assert!(full_note.contains("Согласовали план релиза."));
        assert!(full_note.contains("## Расшифровка"));
        assert!(full_note.contains("Привет, обсудим план"));

        let mut next_settings = backend.snapshot().settings;
        assert!(!next_settings.ai.auto_title);
        next_settings.ai.auto_title = true;
        next_settings
            .engine_models
            .insert("whisper".to_owned(), voxi_whisper::ModelId::Small);
        next_settings
            .engine_models
            .insert("giga_am".to_owned(), voxi_whisper::ModelId::GigaAmV3E2eRnnt);
        let updated = backend.update_settings(next_settings).unwrap();
        assert!(updated.settings.ai.auto_title);
        assert_eq!(
            updated.settings.engine_models.get("whisper"),
            Some(&voxi_whisper::ModelId::Small)
        );
    }

    #[test]
    fn manages_screenshot_annotations_promotion_filmstrip_cleanup_and_delete() {
        use std::sync::Arc;
        use voxi_domain::{
            AnnotationItem, AnnotationsV1, ConversationId, RedactStyle, ScreenshotEntry,
            ScreenshotInterval, ScreenshotStatus, ScreenshotTrigger, ScreenshotsV1,
        };
        use voxi_screen_capture::session::encode_rgba_to_jpeg;

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();
        let conv_id = ConversationId::new();
        let id = conv_id.to_string();
        backend
            .upsert_recording_row(
                &id,
                "Screen Call",
                1_700_000_000_000,
                30_000,
                "ready",
                0,
                None,
            )
            .unwrap();
        backend.select_recording(id.clone()).unwrap();

        let rec_dir = backend.recording_dir(&id);
        std::fs::create_dir_all(rec_dir.join("filmstrip")).unwrap();
        let rgba = vec![200u8; 160 * 90 * 4];
        let jpg = encode_rgba_to_jpeg(&rgba, 160, 90, 82).unwrap();
        std::fs::write(rec_dir.join("filmstrip/s_1000.jpg"), &jpg).unwrap();

        let doc = ScreenshotsV1::new(
            conv_id,
            vec![ScreenshotEntry {
                id: "s_1000".to_owned(),
                timestamp_ms: 1_000,
                end_timestamp_ms: 5_000,
                intervals: vec![ScreenshotInterval {
                    start_ms: 1_000,
                    end_ms: 5_000,
                }],
                relative_path: "filmstrip/s_1000.jpg".to_owned(),
                filmstrip_path: Some("filmstrip/s_1000.jpg".to_owned()),
                width: 160,
                height: 90,
                app_name: Some("Figma".to_owned()),
                window_title: Some("UI".to_owned()),
                trigger: ScreenshotTrigger::Auto,
                status: ScreenshotStatus::Filmstrip,
                score_bps: 4000,
                pinned: false,
                caption: None,
                ocr_text: Some("Login Secret".to_owned()),
                linked_turn_index: None,
                annotations: AnnotationsV1::default(),
            }],
        );
        backend.save_screenshots_doc(&id, &doc).unwrap();
        assert!(backend
            .list_storage_items()
            .iter()
            .any(|item| item.id == "cache:filmstrip"));

        // Annotating promotes from filmstrip -> screenshots and bakes redactions on flatten.
        let ann = AnnotationsV1 {
            schema_version: 1,
            items: vec![AnnotationItem::Redact {
                id: "r1".to_owned(),
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 0.5,
                style: RedactStyle::Solid,
            }],
        };
        let state = backend
            .update_screenshot_annotations(
                id.clone(),
                "s_1000".to_owned(),
                ann,
                Some("API token hidden".to_owned()),
            )
            .unwrap();
        assert_eq!(state.screenshots[0].status, ScreenshotStatus::Promoted);
        assert!(state.screenshots[0].pinned);
        assert!(rec_dir.join("screenshots/s_1000.jpg").is_file());

        let (fw, fh, flat_rgba) = backend.flattened_screenshot_rgba(&id, "s_1000").unwrap();
        assert_eq!((fw, fh), (160, 90));
        assert!(flat_rgba[0] < 25);

        backend
            .delete_storage_items(vec!["cache:filmstrip".to_owned()])
            .unwrap();
        assert!(!rec_dir.join("filmstrip").exists());

        backend.delete_recording(id.clone()).unwrap();
        assert!(backend.load_screenshots(&id).is_empty());
    }

    #[test]
    fn post_call_alignment_promotes_deictic_and_demotes_flash_to_filmstrip() {
        use std::sync::Arc;
        use voxi_domain::{
            AnnotationsV1, ConversationId, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
            ScreenshotTrigger, ScreenshotsV1, TrackRole, TranscriptTurn,
        };
        use voxi_screen_capture::session::encode_rgba_to_jpeg;

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();
        let mut settings = backend.snapshot().settings;
        settings.screen_capture.ocr_enabled = false;
        backend.update_settings(settings).unwrap();

        let conv_id = ConversationId::new();
        let id = conv_id.to_string();
        backend
            .upsert_recording_row(
                &id,
                "Alignment Call",
                1_700_000_000_000,
                40_000,
                "ready",
                0,
                None,
            )
            .unwrap();
        let rec_dir = backend.recording_dir(&id);
        std::fs::create_dir_all(rec_dir.join("screenshots")).unwrap();

        let rgba = vec![140u8; 320 * 180 * 4];
        let jpg = encode_rgba_to_jpeg(&rgba, 320, 180, 82).unwrap();
        std::fs::write(rec_dir.join("screenshots/s_1000.jpg"), &jpg).unwrap();
        std::fs::write(rec_dir.join("screenshots/s_15000.jpg"), &jpg).unwrap();

        let doc = ScreenshotsV1::new(
            conv_id,
            vec![
                ScreenshotEntry {
                    id: "s_1000".to_owned(),
                    timestamp_ms: 1_000,
                    end_timestamp_ms: 1_500,
                    intervals: vec![ScreenshotInterval {
                        start_ms: 1_000,
                        end_ms: 1_500,
                    }],
                    relative_path: "screenshots/s_1000.jpg".to_owned(),
                    filmstrip_path: None,
                    width: 320,
                    height: 180,
                    app_name: Some("Finder".to_owned()),
                    window_title: Some("Desktop".to_owned()),
                    trigger: ScreenshotTrigger::Auto,
                    status: ScreenshotStatus::Promoted,
                    score_bps: 7500,
                    pinned: false,
                    caption: None,
                    ocr_text: None,
                    linked_turn_index: None,
                    annotations: AnnotationsV1::default(),
                },
                ScreenshotEntry {
                    id: "s_15000".to_owned(),
                    timestamp_ms: 15_000,
                    end_timestamp_ms: 25_000,
                    intervals: vec![ScreenshotInterval {
                        start_ms: 15_000,
                        end_ms: 25_000,
                    }],
                    relative_path: "screenshots/s_15000.jpg".to_owned(),
                    filmstrip_path: None,
                    width: 320,
                    height: 180,
                    app_name: Some("Figma".to_owned()),
                    window_title: Some("Architecture Diagram".to_owned()),
                    trigger: ScreenshotTrigger::Auto,
                    status: ScreenshotStatus::Promoted,
                    score_bps: 7500,
                    pinned: false,
                    caption: None,
                    ocr_text: None,
                    linked_turn_index: None,
                    annotations: AnnotationsV1::default(),
                },
            ],
        );
        backend.save_screenshots_doc(&id, &doc).unwrap();

        let turns = vec![TranscriptTurn {
            start_ms: 15_200,
            end_ms: 18_500,
            speaker: "Я".to_owned(),
            track: TrackRole::Microphone,
            text: "Смотри сюда на этот график и диаграмму".to_owned(),
        }];
        backend.align_recording_screenshots(&id, &turns).unwrap();

        let aligned = backend.load_screenshots(&id);
        assert_eq!(aligned.len(), 2);
        assert_eq!(aligned[0].status, ScreenshotStatus::Filmstrip);
        assert_eq!(aligned[0].relative_path, "filmstrip/s_1000.jpg");
        assert!(rec_dir.join("filmstrip/s_1000.jpg").is_file());
        assert!(!rec_dir.join("screenshots/s_1000.jpg").exists());

        assert_eq!(aligned[1].status, ScreenshotStatus::Promoted);
        assert_eq!(aligned[1].relative_path, "screenshots/s_15000.jpg");
        assert_eq!(aligned[1].linked_turn_index, Some(0));
        assert!(rec_dir.join("screenshots/s_15000.jpg").is_file());
    }

    #[test]
    fn legacy_settings_default_update_flags() {
        let parsed: super::AppSettings =
            serde_json::from_str(r#"{"ui_language":"en","show_graph":true}"#).unwrap();
        assert!(parsed.auto_check_updates);
        assert!(!parsed.auto_install_updates);
    }

    #[test]
    fn external_settings_update_emits_new_templates_without_restart() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        struct CountingEmitter(AtomicUsize);
        impl super::StateEmitter for CountingEmitter {
            fn emit_state(&self, _view: &super::DesktopViewState) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let emitter = Arc::new(CountingEmitter(AtomicUsize::new(0)));
        let backend = super::AppBackend::open(tmp.path().to_path_buf(), emitter.clone()).unwrap();

        let mut external = backend.snapshot().settings;
        external.ai.templates.push(crate::ai::AiTemplate {
            id: "interview_debrief".to_owned(),
            name: "Собеседование: разбор".to_owned(),
            filename: "interview_debrief.md".to_owned(),
            prompt: "Разбери собеседование".to_owned(),
            run_by_default: false,
        });
        super::save_settings_atomic(tmp.path(), &external).unwrap();

        assert!(backend.sync_external_settings_and_emit());
        let snap = backend.snapshot();
        assert!(snap
            .settings
            .ai
            .templates
            .iter()
            .any(|t| t.id == "interview_debrief"));
        assert!(emitter.0.load(Ordering::Acquire) >= 1);
        // Calling again with no file change is a no-op.
        assert!(!backend.sync_external_settings_and_emit());
    }

    #[test]
    fn cancel_analysis_clears_active_state_and_signals_immediately() {
        use std::sync::Arc;

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();

        *super::lock_or_recover(&backend.analyzing_id) = Some("conv-123".to_owned());
        *super::lock_or_recover(&backend.analysis_stage) = Some("1/3 · Саммари…".to_owned());
        backend.analysis_cancel.reset();

        let view = backend.cancel_analysis();
        assert!(backend.analysis_cancel.is_canceled());
        assert_eq!(view.analyzing_conversation_id, None);
        assert_eq!(view.analysis_stage, None);
    }

    #[test]
    fn update_ai_note_persists_markdown_edits_and_checkbox_toggles() {
        use std::sync::Arc;
        use voxi_domain::{AnalysisNoteV1, AnalysisNotesV1, ConversationId};

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();
        let conv_id = ConversationId::new();
        let id = conv_id.to_string();
        backend
            .upsert_recording_row(
                &id,
                "Interview",
                1_700_000_000_000,
                60_000,
                "ready",
                0,
                None,
            )
            .unwrap();
        backend.select_recording(id.clone()).unwrap();

        let doc = AnalysisNotesV1::new(
            conv_id,
            vec![AnalysisNoteV1 {
                id: "tasks".to_owned(),
                template_id: Some("tasks".to_owned()),
                title: "Таск-лист".to_owned(),
                filename: "tasks.md".to_owned(),
                model: "deepseek-flash".to_owned(),
                generated_at_ms: 1_700_000_001_000,
                prompt_used: "Extract tasks".to_owned(),
                markdown: "## Задачи\n- [ ] Отправить follow-up [01:20]".to_owned(),
            }],
        );
        backend.save_notes_doc(&id, &doc).unwrap();

        let updated = backend
            .update_ai_note(
                id.clone(),
                "tasks".to_owned(),
                "## Задачи\n- [x] Отправить follow-up [01:20]".to_owned(),
            )
            .unwrap();
        assert_eq!(
            updated.notes[0].markdown,
            "## Задачи\n- [x] Отправить follow-up [01:20]"
        );

        let on_disk = std::fs::read_to_string(
            tmp.path()
                .join("recordings")
                .join(&id)
                .join("notes")
                .join("tasks.md"),
        )
        .unwrap();
        assert!(on_disk.contains("- [x] Отправить follow-up"));

        let full = backend
            .selected_full_note_markdown_for(Some("tasks"))
            .unwrap();
        assert!(full.contains("- [x] Отправить follow-up"));
    }
}

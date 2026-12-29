use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use voxi_domain::{AnalysisNoteV1, AnalysisV1, ConversationId, ScreenshotEntry, TranscriptTurn};
use voxi_screen_capture::{session::ScreenCaptureSession, RecordingScreenStatus};
use voxi_whisper::{DownloadProgress, LiveTranscriber, ModelId, PreflightIssue};

use crate::{
    llama::LlamaStatusView, platform, settings_store::AppSettings, state::AppBackend,
    storage_io::lock_or_recover,
};

pub const STATE_EVENT: &str = "voxi://state";
pub const ASK_CHUNK_EVENT: &str = "voxi://ask-chunk";
pub const CALL_DETECTED_EVENT: &str = "voxi://call-detected";
pub const CALL_SILENCE_PROMPT_EVENT: &str = "voxi://call-silence-prompt";
pub(super) const ACTIVITY_WINDOW_MS: u64 = 500;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CallDetectedPayload {
    pub app_name: String,
    pub session_key: String,
    pub auto_start_secs: Option<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LiveBookmarkResult {
    pub timestamp_ms: u64,
    pub memo: String,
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
    pub sherpa_diarizer_found: bool,
    pub installed_diarization_models: Vec<String>,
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
    pub live_memo: String,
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
    pub project_id: Option<String>,
    pub has_user_notes: bool,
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
    pub user_notes: String,
    pub project_id: Option<String>,
    pub attendees: Vec<crate::calendar::CalendarAttendee>,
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
    fn emit_ask_chunk(&self, _payload: &crate::ai_types::AskChunkPayload) {}
    fn emit_call_detected(&self, _payload: &CallDetectedPayload) {}
    fn emit_silence_prompt(&self, _silent_secs: u64) {}
    fn emit_dictation_state(&self, _status: &crate::state::dictation::DictationStatusView) {}
    fn notify_if_unfocused(&self, _title: &str, _body: &str) {}
}

pub struct TauriEmitter(pub AppHandle);

impl StateEmitter for TauriEmitter {
    fn emit_state(&self, view: &DesktopViewState) {
        let _ = self.0.emit(STATE_EVENT, view);
        crate::sync_tray_and_window(&self.0, view);
    }

    fn emit_ask_chunk(&self, payload: &crate::ai_types::AskChunkPayload) {
        let _ = self.0.emit(ASK_CHUNK_EVENT, payload);
    }

    fn emit_call_detected(&self, payload: &CallDetectedPayload) {
        let _ = self.0.emit(CALL_DETECTED_EVENT, payload);
    }

    fn emit_silence_prompt(&self, silent_secs: u64) {
        let _ = self.0.emit(
            CALL_SILENCE_PROMPT_EVENT,
            serde_json::json!({ "silent_secs": silent_secs }),
        );
    }

    fn emit_dictation_state(&self, status: &crate::state::dictation::DictationStatusView) {
        let _ = self
            .0
            .emit(crate::state::dictation::DICTATION_STATE_EVENT, status);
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

pub(in crate::state) struct ResetFlag<'a>(pub(in crate::state) &'a AtomicBool);
impl Drop for ResetFlag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Default)]
pub(in crate::state) struct ActivityMetrics {
    pub(in crate::state) mic_level: AtomicU8,
    pub(in crate::state) sys_level: AtomicU8,
    pub(in crate::state) mic_peak: AtomicU8,
    pub(in crate::state) sys_peak: AtomicU8,
    pub(in crate::state) mic_last_ms: AtomicU64,
    pub(in crate::state) sys_last_ms: AtomicU64,
}

pub(in crate::state) struct ActiveRecordingContext {
    pub(in crate::state) conversation_id: ConversationId,
    pub(in crate::state) started_at: Instant,
    pub(in crate::state) created_at_ms: i64,
    pub(in crate::state) live_turns: Arc<Mutex<Vec<TranscriptTurn>>>,
    pub(in crate::state) live_memo: Arc<Mutex<String>>,
    pub(in crate::state) meeting: Option<crate::calendar::CalendarMeeting>,
    pub(in crate::state) live_transcriber: Arc<Mutex<Option<LiveTranscriber>>>,
    pub(in crate::state) screen_session: Option<Arc<ScreenCaptureSession>>,
    pub(in crate::state) stop_ticker: Arc<AtomicBool>,
    pub(in crate::state) _keep_awake: Option<platform::KeepAwakeGuard>,
}

pub(in crate::state) struct DownloadSlotGuard<'a>(pub(in crate::state) &'a AppBackend);

impl Drop for DownloadSlotGuard<'_> {
    fn drop(&mut self) {
        *lock_or_recover(&self.0.download_progress) = None;
    }
}

pub(in crate::state) fn is_default_title(title: Option<&str>) -> bool {
    let trimmed = title.unwrap_or("").trim();
    trimmed.is_empty()
        || trimmed == "Запись"
        || trimmed == "Без названия"
        || trimmed.starts_with("Запись ")
        || trimmed.starts_with("Recording ")
}

pub(in crate::state) fn format_utc_time(unix_ms: i64) -> String {
    let secs = (unix_ms / 1000).rem_euclid(86_400);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

pub(in crate::state) fn rms_percent(samples: &[f32]) -> u8 {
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

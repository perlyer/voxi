use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde::Serialize;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use voxi_capture_api::{CaptureAdapter, CaptureConfig};
use voxi_capture_api::{CaptureError, CaptureSink, PcmFrame};
use voxi_domain::TrackRole;
use voxi_whisper::{downsample_48k_to_16k_mono, transcribe_single_track_pcm};

use super::AppBackend;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use crate::capture::PlatformCaptureAdapter;
use crate::{
    ai::{self, AiProvider},
    platform,
    storage_io::{lock_or_recover, now_unix_ms},
};

pub const DICTATION_STATE_EVENT: &str = "voxi://dictation-state";
const MAX_DICTATION_SECS: usize = 120;
const MAX_DICTATION_SAMPLES_48K: usize = 48_000 * MAX_DICTATION_SECS;
const MAX_DICTATION_HISTORY: usize = 20;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationPhase {
    #[default]
    Idle,
    Recording,
    Transcribing,
    Done,
    Error,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DictationStatusView {
    pub phase: DictationPhase,
    pub elapsed_ms: u64,
    pub level: u8,
    pub text: Option<String>,
    pub pasted: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DictationHistoryItem {
    pub id: String,
    pub text: String,
    pub created_at_ms: i64,
    pub pasted: bool,
}

struct InMemoryMicSink {
    samples: Arc<Mutex<Vec<f32>>>,
    sample_rate: Arc<std::sync::atomic::AtomicU32>,
    channels: Arc<std::sync::atomic::AtomicU32>,
    peak_level: Arc<std::sync::atomic::AtomicU8>,
}

impl CaptureSink for InMemoryMicSink {
    fn push_pcm(&self, frame: PcmFrame) {
        if frame.role != TrackRole::Microphone {
            return;
        }
        let lvl = super::types::rms_percent(&frame.samples);
        self.peak_level.fetch_max(lvl, Ordering::AcqRel);
        let mut buf = lock_or_recover(&self.samples);
        if buf.len() >= MAX_DICTATION_SAMPLES_48K {
            return;
        }
        let remain = MAX_DICTATION_SAMPLES_48K - buf.len();
        buf.extend(frame.samples.iter().copied().take(remain));
    }

    fn push_event(&self, event: voxi_capture_api::CaptureEvent) {
        if let voxi_capture_api::CaptureEvent::FormatChanged {
            role: TrackRole::Microphone,
            sample_rate,
            channels,
        } = event
        {
            if sample_rate > 0 {
                self.sample_rate.store(sample_rate, Ordering::Release);
            }
            if channels > 0 {
                self.channels.store(channels, Ordering::Release);
            }
        }
    }
}

enum DictationCaptureHandle {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    MicOnly(voxi_capture_macos::MacOsMicCapture),
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    Full(PlatformCaptureAdapter),
}

impl DictationCaptureHandle {
    async fn start(
        preferred_mic: Option<String>,
        sink: Arc<dyn CaptureSink>,
    ) -> Result<Self, CaptureError> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let mut mic = voxi_capture_macos::MacOsMicCapture::default();
            mic.start(preferred_mic.as_deref(), sink)?;
            Ok(Self::MicOnly(mic))
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let mut adapter = PlatformCaptureAdapter::default();
            adapter
                .prepare(CaptureConfig {
                    system_sample_rate: 48_000,
                    excludes_current_process_audio: true,
                    microphone_device_id: preferred_mic,
                })
                .await?;
            adapter.start(sink).await?;
            Ok(Self::Full(adapter))
        }
    }

    async fn stop(&mut self) {
        match self {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Self::MicOnly(mic) => {
                let _ = mic.stop();
            }
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            Self::Full(adapter) => {
                let _ = adapter.stop().await;
            }
        }
    }

    #[allow(unused_mut)]
    fn stop_sync(mut self) {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let Self::MicOnly(mut mic) = self;
            let _ = mic.stop();
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            if tokio::runtime::Handle::try_current().is_err() {
                tauri::async_runtime::block_on(self.stop());
            } else {
                let _ = std::thread::Builder::new()
                    .name("voxi-dictation-shutdown".to_owned())
                    .spawn(move || {
                        tauri::async_runtime::block_on(self.stop());
                    });
            }
        }
    }
}

pub struct DictationState {
    pub phase: Mutex<DictationPhase>,
    pub status: Mutex<DictationStatusView>,
    pub history: Mutex<VecDeque<DictationHistoryItem>>,
    adapter: tokio::sync::Mutex<Option<DictationCaptureHandle>>,
    buffer: Arc<Mutex<Vec<f32>>>,
    sample_rate: Arc<std::sync::atomic::AtomicU32>,
    channels: Arc<std::sync::atomic::AtomicU32>,
    peak_level: Arc<std::sync::atomic::AtomicU8>,
    started_at: Mutex<Option<Instant>>,
    pub(in crate::state) transitioning: AtomicBool,
    session_id: AtomicU64,
    active_stop_ticker: Mutex<Option<Arc<AtomicBool>>>,
}

impl Default for DictationState {
    fn default() -> Self {
        Self {
            phase: Mutex::new(DictationPhase::Idle),
            status: Mutex::new(DictationStatusView::default()),
            history: Mutex::new(VecDeque::new()),
            adapter: tokio::sync::Mutex::new(None),
            buffer: Arc::new(Mutex::new(Vec::new())),
            sample_rate: Arc::new(std::sync::atomic::AtomicU32::new(48_000)),
            channels: Arc::new(std::sync::atomic::AtomicU32::new(1)),
            peak_level: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            started_at: Mutex::new(None),
            transitioning: AtomicBool::new(false),
            session_id: AtomicU64::new(0),
            active_stop_ticker: Mutex::new(None),
        }
    }
}

fn resample_to_16k_i16(samples: &[f32], src_rate: u32, channels: usize) -> Vec<i16> {
    if samples.is_empty() {
        return Vec::new();
    }
    let ch = channels.max(1);
    if src_rate == 48_000 {
        return downsample_48k_to_16k_mono(samples, ch);
    }
    let mono: Vec<f32> = if ch == 1 {
        samples.to_vec()
    } else {
        samples
            .chunks(ch)
            .map(|frame| frame.iter().copied().sum::<f32>() / frame.len() as f32)
            .collect()
    };
    if src_rate == 16_000 {
        return mono
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
    }
    let ratio = src_rate as f64 / 16_000.0;
    let out_len = ((mono.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = mono.get(idx).copied().unwrap_or(0.0);
        let b = mono.get(idx + 1).copied().unwrap_or(a);
        let val = a + (b - a) * frac;
        out.push((val.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

impl AppBackend {
    fn acquire_dictation_transition(&self) -> Result<super::types::ResetFlag<'_>, String> {
        if self
            .dictation
            .transitioning
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Dictation transition is already in progress".to_owned());
        }
        Ok(super::types::ResetFlag(&self.dictation.transitioning))
    }

    fn stop_active_dictation_ticker(&self) {
        if let Some(flag) = lock_or_recover(&self.dictation.active_stop_ticker).take() {
            flag.store(true, Ordering::Release);
        }
    }

    pub fn is_dictation_active(&self) -> bool {
        self.dictation.transitioning.load(Ordering::SeqCst)
            || matches!(
                *lock_or_recover(&self.dictation.phase),
                DictationPhase::Recording | DictationPhase::Transcribing
            )
    }

    pub(in crate::state) fn shutdown_dictation(&self) {
        self.dictation.session_id.fetch_add(1, Ordering::AcqRel);
        self.stop_active_dictation_ticker();
        if let Ok(mut guard) = self.dictation.adapter.try_lock() {
            if let Some(handle) = guard.take() {
                handle.stop_sync();
            }
        }
        lock_or_recover(&self.dictation.buffer).clear();
        *lock_or_recover(&self.dictation.started_at) = None;
        *lock_or_recover(&self.dictation.phase) = DictationPhase::Idle;
        *lock_or_recover(&self.dictation.status) = DictationStatusView::default();
    }

    pub fn dictation_status(&self) -> DictationStatusView {
        lock_or_recover(&self.dictation.status).clone()
    }

    pub fn dictation_history(&self) -> Vec<DictationHistoryItem> {
        lock_or_recover(&self.dictation.history)
            .iter()
            .cloned()
            .collect()
    }

    pub fn emit_dictation_error(&self, message: String) -> DictationStatusView {
        let err_view = DictationStatusView {
            phase: DictationPhase::Error,
            elapsed_ms: 0,
            level: 0,
            text: None,
            pasted: false,
            error: Some(message),
        };
        self.set_dictation_status(err_view.clone());
        err_view
    }

    fn set_dictation_status(&self, status: DictationStatusView) {
        let mut phase = lock_or_recover(&self.dictation.phase);
        *phase = status.phase;
        *lock_or_recover(&self.dictation.status) = status.clone();
        drop(phase);
        self.emitter.emit_dictation_state(&status);
    }

    fn update_dictation_recording_tick(&self, sid: u64, elapsed_ms: u64, level: u8) -> bool {
        let phase = lock_or_recover(&self.dictation.phase);
        if *phase != DictationPhase::Recording
            || self.dictation.session_id.load(Ordering::Acquire) != sid
        {
            return false;
        }
        let status = DictationStatusView {
            phase: DictationPhase::Recording,
            elapsed_ms,
            level,
            text: None,
            pasted: false,
            error: None,
        };
        *lock_or_recover(&self.dictation.status) = status.clone();
        drop(phase);
        self.emitter.emit_dictation_state(&status);
        true
    }

    pub async fn toggle_dictation(self: &Arc<Self>) -> Result<DictationStatusView, String> {
        let transition_guard = self.acquire_dictation_transition()?;
        let cur = *lock_or_recover(&self.dictation.phase);
        match cur {
            DictationPhase::Recording => self.finish_dictation_with_guard(transition_guard).await,
            DictationPhase::Transcribing => Ok(self.dictation_status()),
            DictationPhase::Idle | DictationPhase::Done | DictationPhase::Error => {
                self.start_dictation_locked().await
            }
        }
    }

    pub async fn start_dictation(self: &Arc<Self>) -> Result<DictationStatusView, String> {
        let _transition_guard = self.acquire_dictation_transition()?;
        self.start_dictation_locked().await
    }

    async fn start_dictation_locked(self: &Arc<Self>) -> Result<DictationStatusView, String> {
        if self.recording_starting.load(Ordering::SeqCst)
            || self.is_recording()
            || lock_or_recover(&self.processing).is_some()
        {
            return Err(
                "Stop call recording or wait for transcription before dictating".to_owned(),
            );
        }
        let settings = lock_or_recover(&self.settings).clone();
        if !settings.dictation_enabled {
            return Err("Voice dictation is disabled in Settings".to_owned());
        }
        if self.build_transcribe_options(&settings).is_none() {
            return Err("Download and select a speech model first".to_owned());
        }

        self.stop_active_dictation_ticker();
        let sid = self.dictation.session_id.fetch_add(1, Ordering::AcqRel) + 1;
        lock_or_recover(&self.dictation.buffer).clear();
        self.dictation.sample_rate.store(48_000, Ordering::Release);
        self.dictation.channels.store(1, Ordering::Release);
        self.dictation.peak_level.store(0, Ordering::Release);

        let chosen_mic = if platform::is_clamshell_closed() {
            settings
                .clamshell_microphone
                .clone()
                .or_else(|| settings.preferred_microphone.clone())
        } else {
            settings.preferred_microphone.clone()
        };

        let sink = Arc::new(InMemoryMicSink {
            samples: Arc::clone(&self.dictation.buffer),
            sample_rate: Arc::clone(&self.dictation.sample_rate),
            channels: Arc::clone(&self.dictation.channels),
            peak_level: Arc::clone(&self.dictation.peak_level),
        });
        let mut handle = DictationCaptureHandle::start(chosen_mic, sink)
            .await
            .map_err(|e: CaptureError| match e {
                CaptureError::NativeFailure(10) => "DICTATION_MIC_PERMISSION_DENIED".to_owned(),
                other => other.to_string(),
            })?;

        // If cancel_dictation / shutdown raced while starting audio capture, stop immediately.
        if self.dictation.session_id.load(Ordering::Acquire) != sid {
            handle.stop().await;
            return Ok(self.dictation_status());
        }

        *self.dictation.adapter.lock().await = Some(handle);
        let started = Instant::now();
        *lock_or_recover(&self.dictation.started_at) = Some(started);
        let stop_flag = Arc::new(AtomicBool::new(false));
        *lock_or_recover(&self.dictation.active_stop_ticker) = Some(Arc::clone(&stop_flag));

        let status = DictationStatusView {
            phase: DictationPhase::Recording,
            elapsed_ms: 0,
            level: 0,
            text: None,
            pasted: false,
            error: None,
        };
        self.set_dictation_status(status.clone());

        let this = Arc::clone(self);
        let peak_ref = Arc::clone(&self.dictation.peak_level);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(120));
            let mut smoothed_level = 0_u8;
            while !stop_flag.load(Ordering::Acquire)
                && this.dictation.session_id.load(Ordering::Acquire) == sid
            {
                interval.tick().await;
                if stop_flag.load(Ordering::Acquire)
                    || this.dictation.session_id.load(Ordering::Acquire) != sid
                {
                    break;
                }
                let elapsed_ms = started.elapsed().as_millis() as u64;
                if elapsed_ms >= (MAX_DICTATION_SECS as u64) * 1000 {
                    let _ = this.finish_dictation().await;
                    break;
                }
                let held = peak_ref.swap(0, Ordering::AcqRel);
                smoothed_level = if held > 0 {
                    held
                } else {
                    let decayed = smoothed_level.saturating_mul(60) / 100;
                    if decayed < 3 {
                        0
                    } else {
                        decayed
                    }
                };
                if !this.update_dictation_recording_tick(sid, elapsed_ms, smoothed_level) {
                    break;
                }
            }
        });

        Ok(status)
    }

    pub async fn cancel_dictation(&self) -> DictationStatusView {
        self.dictation.session_id.fetch_add(1, Ordering::AcqRel);
        self.stop_active_dictation_ticker();
        if let Some(mut handle) = self.dictation.adapter.lock().await.take() {
            handle.stop().await;
        }
        lock_or_recover(&self.dictation.buffer).clear();
        *lock_or_recover(&self.dictation.started_at) = None;
        let idle = DictationStatusView::default();
        self.set_dictation_status(idle.clone());
        idle
    }

    pub async fn finish_dictation(self: &Arc<Self>) -> Result<DictationStatusView, String> {
        let transition_guard = self.acquire_dictation_transition()?;
        if *lock_or_recover(&self.dictation.phase) != DictationPhase::Recording {
            return Ok(self.dictation_status());
        }
        self.finish_dictation_with_guard(transition_guard).await
    }

    async fn finish_dictation_with_guard(
        self: &Arc<Self>,
        transition_guard: super::types::ResetFlag<'_>,
    ) -> Result<DictationStatusView, String> {
        let sid = self.dictation.session_id.load(Ordering::Acquire);
        self.stop_active_dictation_ticker();
        if let Some(mut handle) = self.dictation.adapter.lock().await.take() {
            handle.stop().await;
        }
        let elapsed_ms = lock_or_recover(&self.dictation.started_at)
            .take()
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let raw_samples = std::mem::take(&mut *lock_or_recover(&self.dictation.buffer));
        let src_rate = self.dictation.sample_rate.load(Ordering::Acquire);
        let src_channels = self.dictation.channels.load(Ordering::Acquire) as usize;

        if self.dictation.session_id.load(Ordering::Acquire) != sid {
            return Ok(self.dictation_status());
        }

        if raw_samples.len() < 2_400 {
            let idle = DictationStatusView::default();
            self.set_dictation_status(idle.clone());
            return Ok(idle);
        }

        self.set_dictation_status(DictationStatusView {
            phase: DictationPhase::Transcribing,
            elapsed_ms,
            level: 0,
            text: None,
            pasted: false,
            error: None,
        });
        // Capture stop is finished and phase is now `Transcribing`; release transition
        // guard so `cancel_dictation` or status queries do not stall during ASR.
        drop(transition_guard);

        let settings = lock_or_recover(&self.settings).clone();
        let Some(mut opts) = self.build_transcribe_options(&settings) else {
            let err_view = DictationStatusView {
                phase: DictationPhase::Error,
                elapsed_ms,
                level: 0,
                text: None,
                pasted: false,
                error: Some("Speech engine is not ready".to_owned()),
            };
            self.set_dictation_status(err_view.clone());
            return Ok(err_view);
        };
        opts.deduplicate_echo = false;
        opts.echo_cancellation_dsp = false;
        opts.diarize_other_track = false;
        opts.diarization = None;

        let this = Arc::clone(self);
        let res = tokio::task::spawn_blocking(move || -> Result<DictationStatusView, String> {
            let pcm_16k = resample_to_16k_i16(&raw_samples, src_rate, src_channels);
            let turns =
                transcribe_single_track_pcm(&this.server_manager, &pcm_16k, "You", &opts, |_| {})
                    .map_err(|e| e.to_string())?;
            let mut text = turns
                .into_iter()
                .map(|t| t.text.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty() {
                return Ok(DictationStatusView::default());
            }

            if settings.dictation_ai_polish && settings.ai.provider != AiProvider::Disabled {
                let mut ai_cfg = settings.ai.clone();
                if this
                    .ensure_managed_llama_running(&mut ai_cfg, settings.backend)
                    .is_ok()
                {
                    if let Ok(runtime) = crate::ai_types::resolve_ai_runtime(&ai_cfg, true, true) {
                        if let Ok(client) = ai::http::build_async_client(Duration::from_secs(20)) {
                            let sys = "Clean up speech dictation punctuation and remove accidental repetitions. Keep the exact language, wording, and meaning. Return ONLY the cleaned text.";
                            let msgs = vec![serde_json::json!({ "role": "user", "content": text })];
                            if let Ok(polished) =
                                ai::completion::chat_completion_messages_with_budget(
                                    &client,
                                    &runtime.base_url,
                                    &runtime.api_key,
                                    &runtime.model,
                                    sys,
                                    &msgs,
                                    false,
                                    512,
                                    None,
                                    None,
                                )
                            {
                                let no_think = ai::strip_think_tags_preserving_edges(&polished);
                                let stripped = ai::strip_markdown_outer_fence(&no_think);
                                let clean = stripped.trim();
                                if !clean.is_empty() {
                                    text = clean.to_owned();
                                }
                            }
                        }
                    }
                }
            }

            let pasted = platform::paste_text_into_active_app(&text, settings.dictation_auto_paste)
                .unwrap_or(false);
            let item = DictationHistoryItem {
                id: voxi_domain::ConversationId::new().to_string(),
                text: text.clone(),
                created_at_ms: now_unix_ms(),
                pasted,
            };
            {
                let mut hist = lock_or_recover(&this.dictation.history);
                hist.push_front(item);
                while hist.len() > MAX_DICTATION_HISTORY {
                    hist.pop_back();
                }
            }
            if !pasted {
                let (title, body) = if settings.ui_language.eq_ignore_ascii_case("en") {
                    ("Copied to clipboard", text.chars().take(80).collect::<String>())
                } else {
                    ("Скопировано в буфер", text.chars().take(80).collect::<String>())
                };
                this.emitter.notify_if_unfocused(title, &body);
            }
            Ok(DictationStatusView {
                phase: DictationPhase::Done,
                elapsed_ms,
                level: 0,
                text: Some(text),
                pasted,
                error: None,
            })
        })
        .await
        .map_err(|e| e.to_string())?;

        if self.dictation.session_id.load(Ordering::Acquire) != sid {
            return Ok(self.dictation_status());
        }

        match res {
            Ok(view) => {
                self.set_dictation_status(view.clone());
                Ok(view)
            }
            Err(err) => {
                let err_view = DictationStatusView {
                    phase: DictationPhase::Error,
                    elapsed_ms,
                    level: 0,
                    text: None,
                    pasted: false,
                    error: Some(err),
                };
                self.set_dictation_status(err_view.clone());
                Ok(err_view)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::NullEmitter;

    #[test]
    fn dictation_tick_guard_and_transition_lock_prevent_stale_clobber() {
        let dir = std::env::temp_dir().join(format!(
            "voxi-dictation-guard-test-{}",
            voxi_domain::ConversationId::new()
        ));
        let backend = AppBackend::open(dir.clone(), Arc::new(NullEmitter)).unwrap();

        // Transition guard rejects overlapping calls until dropped.
        let guard = backend.acquire_dictation_transition().unwrap();
        assert!(backend.acquire_dictation_transition().is_err());
        assert!(backend.is_dictation_active());
        drop(guard);
        assert!(!backend.is_dictation_active());

        // Stale session id or non-Recording phase cannot clobber status.
        let sid = backend.dictation.session_id.fetch_add(1, Ordering::AcqRel) + 1;
        backend.set_dictation_status(DictationStatusView {
            phase: DictationPhase::Recording,
            elapsed_ms: 100,
            level: 10,
            text: None,
            pasted: false,
            error: None,
        });
        assert!(backend.update_dictation_recording_tick(sid, 220, 42));
        assert_eq!(backend.dictation_status().elapsed_ms, 220);

        // Moving to Idle or advancing session_id blocks stale ticks.
        backend.set_dictation_status(DictationStatusView::default());
        assert!(!backend.update_dictation_recording_tick(sid, 340, 50));
        assert_eq!(backend.dictation_status().phase, DictationPhase::Idle);

        backend.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
};

use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureSink, PcmFrame,
};
use voxi_domain::{ConversationId, ManifestV1, TimestampNs, TrackRole};
use voxi_storage::{
    recover_all, AudioGap, CanonicalPcmBuffer, DiskBudgetState, DurableFs, FreeSpaceProvider,
    RecoveredConversation, SpoolStore, StdDurableFs, StorageError, SystemFreeSpaceProvider,
};

type BeforeSealHook = Arc<dyn Fn(&Path) -> Result<(), StorageError> + Send + Sync>;
pub type LivePcmTap = Arc<dyn Fn(&PcmFrame) + Send + Sync>;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Resets `RecorderService.state` (and clears `active` if requested) if an
/// async `record()` or `stop()` future is cancelled/dropped across an `.await`.
struct StateResetGuard<'a, F: DurableFs> {
    state: &'a mut RecordingState,
    active: Option<Arc<Mutex<Option<SpoolStore<F>>>>>,
    on_drop: RecordingState,
    armed: bool,
}

impl<F: DurableFs> StateResetGuard<'_, F> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl<F: DurableFs> Drop for StateResetGuard<'_, F> {
    fn drop(&mut self) {
        if self.armed {
            if let Some(active) = &self.active {
                *lock_unpoisoned(active) = None;
            }
            *self.state = self.on_drop;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordingState {
    Idle,
    Preparing,
    Recording,
    Stopping,
    Sealing,
    Interrupted,
    Recovering,
    CaptureStopped,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordRequest {
    pub conversation_id: ConversationId,
    pub microphone_device_id: Option<String>,
}
impl RecordRequest {
    pub fn new(conversation_id: ConversationId) -> Self {
        Self {
            conversation_id,
            microphone_device_id: None,
        }
    }

    pub fn with_microphone(mut self, microphone_device_id: Option<String>) -> Self {
        self.microphone_device_id = microphone_device_id;
        self
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedConversation {
    pub conversation_id: ConversationId,
    pub root: PathBuf,
    pub manifest: ManifestV1,
}
#[derive(Debug)]
pub enum RecorderError {
    Capture(CaptureError),
    Storage(StorageError),
    AlreadyRecording,
    NotRecording,
    Interrupted,
    Busy,
}
impl std::fmt::Display for RecorderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RecorderError {}
impl From<CaptureError> for RecorderError {
    fn from(value: CaptureError) -> Self {
        Self::Capture(value)
    }
}
impl From<StorageError> for RecorderError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

struct RecordingSink<F: DurableFs> {
    active: Arc<Mutex<Option<SpoolStore<F>>>>,
    error: Arc<Mutex<Option<StorageError>>>,
    note: Arc<Mutex<Option<String>>>,
    fatal: Arc<Mutex<bool>>,
    live_tap: Arc<Mutex<Option<LivePcmTap>>>,
    free_space: Arc<dyn FreeSpaceProvider + Send + Sync>,
    budget_check_frames: AtomicU64,
    budget_checked_once: AtomicBool,
}
impl<F: DurableFs> RecordingSink<F> {
    fn store(&self, result: Result<(), StorageError>) {
        if let Err(error) = result {
            *lock_unpoisoned(&self.note) = Some(error.to_string());
            *lock_unpoisoned(&self.error) = Some(error);
        }
    }
}
impl<F: DurableFs + Send> CaptureSink for RecordingSink<F> {
    fn push_pcm(&self, frame: PcmFrame) {
        let tap = lock_unpoisoned(&self.live_tap).clone();
        if let Some(tap) = tap {
            tap(&frame);
        }
        let channels: u8 = match frame.role {
            TrackRole::Microphone => 1,
            TrackRole::System => 2,
        };
        let pushed_frames = (frame.samples.len() / usize::from(channels)) as u64;
        let result = {
            let mut active = lock_unpoisoned(&self.active);
            match active.as_mut() {
                None => Err(StorageError::Stopped),
                Some(spool) => {
                    let mut budget_error = None;
                    if !spool.is_stopped() {
                        let check_interval = spool
                            .segment_frames
                            .clamp(1, SpoolStore::<F>::SYNC_INTERVAL_FRAMES);
                        let is_first = !self.budget_checked_once.swap(true, Ordering::AcqRel);
                        let accumulated = self
                            .budget_check_frames
                            .fetch_add(pushed_frames, Ordering::AcqRel)
                            .saturating_add(pushed_frames);
                        if is_first || accumulated >= check_interval {
                            self.budget_check_frames.store(0, Ordering::Release);
                            match spool.check_disk_budget(&self.free_space) {
                                Ok(
                                    DiskBudgetState::Healthy
                                    | DiskBudgetState::Warning
                                    | DiskBudgetState::Stop,
                                ) => {}
                                Err(StorageError::Io(ref err))
                                    if err.kind() == std::io::ErrorKind::Unsupported => {}
                                Err(err) => budget_error = Some(err),
                            }
                        }
                    }
                    if let Some(err) = budget_error {
                        Err(err)
                    } else {
                        spool.append_pcm(
                            frame.role,
                            CanonicalPcmBuffer {
                                samples: frame.samples.into_iter().map(float_to_pcm).collect(),
                                sample_rate_hz: 48_000,
                                channels,
                            },
                        )
                    }
                }
            }
        };
        self.store(result);
    }
    fn push_event(&self, event: CaptureEvent) {
        match event {
            CaptureEvent::DeviceChanged { role, .. } | CaptureEvent::FormatChanged { role, .. } => {
                let result = lock_unpoisoned(&self.active)
                    .as_mut()
                    .ok_or(StorageError::Stopped)
                    .and_then(|spool| spool.rotate(role, boundary()));
                self.store(result);
            }
            CaptureEvent::Fatal { .. } => {
                *lock_unpoisoned(&self.fatal) = true;
                if let Some(spool) = lock_unpoisoned(&self.active).as_mut() {
                    for role in [TrackRole::Microphone, TrackRole::System] {
                        let _ = spool.rotate(role, boundary());
                    }
                }
            }
            _ => {}
        }
    }
}

pub struct RecorderService<A: CaptureAdapter, F: DurableFs + Clone = StdDurableFs> {
    adapter: A,
    spool_root: PathBuf,
    durable_fs: F,
    state: RecordingState,
    active: Arc<Mutex<Option<SpoolStore<F>>>>,
    /// Last storage error seen while capturing; `stop` reports it unless the
    /// spool recovered from it with at most a small, silence-filled gap.
    callback_error: Arc<Mutex<Option<StorageError>>>,
    /// The same error as text, kept after `stop` until the next `record`.
    capture_error_note: Arc<Mutex<Option<String>>>,
    fatal: Arc<Mutex<bool>>,
    sealed: Option<SealedConversation>,
    before_seal: Option<BeforeSealHook>,
    live_tap: Arc<Mutex<Option<LivePcmTap>>>,
    free_space_provider: Option<Arc<dyn FreeSpaceProvider + Send + Sync>>,
    segment_frames: u64,
    max_gap_frames: u64,
    /// Gap of the recording that was sealed last; kept until the next record.
    sealed_gap: AudioGap,
}
impl<A: CaptureAdapter> RecorderService<A, StdDurableFs> {
    pub fn new(adapter: A, spool_root: impl AsRef<Path>) -> Self {
        Self::new_with_fs(adapter, spool_root, StdDurableFs)
    }
}
impl<A: CaptureAdapter, F: DurableFs + Clone + Send + 'static> RecorderService<A, F> {
    pub fn new_with_fs(adapter: A, spool_root: impl AsRef<Path>, durable_fs: F) -> Self {
        Self {
            adapter,
            spool_root: spool_root.as_ref().to_path_buf(),
            durable_fs,
            state: RecordingState::Idle,
            active: Arc::new(Mutex::new(None)),
            callback_error: Arc::new(Mutex::new(None)),
            capture_error_note: Arc::new(Mutex::new(None)),
            fatal: Arc::new(Mutex::new(false)),
            sealed: None,
            before_seal: None,
            live_tap: Arc::new(Mutex::new(None)),
            free_space_provider: None,
            segment_frames: SpoolStore::<F>::DEFAULT_SEGMENT_FRAMES,
            max_gap_frames: SpoolStore::<F>::MAX_GAP_FRAMES,
            sealed_gap: AudioGap::default(),
        }
    }
    pub fn state(&self) -> RecordingState {
        self.state
    }
    pub fn set_live_tap(&mut self, tap: Option<LivePcmTap>) {
        *lock_unpoisoned(&self.live_tap) = tap;
    }
    /// Overrides the OS free-space provider used for disk-budget enforcement
    /// (defaults to [`SystemFreeSpaceProvider`] on the active spool root).
    pub fn set_free_space_provider(&mut self, provider: Arc<dyn FreeSpaceProvider + Send + Sync>) {
        self.free_space_provider = Some(provider);
    }
    /// Drains any pending disk-budget warnings recorded by the active spool.
    pub fn take_disk_warnings(&self) -> Vec<String> {
        match lock_unpoisoned(&self.active).as_mut() {
            Some(spool) => spool.take_disk_warnings().collect(),
            None => Vec::new(),
        }
    }
    /// Segment length, in frames, of recordings started after this call.
    pub fn set_segment_frames(&mut self, frames: u64) {
        self.segment_frames = frames;
    }
    /// Longest refused span per track, in frames, of recordings started after
    /// this call that may be replaced by silence instead of failing `stop`.
    pub fn set_max_gap_frames(&mut self, frames: u64) {
        self.max_gap_frames = frames;
    }
    /// Audio the current or last sealed recording lost and replaced with
    /// silence. It survives repeated `stop` calls until the next `record`.
    pub fn audio_gap(&self) -> AudioGap {
        match lock_unpoisoned(&self.active).as_ref() {
            Some(spool) => spool.audio_gap(),
            None => self.sealed_gap,
        }
    }
    /// The last storage error seen while capturing the current or last
    /// recording, if any. Reading it does not clear it.
    pub fn last_capture_storage_error(&self) -> Option<String> {
        lock_unpoisoned(&self.capture_error_note).clone()
    }
    pub fn set_before_seal_hook(&mut self, hook: BeforeSealHook) {
        self.before_seal = Some(hook);
    }
    pub async fn record(&mut self, request: RecordRequest) -> Result<(), RecorderError> {
        if matches!(
            self.state,
            RecordingState::Interrupted | RecordingState::CaptureStopped
        ) {
            *lock_unpoisoned(&self.active) = None;
            *lock_unpoisoned(&self.callback_error) = None;
            *lock_unpoisoned(&self.fatal) = false;
            self.state = RecordingState::Idle;
        }
        if self.state != RecordingState::Idle {
            return Err(RecorderError::AlreadyRecording);
        }
        self.sealed = None;
        self.state = RecordingState::Preparing;
        let capture_config = CaptureConfig {
            microphone_device_id: request.microphone_device_id,
            ..CaptureConfig::default()
        };
        {
            let guard = StateResetGuard {
                state: &mut self.state,
                active: Some(Arc::clone(&self.active)),
                on_drop: RecordingState::Idle,
                armed: true,
            };
            let result = self.adapter.prepare(capture_config).await;
            guard.disarm();
            if let Err(error) = result {
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        }
        let spool = match SpoolStore::begin_with_fs(
            &self.spool_root,
            request.conversation_id,
            self.durable_fs.clone(),
            self.segment_frames,
        ) {
            Ok(mut spool) => {
                spool.max_gap_frames = self.max_gap_frames;
                spool
            }
            Err(error) => {
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        };
        let free_space: Arc<dyn FreeSpaceProvider + Send + Sync> = match &self.free_space_provider {
            Some(provider) => Arc::clone(provider),
            None => Arc::new(SystemFreeSpaceProvider::new(spool.root())),
        };
        *lock_unpoisoned(&self.active) = Some(spool);
        *lock_unpoisoned(&self.callback_error) = None;
        *lock_unpoisoned(&self.capture_error_note) = None;
        self.sealed_gap = AudioGap::default();
        *lock_unpoisoned(&self.fatal) = false;
        let sink = Arc::new(RecordingSink {
            active: Arc::clone(&self.active),
            error: Arc::clone(&self.callback_error),
            note: Arc::clone(&self.capture_error_note),
            fatal: Arc::clone(&self.fatal),
            live_tap: Arc::clone(&self.live_tap),
            free_space,
            budget_check_frames: AtomicU64::new(0),
            budget_checked_once: AtomicBool::new(false),
        });
        {
            let guard = StateResetGuard {
                state: &mut self.state,
                active: Some(Arc::clone(&self.active)),
                on_drop: RecordingState::Interrupted,
                armed: true,
            };
            let result = self.adapter.start(sink).await;
            guard.disarm();
            if let Err(error) = result {
                *lock_unpoisoned(&self.active) = None;
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        }
        self.sealed = None;
        self.state = RecordingState::Recording;
        Ok(())
    }
    pub async fn stop(&mut self) -> Result<SealedConversation, RecorderError> {
        if let Some(sealed) = &self.sealed {
            return Ok(sealed.clone());
        }
        if self.state != RecordingState::Recording && self.state != RecordingState::CaptureStopped {
            return Err(RecorderError::NotRecording);
        }
        if self.state == RecordingState::Recording {
            self.state = RecordingState::Stopping;
            let guard = StateResetGuard {
                state: &mut self.state,
                active: Some(Arc::clone(&self.active)),
                on_drop: RecordingState::Interrupted,
                armed: true,
            };
            let result = self.adapter.stop().await;
            guard.disarm();
            if let Err(error) = result {
                self.state = RecordingState::Recording;
                return Err(error.into());
            }
            self.state = RecordingState::CaptureStopped;
        }
        if *lock_unpoisoned(&self.fatal) {
            if let Some(spool) = lock_unpoisoned(&self.active).as_mut() {
                for role in [TrackRole::Microphone, TrackRole::System] {
                    let _ = spool.rotate(role, boundary());
                }
            }
            *lock_unpoisoned(&self.active) = None;
            self.state = RecordingState::Idle;
            return Err(RecorderError::Interrupted);
        }
        if let Some(error) = lock_unpoisoned(&self.callback_error).take() {
            // Only a failure the spool recovered from during capture, with a
            // small gap already replaced by silence, lets the recording seal;
            // the gap stays reported through `audio_gap`. Anything else fails
            // exactly as it always did, and a retried stop seals what was
            // committed without writing any silence.
            let recovered = lock_unpoisoned(&self.active)
                .as_ref()
                .is_some_and(SpoolStore::gaps_recovered);
            if !recovered {
                self.state = RecordingState::CaptureStopped;
                return Err(error.into());
            }
        }
        self.state = RecordingState::Sealing;
        {
            let mut active = lock_unpoisoned(&self.active);
            let spool = active.as_mut().ok_or(RecorderError::NotRecording)?;
            for role in [TrackRole::Microphone, TrackRole::System] {
                if let Err(error) = spool.rotate(role, boundary()) {
                    self.state = RecordingState::CaptureStopped;
                    return Err(error.into());
                }
            }
        }
        if let Some(hook) = &self.before_seal {
            let root = lock_unpoisoned(&self.active)
                .as_ref()
                .ok_or(RecorderError::NotRecording)?
                .root()
                .to_path_buf();
            if let Err(error) = hook(&root) {
                *lock_unpoisoned(&self.active) = None;
                self.state = RecordingState::Interrupted;
                return Err(error.into());
            }
        }
        let spool = lock_unpoisoned(&self.active)
            .take()
            .ok_or(RecorderError::NotRecording)?;
        self.sealed_gap = spool.audio_gap();
        let raw = match spool.stop_and_seal() {
            Ok(raw) => raw,
            Err(error) => {
                self.state = RecordingState::Interrupted;
                return Err(error.into());
            }
        };
        let sealed = SealedConversation {
            conversation_id: raw.manifest.conversation_id,
            root: raw.root,
            manifest: raw.manifest,
        };
        self.sealed = Some(sealed.clone());
        self.state = RecordingState::Idle;
        Ok(sealed)
    }
    pub async fn recover(&mut self) -> Result<Vec<RecoveredConversation>, RecorderError> {
        if matches!(
            self.state,
            RecordingState::Preparing
                | RecordingState::Recording
                | RecordingState::Stopping
                | RecordingState::Sealing
        ) {
            return Err(RecorderError::Busy);
        }
        self.sealed = None;
        *lock_unpoisoned(&self.active) = None;
        *lock_unpoisoned(&self.callback_error) = None;
        *lock_unpoisoned(&self.fatal) = false;
        self.state = RecordingState::Recovering;
        let recovered = match recover_all(&self.spool_root) {
            Ok(value) => value,
            Err(error) => {
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        };
        self.state = RecordingState::Idle;
        Ok(recovered)
    }
}
fn boundary() -> voxi_storage::SegmentBoundary {
    voxi_storage::SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}
fn float_to_pcm(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use voxi_capture_api::{CaptureLevels, PreparedCapture};

    struct ScriptedAdapter {
        fail_prepare: bool,
        fail_start: bool,
    }

    #[async_trait]
    impl CaptureAdapter for ScriptedAdapter {
        async fn prepare(
            &mut self,
            _config: CaptureConfig,
        ) -> Result<PreparedCapture, CaptureError> {
            if self.fail_prepare {
                return Err(CaptureError::NativeFailure(1));
            }
            Ok(PreparedCapture)
        }

        async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            if self.fail_start {
                return Err(CaptureError::NativeFailure(2));
            }
            sink.push_pcm(PcmFrame {
                role: TrackRole::Microphone,
                samples: vec![0.1; 128],
                timestamp_ns: TimestampNs(0),
            });
            sink.push_pcm(PcmFrame {
                role: TrackRole::System,
                samples: vec![0.1; 256],
                timestamp_ns: TimestampNs(0),
            });
            Ok(())
        }

        async fn stop(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }

        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    #[tokio::test]
    async fn record_failure_and_recover_clear_previous_sealed_recording() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = ScriptedAdapter {
            fail_prepare: false,
            fail_start: false,
        };
        let mut service = RecorderService::new(adapter, dir.path());

        let first_id = ConversationId::new();
        service.record(RecordRequest::new(first_id)).await.unwrap();
        let sealed = service.stop().await.unwrap();
        assert_eq!(sealed.conversation_id, first_id);

        // Failed prepare() must clear cached `self.sealed` so a subsequent stop() fails closed.
        service.adapter.fail_prepare = true;
        assert!(service
            .record(RecordRequest::new(ConversationId::new()))
            .await
            .is_err());
        assert!(matches!(
            service.stop().await,
            Err(RecorderError::NotRecording)
        ));

        // Re-record successfully, then fail start().
        service.adapter.fail_prepare = false;
        let second_id = ConversationId::new();
        service.record(RecordRequest::new(second_id)).await.unwrap();
        let sealed2 = service.stop().await.unwrap();
        assert_eq!(sealed2.conversation_id, second_id);

        service.adapter.fail_start = true;
        assert!(service
            .record(RecordRequest::new(ConversationId::new()))
            .await
            .is_err());
        assert!(matches!(
            service.stop().await,
            Err(RecorderError::NotRecording)
        ));

        // Re-record successfully, then call recover(): cached `self.sealed` must be cleared.
        service.adapter.fail_start = false;
        let third_id = ConversationId::new();
        service.record(RecordRequest::new(third_id)).await.unwrap();
        let _ = service.stop().await.unwrap();
        let _ = service.recover().await.unwrap();
        assert!(matches!(
            service.stop().await,
            Err(RecorderError::NotRecording)
        ));
    }
}

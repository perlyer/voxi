use std::{
    collections::{BTreeMap, VecDeque},
    ffi::c_void,
    ptr::NonNull,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender, TrySendError},
        Arc,
    },
    thread::JoinHandle,
    time::Duration,
};

use async_trait::async_trait;
use voxi_capture_api::{
    load_level, rms_f32, store_level, CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent,
    CaptureLevels, CaptureMetrics, CaptureSink, PcmFrame, PreparedCapture, LEVEL_NONE_BITS,
};
use voxi_domain::{TimestampNs, TrackRole};

const QUEUE_CAPACITY: usize = 256;
const CONTROL_QUEUE_CAPACITY: usize = 16;
const CONTROL_SLOT_COUNT: usize = 10;
const BARRIER_FRAME_CAPACITY: usize = 256;
const CONTROL_SLOT_PENDING: u64 = 1 << 63;
const ROLE_SYSTEM: u32 = 1;
const ROLE_MICROPHONE: u32 = 2;
const EVENT_PERMISSION_DENIED: u32 = 1;
const EVENT_DEVICE_CHANGED: u32 = 2;
const EVENT_FORMAT_CHANGED: u32 = 3;
const EVENT_GAP: u32 = 4;
const EVENT_FATAL: u32 = 5;
const EVENT_DEVICE_OBSERVED: u32 = 6;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[repr(C)]
struct NativeSession {
    _private: [u8; 0],
}
type PcmCallback = unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64);
type EventCallback = unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" {
    fn voxi_capture_create(
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut NativeSession;
    fn voxi_capture_set_microphone(
        session: *mut NativeSession,
        microphone_uid: *const std::ffi::c_char,
    );
    fn voxi_capture_start(session: *mut NativeSession) -> i32;
    fn voxi_capture_stop(session: *mut NativeSession) -> i32;
    fn voxi_capture_destroy(session: *mut NativeSession);
    fn voxi_screen_capture_frame(
        scope_active_window: i32,
        max_dimension: u32,
        excluded_apps: *const std::ffi::c_char,
        out_rgba: *mut *mut u8,
        out_len: *mut usize,
        out_width: *mut u32,
        out_height: *mut u32,
        out_app_name: *mut *mut std::ffi::c_char,
        out_window_title: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_screen_free_frame(
        rgba: *mut u8,
        app_name: *mut std::ffi::c_char,
        window_title: *mut std::ffi::c_char,
    );
    fn voxi_screen_ocr_image(
        image_bytes: *const u8,
        image_len: usize,
        out_text: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_screen_free_text(text: *mut std::ffi::c_char);
    fn voxi_apple_intelligence_available() -> i32;
    fn voxi_apple_intelligence_generate(
        system_prompt: *const std::ffi::c_char,
        user_prompt: *const std::ffi::c_char,
        out_text: *mut *mut std::ffi::c_char,
        out_error: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_apple_intelligence_free(ptr: *mut std::ffi::c_char);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedRgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeScreenError {
    ExcludedApp,
    PermissionDenied,
    Unavailable(String),
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn capture_screen_frame(
    scope_active_window: bool,
    max_dimension: u32,
    excluded_apps: &[String],
) -> Result<CapturedRgbaFrame, NativeScreenError> {
    use std::ffi::{CStr, CString};

    let joined = excluded_apps.join("\n");
    let c_excluded = CString::new(joined)
        .map_err(|e| NativeScreenError::Unavailable(format!("invalid exclusion pattern: {e}")))?;

    let mut rgba_ptr: *mut u8 = std::ptr::null_mut();
    let mut len: usize = 0;
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut app_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut title_ptr: *mut std::ffi::c_char = std::ptr::null_mut();

    let rc = unsafe {
        voxi_screen_capture_frame(
            i32::from(scope_active_window),
            max_dimension,
            c_excluded.as_ptr(),
            &mut rgba_ptr,
            &mut len,
            &mut width,
            &mut height,
            &mut app_ptr,
            &mut title_ptr,
        )
    };

    let app_name = if app_ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(app_ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    };
    let window_title = if title_ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(title_ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    };

    if rc == 0 && !rgba_ptr.is_null() && len > 0 {
        let rgba = unsafe { std::slice::from_raw_parts(rgba_ptr, len) }.to_vec();
        unsafe { voxi_screen_free_frame(rgba_ptr, app_ptr, title_ptr) };
        Ok(CapturedRgbaFrame {
            width,
            height,
            rgba,
            app_name,
            window_title,
        })
    } else {
        unsafe { voxi_screen_free_frame(rgba_ptr, app_ptr, title_ptr) };
        match rc {
            2 => Err(NativeScreenError::ExcludedApp),
            -2 => Err(NativeScreenError::PermissionDenied),
            _ => Err(NativeScreenError::Unavailable(format!(
                "ScreenCaptureKit screenshot failed (code {rc})"
            ))),
        }
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn capture_screen_frame(
    _scope_active_window: bool,
    _max_dimension: u32,
    _excluded_apps: &[String],
) -> Result<CapturedRgbaFrame, NativeScreenError> {
    Err(NativeScreenError::Unavailable(
        "macOS ScreenCaptureKit screen capture is only available on Apple Silicon macOS".to_owned(),
    ))
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn recognize_text_jpeg(image_bytes: &[u8]) -> Result<String, String> {
    use std::ffi::CStr;

    if image_bytes.is_empty() {
        return Ok(String::new());
    }
    let mut out_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
    let rc =
        unsafe { voxi_screen_ocr_image(image_bytes.as_ptr(), image_bytes.len(), &mut out_ptr) };
    let text = if out_ptr.is_null() {
        String::new()
    } else {
        let s = unsafe { CStr::from_ptr(out_ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_screen_free_text(out_ptr) };
        s
    };
    if rc == 0 {
        Ok(text)
    } else {
        Err(format!("Apple Vision OCR failed with status {rc}"))
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn recognize_text_jpeg(_image_bytes: &[u8]) -> Result<String, String> {
    Err("Apple Vision OCR is only available on Apple Silicon macOS".to_owned())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn apple_intelligence_available() -> bool {
    unsafe { voxi_apple_intelligence_available() == 1 }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn apple_intelligence_available() -> bool {
    false
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn apple_intelligence_generate(
    system_prompt: &str,
    user_prompt: &str,
) -> Result<String, String> {
    use std::ffi::{CStr, CString};

    let c_sys = CString::new(system_prompt)
        .map_err(|e| format!("Invalid system prompt for Apple Intelligence: {e}"))?;
    let c_user = CString::new(user_prompt)
        .map_err(|e| format!("Invalid user prompt for Apple Intelligence: {e}"))?;
    let mut out_text: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut out_error: *mut std::ffi::c_char = std::ptr::null_mut();

    let rc = unsafe {
        voxi_apple_intelligence_generate(
            c_sys.as_ptr(),
            c_user.as_ptr(),
            &mut out_text,
            &mut out_error,
        )
    };

    let text = if out_text.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_text) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_apple_intelligence_free(out_text) };
        Some(s)
    };
    let err_msg = if out_error.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_error) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_apple_intelligence_free(out_error) };
        Some(s)
    };

    if rc == 0 {
        text.ok_or_else(|| "Apple Intelligence returned empty text".to_owned())
    } else {
        Err(err_msg.unwrap_or_else(|| format!("Apple Intelligence failed with status {rc}")))
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn apple_intelligence_generate(
    _system_prompt: &str,
    _user_prompt: &str,
) -> Result<String, String> {
    Err("Apple Intelligence is only available on Apple Silicon macOS 26+".to_owned())
}

#[doc(hidden)]
pub trait NativeCaptureBridge: Send {
    fn create(
        &mut self,
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut c_void;
    fn set_microphone(&mut self, _session: *mut c_void, _uid: Option<&str>) {}
    fn start(&mut self, session: *mut c_void) -> i32;
    fn stop(&mut self, session: *mut c_void) -> i32;
    fn destroy(&mut self, session: *mut c_void);
}

struct SystemNativeCaptureBridge;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl NativeCaptureBridge for SystemNativeCaptureBridge {
    fn create(
        &mut self,
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut c_void {
        unsafe { voxi_capture_create(context, event_callback, pcm_callback).cast() }
    }

    fn set_microphone(&mut self, session: *mut c_void, uid: Option<&str>) {
        if let Some(id) = uid.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(c_id) = std::ffi::CString::new(id) {
                unsafe { voxi_capture_set_microphone(session.cast(), c_id.as_ptr()) };
            }
        } else {
            unsafe { voxi_capture_set_microphone(session.cast(), std::ptr::null()) };
        }
    }

    fn start(&mut self, session: *mut c_void) -> i32 {
        unsafe { voxi_capture_start(session.cast()) }
    }

    fn stop(&mut self, session: *mut c_void) -> i32 {
        unsafe { voxi_capture_stop(session.cast()) }
    }

    fn destroy(&mut self, session: *mut c_void) {
        unsafe { voxi_capture_destroy(session.cast()) }
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
impl NativeCaptureBridge for SystemNativeCaptureBridge {
    fn create(
        &mut self,
        _context: *mut c_void,
        _event_callback: EventCallback,
        _pcm_callback: PcmCallback,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }

    fn start(&mut self, _session: *mut c_void) -> i32 {
        -1
    }

    fn stop(&mut self, _session: *mut c_void) -> i32 {
        0
    }

    fn destroy(&mut self, _session: *mut c_void) {}
}

struct CallbackState {
    sender: SyncSender<Handoff>,
    control: Arc<ControlMailbox>,
    system_overrun: Arc<AtomicU64>,
    microphone_overrun: Arc<AtomicU64>,
    dropped_system_frames: Arc<AtomicU64>,
    dropped_microphone_frames: Arc<AtomicU64>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
    worker_generations: Option<Arc<std::sync::Mutex<Vec<u64>>>>,
    worker: Option<JoinHandle<()>>,
}

enum Handoff {
    Pcm { frame: PcmFrame, generation: u64 },
    Shutdown,
}

#[derive(Clone, Copy)]
struct ControlEvent {
    kind: u32,
    role: u32,
    timestamp_ns: u64,
    detail: u32,
    channels: u32,
    generation: u64,
}

struct GenerationGate {
    active_generation: u64,
    delivered_boundary: Option<u64>,
    pending_microphone: BTreeMap<u64, VecDeque<PcmFrame>>,
    pending_frames: usize,
    failed_closed: bool,
    dropped_microphone_frames: Arc<AtomicU64>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
}

impl GenerationGate {
    fn new(
        dropped_microphone_frames: Arc<AtomicU64>,
        system_level: Arc<AtomicU32>,
        microphone_level: Arc<AtomicU32>,
    ) -> Self {
        Self {
            active_generation: 1,
            delivered_boundary: None,
            pending_microphone: BTreeMap::new(),
            pending_frames: 0,
            failed_closed: false,
            dropped_microphone_frames,
            system_level,
            microphone_level,
        }
    }

    fn push_pcm(&mut self, sink: &dyn CaptureSink, frame: PcmFrame, generation: u64) {
        if frame.role != TrackRole::Microphone {
            store_level(&self.system_level, rms_f32(&frame.samples));
            sink.push_pcm(frame);
        } else if self.failed_closed {
            self.count_dropped_microphone_frames(1);
        } else if generation < self.active_generation {
            // A late old callback must never cross a segment boundary: drop it.
        } else if generation == self.active_generation {
            store_level(&self.microphone_level, rms_f32(&frame.samples));
            sink.push_pcm(frame);
        } else {
            if self.pending_frames == BARRIER_FRAME_CAPACITY {
                self.latch_failed_closed(sink, 1);
                return;
            }
            self.pending_microphone
                .entry(generation)
                .or_default()
                .push_back(frame);
            self.pending_frames += 1;
        }
    }

    fn push_event(&mut self, sink: &dyn CaptureSink, event: ControlEvent) {
        let capture_event = event.into_capture_event();
        if let Some(event) = capture_event {
            sink.push_event(event);
        }
        if event.role == ROLE_MICROPHONE && !self.failed_closed {
            match event.kind {
                EVENT_DEVICE_CHANGED => {
                    if event.generation == self.active_generation + 1 {
                        self.delivered_boundary = Some(event.generation);
                    }
                }
                EVENT_GAP
                    if event.detail != 0 && self.delivered_boundary == Some(event.generation) =>
                {
                    self.active_generation = event.generation;
                    self.delivered_boundary = None;
                }
                _ => {}
            }
            self.release_ready(sink);
        }
    }

    fn release_ready(&mut self, sink: &dyn CaptureSink) {
        let ready: Vec<u64> = self
            .pending_microphone
            .keys()
            .copied()
            .take_while(|generation| *generation <= self.active_generation)
            .collect();
        for generation in ready {
            if let Some(mut frames) = self.pending_microphone.remove(&generation) {
                while let Some(frame) = frames.pop_front() {
                    self.pending_frames -= 1;
                    store_level(&self.microphone_level, rms_f32(&frame.samples));
                    sink.push_pcm(frame);
                }
            }
        }
    }

    fn fail_closed(&mut self, sink: &dyn CaptureSink) {
        self.latch_failed_closed(sink, 0);
    }

    fn latch_failed_closed(&mut self, sink: &dyn CaptureSink, rejected_frames: usize) {
        if self.failed_closed {
            self.count_dropped_microphone_frames(rejected_frames);
            return;
        }
        self.failed_closed = true;
        self.count_dropped_microphone_frames(self.pending_frames + rejected_frames);
        self.pending_microphone.clear();
        self.pending_frames = 0;
        sink.push_event(CaptureEvent::Fatal { code: 10 });
    }

    fn count_dropped_microphone_frames(&self, frames: usize) {
        self.dropped_microphone_frames
            .fetch_add(frames as u64, Ordering::Release);
    }
}

impl ControlEvent {
    fn slot_index(self) -> Option<usize> {
        let role_offset = match self.role {
            ROLE_SYSTEM => 0,
            ROLE_MICROPHONE => 1,
            _ => {
                return match self.kind {
                    EVENT_PERMISSION_DENIED => Some(0),
                    EVENT_FATAL => Some(1),
                    _ => None,
                }
            }
        };
        match self.kind {
            EVENT_PERMISSION_DENIED => Some(0),
            EVENT_FATAL => Some(1),
            EVENT_DEVICE_CHANGED => Some(2 + role_offset),
            EVENT_FORMAT_CHANGED => Some(4 + role_offset),
            EVENT_GAP => Some(6 + role_offset),
            EVENT_DEVICE_OBSERVED => Some(8 + role_offset),
            _ => None,
        }
    }

    fn track_role(self) -> Option<TrackRole> {
        match self.role {
            ROLE_SYSTEM => Some(TrackRole::System),
            ROLE_MICROPHONE => Some(TrackRole::Microphone),
            _ => None,
        }
    }

    fn into_capture_event(self) -> Option<CaptureEvent> {
        match self.kind {
            EVENT_PERMISSION_DENIED => Some(CaptureEvent::PermissionDenied),
            EVENT_DEVICE_OBSERVED => Some(CaptureEvent::DeviceObserved {
                role: self.track_role()?,
                endpoint_id: self.detail,
            }),
            EVENT_DEVICE_CHANGED => Some(CaptureEvent::DeviceChanged {
                role: self.track_role()?,
                endpoint_id: self.detail,
            }),
            EVENT_FORMAT_CHANGED => Some(CaptureEvent::FormatChanged {
                role: self.track_role()?,
                sample_rate: self.detail,
                channels: self.channels,
            }),
            EVENT_GAP => Some(CaptureEvent::Gap {
                role: self.track_role()?,
                timestamp_ns: TimestampNs(self.timestamp_ns),
            }),
            EVENT_FATAL => Some(CaptureEvent::Fatal { code: self.detail }),
            _ => None,
        }
    }
}

struct ControlSlot {
    kind: u32,
    role: u32,
    state: AtomicU64,
}

impl ControlSlot {
    fn new(kind: u32, role: u32) -> Self {
        Self {
            kind,
            role,
            state: AtomicU64::new(0),
        }
    }

    // Each slot has a fixed kind/role, so all event data needed by CaptureEvent fits in one
    // atomic word. The callback is wait-free: one swap keeps the latest repetition.
    fn replace(&self, event: ControlEvent) -> Option<bool> {
        let payload = match self.kind {
            EVENT_PERMISSION_DENIED => 0,
            EVENT_DEVICE_OBSERVED | EVENT_DEVICE_CHANGED => u64::from(event.detail),
            EVENT_FORMAT_CHANGED if event.channels < (1 << 31) => {
                u64::from(event.detail) | (u64::from(event.channels) << 32)
            }
            EVENT_GAP if event.timestamp_ns < CONTROL_SLOT_PENDING => event.timestamp_ns,
            EVENT_FATAL => u64::from(event.detail),
            _ => return None,
        };
        let previous = self
            .state
            .swap(CONTROL_SLOT_PENDING | payload, Ordering::AcqRel);
        Some(previous & CONTROL_SLOT_PENDING != 0)
    }

    fn take(&self) -> Option<ControlEvent> {
        let state = self.state.swap(0, Ordering::AcqRel);
        if state & CONTROL_SLOT_PENDING == 0 {
            return None;
        }
        let payload = state & !CONTROL_SLOT_PENDING;
        Some(ControlEvent {
            kind: self.kind,
            role: self.role,
            timestamp_ns: if self.kind == EVENT_GAP { payload } else { 0 },
            detail: if matches!(
                self.kind,
                EVENT_DEVICE_OBSERVED | EVENT_DEVICE_CHANGED | EVENT_FORMAT_CHANGED | EVENT_FATAL
            ) {
                payload as u32
            } else {
                0
            },
            channels: if self.kind == EVENT_FORMAT_CHANGED {
                (payload >> 32) as u32
            } else {
                0
            },
            generation: 0,
        })
    }
}

struct ControlMailbox {
    sender: SyncSender<ControlEvent>,
    barrier_sender: SyncSender<ControlEvent>,
    slots: [ControlSlot; CONTROL_SLOT_COUNT],
    coalesced_repetitions: AtomicU64,
    latest_loss: AtomicU64,
    dropped_events: AtomicU64,
    barrier_overflow: AtomicU64,
}

impl ControlMailbox {
    fn bounded(capacity: usize) -> (Arc<Self>, Receiver<ControlEvent>, Receiver<ControlEvent>) {
        let (sender, receiver) = sync_channel(capacity);
        // Boundaries have their own preallocated lane; diagnostics cannot consume this pair.
        let (barrier_sender, barrier_receiver) = sync_channel(CONTROL_QUEUE_CAPACITY);
        let mailbox = Arc::new(Self {
            sender,
            barrier_sender,
            slots: std::array::from_fn(|index| match index {
                0 => ControlSlot::new(EVENT_PERMISSION_DENIED, 0),
                1 => ControlSlot::new(EVENT_FATAL, 0),
                2 => ControlSlot::new(EVENT_DEVICE_CHANGED, ROLE_SYSTEM),
                3 => ControlSlot::new(EVENT_DEVICE_CHANGED, ROLE_MICROPHONE),
                4 => ControlSlot::new(EVENT_FORMAT_CHANGED, ROLE_SYSTEM),
                5 => ControlSlot::new(EVENT_FORMAT_CHANGED, ROLE_MICROPHONE),
                6 => ControlSlot::new(EVENT_GAP, ROLE_SYSTEM),
                7 => ControlSlot::new(EVENT_GAP, ROLE_MICROPHONE),
                8 => ControlSlot::new(EVENT_DEVICE_OBSERVED, ROLE_SYSTEM),
                9 => ControlSlot::new(EVENT_DEVICE_OBSERVED, ROLE_MICROPHONE),
                _ => unreachable!(),
            }),
            coalesced_repetitions: AtomicU64::new(0),
            latest_loss: AtomicU64::new(0),
            dropped_events: AtomicU64::new(0),
            barrier_overflow: AtomicU64::new(0),
        });
        (mailbox, receiver, barrier_receiver)
    }

    fn try_push(&self, event: ControlEvent) {
        // Route only true microphone generation-handoff barriers into the bounded barrier lane;
        // system output device changes and routine runtime gaps (detail == 0) belong on the
        // coalescing lane so they can never overflow barriers and fail-close microphone capture.
        let is_microphone_barrier = event.role == ROLE_MICROPHONE
            && event.generation > 1
            && (event.kind == EVENT_DEVICE_CHANGED
                || (event.kind == EVENT_GAP && event.detail != 0));
        if is_microphone_barrier {
            if self.barrier_sender.try_send(event).is_err() {
                self.dropped_events.fetch_add(1, Ordering::Release);
                self.barrier_overflow.store(1, Ordering::Release);
            }
            return;
        }
        match self.sender.try_send(event) {
            Ok(()) => {}
            Err(TrySendError::Full(event)) => {
                self.dropped_events.fetch_add(1, Ordering::Release);
                let Some(index) = event.slot_index() else {
                    return;
                };
                if self.slots[index].replace(event) == Some(true) {
                    let microphone_bit = u64::from(event.role == ROLE_MICROPHONE) << 63;
                    self.latest_loss.store(
                        microphone_bit | (event.timestamp_ns & !CONTROL_SLOT_PENDING),
                        Ordering::Relaxed,
                    );
                    self.coalesced_repetitions.fetch_add(1, Ordering::Release);
                }
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn take_coalesced(&self) -> impl Iterator<Item = ControlEvent> + '_ {
        self.slots.iter().filter_map(ControlSlot::take)
    }

    fn take_loss(&self) -> Option<(TrackRole, TimestampNs)> {
        if self.coalesced_repetitions.swap(0, Ordering::AcqRel) == 0 {
            return None;
        }
        let loss = self.latest_loss.load(Ordering::Acquire);
        let role = if loss & CONTROL_SLOT_PENDING != 0 {
            TrackRole::Microphone
        } else {
            TrackRole::System
        };
        Some((role, TimestampNs(loss & !CONTROL_SLOT_PENDING)))
    }

    fn barrier_failed(&self) -> bool {
        self.barrier_overflow.load(Ordering::Acquire) != 0
    }
}

impl CallbackState {
    fn new(sink: Arc<dyn CaptureSink>) -> Self {
        Self::with_capacities(sink, QUEUE_CAPACITY, CONTROL_QUEUE_CAPACITY, None)
    }

    fn with_capacities(
        sink: Arc<dyn CaptureSink>,
        data_capacity: usize,
        control_capacity: usize,
        worker_generations: Option<Arc<std::sync::Mutex<Vec<u64>>>>,
    ) -> Self {
        let (sender, receiver) = sync_channel(data_capacity);
        let (control, control_receiver, barrier_receiver) =
            ControlMailbox::bounded(control_capacity);
        let worker_sink = Arc::clone(&sink);
        let system_overrun = Arc::new(AtomicU64::new(0));
        let microphone_overrun = Arc::new(AtomicU64::new(0));
        let dropped_system_frames = Arc::new(AtomicU64::new(0));
        let dropped_microphone_frames = Arc::new(AtomicU64::new(0));
        let system_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        let microphone_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        let system_for_worker = Arc::clone(&system_overrun);
        let microphone_for_worker = Arc::clone(&microphone_overrun);
        let dropped_microphone_for_worker = Arc::clone(&dropped_microphone_frames);
        let system_level_for_worker = Arc::clone(&system_level);
        let microphone_level_for_worker = Arc::clone(&microphone_level);
        let control_for_worker = Arc::clone(&control);
        let generations_for_worker = worker_generations.clone();
        let worker = std::thread::spawn(move || {
            let mut gate = GenerationGate::new(
                dropped_microphone_for_worker,
                system_level_for_worker,
                microphone_level_for_worker,
            );
            loop {
                drain_controls(
                    &*worker_sink,
                    &control_receiver,
                    &barrier_receiver,
                    &control_for_worker,
                    &mut gate,
                );
                let item = match receiver.recv_timeout(Duration::from_millis(5)) {
                    Ok(item) => item,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                match item {
                    Handoff::Pcm { frame, generation } => {
                        // Private test trace: the sink API intentionally stays generation-free.
                        if let Some(generations) = &generations_for_worker {
                            generations.lock().unwrap().push(generation);
                        }
                        gate.push_pcm(&*worker_sink, frame, generation)
                    }
                    Handoff::Shutdown => {
                        drain_controls(
                            &*worker_sink,
                            &control_receiver,
                            &barrier_receiver,
                            &control_for_worker,
                            &mut gate,
                        );
                        break;
                    }
                }
                for (role, timestamp) in [
                    (
                        TrackRole::System,
                        system_for_worker.swap(0, Ordering::AcqRel),
                    ),
                    (
                        TrackRole::Microphone,
                        microphone_for_worker.swap(0, Ordering::AcqRel),
                    ),
                ] {
                    if timestamp != 0 {
                        worker_sink.push_event(CaptureEvent::Overrun {
                            role,
                            timestamp_ns: TimestampNs(timestamp),
                        });
                    }
                }
            }
        });
        Self {
            sender,
            control,
            system_overrun,
            microphone_overrun,
            dropped_system_frames,
            dropped_microphone_frames,
            system_level,
            microphone_level,
            worker_generations,
            worker: Some(worker),
        }
    }

    fn shutdown(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.sender.send(Handoff::Shutdown);
            let _ = worker.join();
        }
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: self.dropped_system_frames.load(Ordering::Acquire),
            dropped_microphone_frames: self.dropped_microphone_frames.load(Ordering::Acquire),
            dropped_control_events: self.control.dropped_events.load(Ordering::Acquire),
        }
    }
}

fn drain_controls(
    sink: &dyn CaptureSink,
    receiver: &Receiver<ControlEvent>,
    barrier_receiver: &Receiver<ControlEvent>,
    mailbox: &ControlMailbox,
    gate: &mut GenerationGate,
) {
    if mailbox.barrier_failed() {
        gate.fail_closed(sink);
    }
    while let Ok(event) = receiver.try_recv() {
        gate.push_event(sink, event);
    }
    for event in mailbox.take_coalesced() {
        gate.push_event(sink, event);
    }
    while let Ok(event) = barrier_receiver.try_recv() {
        gate.push_event(sink, event);
    }
    if let Some((role, timestamp_ns)) = mailbox.take_loss() {
        sink.push_event(CaptureEvent::Overrun { role, timestamp_ns });
    }
}

impl Drop for CallbackState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct Lifecycle {
    started: bool,
}
impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}
impl Lifecycle {
    pub fn new() -> Self {
        Self { started: false }
    }
    pub fn begin_start(&mut self) -> Result<(), CaptureError> {
        if self.started {
            Err(CaptureError::InvalidLifecycle)
        } else {
            self.started = true;
            Ok(())
        }
    }
    pub fn finish_stop(&mut self) {
        self.started = false;
    }
}

pub fn invoke_pcm_callback(
    sink: &dyn CaptureSink,
    role: TrackRole,
    samples: &[f32],
    timestamp_ns: u64,
) {
    // to_vec is deliberate: ScreenCaptureKit's sample memory expires at callback return.
    sink.push_pcm(PcmFrame {
        role,
        samples: samples.to_vec(),
        timestamp_ns: TimestampNs(timestamp_ns),
    });
}

unsafe extern "C" fn pcm_callback(
    context: *mut c_void,
    role: u32,
    samples: *const f32,
    count: u32,
    timestamp_ns: u64,
    generation: u64,
) {
    if context.is_null() || samples.is_null() {
        return;
    }
    let state = &*(context as *const CallbackState);
    let role = match role {
        ROLE_SYSTEM => TrackRole::System,
        ROLE_MICROPHONE => TrackRole::Microphone,
        _ => return,
    };
    let frame = PcmFrame {
        role,
        samples: std::slice::from_raw_parts(samples, count as usize).to_vec(),
        timestamp_ns: TimestampNs(timestamp_ns),
    };
    match state.sender.try_send(Handoff::Pcm { frame, generation }) {
        Ok(()) => {}
        Err(TrySendError::Full(frame)) => {
            // No locks and no user code on the ScreenCaptureKit callback thread.
            let timestamp = match frame {
                Handoff::Pcm { frame, .. } => frame.timestamp_ns.0,
                Handoff::Shutdown => 0,
            };
            let target = if role == TrackRole::System {
                &state.system_overrun
            } else {
                &state.microphone_overrun
            };
            target.fetch_max(timestamp, Ordering::Release);
            let dropped = if role == TrackRole::System {
                &state.dropped_system_frames
            } else {
                &state.dropped_microphone_frames
            };
            dropped.fetch_add(1, Ordering::Release);
        }
        Err(TrySendError::Disconnected(_)) => {}
    }
}

unsafe extern "C" fn event_callback(
    context: *mut c_void,
    kind: u32,
    role: u32,
    timestamp_ns: u64,
    detail: u32,
    channels: u32,
    generation: u64,
) {
    if context.is_null() {
        return;
    }
    let state = &*(context as *const CallbackState);
    state.control.try_push(ControlEvent {
        kind,
        role,
        timestamp_ns,
        detail,
        channels,
        generation,
    });
}

pub struct MacOsCaptureAdapter {
    native: *mut c_void,
    state: Option<NonNull<CallbackState>>,
    native_bridge: Box<dyn NativeCaptureBridge>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
    metrics: CaptureMetrics,
    lifecycle: Lifecycle,
    preferred_microphone: Option<String>,
}

unsafe impl Send for MacOsCaptureAdapter {}

impl Default for MacOsCaptureAdapter {
    fn default() -> Self {
        Self {
            native: std::ptr::null_mut(),
            state: None,
            native_bridge: Box::new(SystemNativeCaptureBridge),
            system_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            microphone_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            metrics: CaptureMetrics::default(),
            lifecycle: Lifecycle::new(),
            preferred_microphone: None,
        }
    }
}

impl Drop for MacOsCaptureAdapter {
    fn drop(&mut self) {
        if self.native.is_null() {
            if let Some(state_ptr) = self.state.take() {
                // SAFETY: `native` is null, so no native callbacks can reference `state_ptr`.
                let mut state = unsafe { Box::from_raw(state_ptr.as_ptr()) };
                state.shutdown();
            }
            return;
        }
        if self.native_bridge.stop(self.native) == 0 {
            self.native_bridge.destroy(self.native);
            self.native = std::ptr::null_mut();
            if let Some(state_ptr) = self.state.take() {
                // SAFETY: `stop()` returned 0 and `destroy()` completed, so callbacks are quiescent.
                let mut state = unsafe { Box::from_raw(state_ptr.as_ptr()) };
                state.shutdown();
            }
        } else {
            // Native callbacks can still reach CallbackState, so intentionally leave the
            // raw allocation un-reclaimed rather than materializing a Box or freeing it.
            self.state = None;
        }
    }
}

impl MacOsCaptureAdapter {
    #[doc(hidden)]
    pub fn with_bridge(native_bridge: Box<dyn NativeCaptureBridge>) -> Self {
        Self {
            native: std::ptr::null_mut(),
            state: None,
            native_bridge,
            system_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            microphone_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            metrics: CaptureMetrics::default(),
            lifecycle: Lifecycle::new(),
            preferred_microphone: None,
        }
    }

    #[doc(hidden)]
    pub fn invoke_test_pcm(&self, role: u32, samples: &[f32], timestamp_ns: u64) {
        let Some(state_ptr) = self.state else {
            return;
        };
        unsafe {
            pcm_callback(
                state_ptr.as_ptr().cast(),
                role,
                samples.as_ptr(),
                samples.len() as u32,
                timestamp_ns,
                1,
            );
        }
    }
}

#[doc(hidden)]
pub struct CallbackTestState {
    state: CallbackState,
    sink: Arc<TestRecordingSink>,
}

#[derive(Default)]
struct TestRecordingSink {
    order: std::sync::Mutex<Vec<String>>,
    observed: std::sync::Mutex<Option<u32>>,
    fatal_count: AtomicU64,
    blocking_enabled: std::sync::atomic::AtomicBool,
    blocked: std::sync::atomic::AtomicBool,
    gate: (std::sync::Mutex<bool>, std::sync::Condvar),
}

impl CaptureSink for TestRecordingSink {
    fn push_pcm(&self, frame: PcmFrame) {
        if self.blocking_enabled.load(Ordering::Acquire) {
            let mut released = self.gate.0.lock().unwrap();
            if !self.blocked.swap(true, Ordering::AcqRel) {
                self.gate.1.notify_all();
                while !*released {
                    released = self.gate.1.wait(released).unwrap();
                }
            }
        }
        if frame.role == TrackRole::Microphone {
            self.order.lock().unwrap().push(format!(
                "pcm:{}",
                frame.samples.first().copied().unwrap_or_default() as u64
            ));
        }
    }
    fn push_event(&self, event: CaptureEvent) {
        match event {
            CaptureEvent::DeviceChanged { .. } => {
                self.order.lock().unwrap().push("device_changed:2".into())
            }
            CaptureEvent::Gap { .. } => self.order.lock().unwrap().push("gap:2".into()),
            CaptureEvent::DeviceObserved { endpoint_id, .. } => {
                *self.observed.lock().unwrap() = Some(endpoint_id)
            }
            CaptureEvent::Fatal { .. } => {
                self.fatal_count.fetch_add(1, Ordering::AcqRel);
            }
            _ => {}
        }
    }
}

pub fn test_callback_state(data_capacity: usize, control_capacity: usize) -> CallbackTestState {
    let sink = Arc::new(TestRecordingSink::default());
    let worker_generations = Arc::new(std::sync::Mutex::new(Vec::new()));
    CallbackTestState {
        state: CallbackState::with_capacities(
            sink.clone(),
            data_capacity,
            control_capacity,
            Some(worker_generations),
        ),
        sink,
    }
}

pub fn blocked_test_callback_state(
    data_capacity: usize,
    control_capacity: usize,
) -> CallbackTestState {
    let state = test_callback_state(data_capacity, control_capacity);
    state.sink.blocking_enabled.store(true, Ordering::Release);
    state.enqueue_test_pcm(ROLE_SYSTEM, &[0.0], 1, 1);
    let mut released = state.sink.gate.0.lock().unwrap();
    while !state.sink.blocked.load(Ordering::Acquire) {
        released = state.sink.gate.1.wait(released).unwrap();
    }
    drop(released);
    state
}

impl CallbackTestState {
    pub fn enqueue_test_pcm(&self, role: u32, samples: &[f32], timestamp_ns: u64, generation: u64) {
        let frame = PcmFrame {
            role: if role == ROLE_SYSTEM {
                TrackRole::System
            } else {
                TrackRole::Microphone
            },
            samples: samples.to_vec(),
            timestamp_ns: TimestampNs(timestamp_ns),
        };
        let _ = self
            .state
            .sender
            .try_send(Handoff::Pcm { frame, generation });
    }
    pub fn enqueue_test_event(
        &self,
        kind: u32,
        role: u32,
        timestamp_ns: u64,
        detail: u32,
        channels: u32,
        generation: u64,
    ) {
        self.state.control.try_push(ControlEvent {
            kind,
            role,
            timestamp_ns,
            detail,
            channels,
            generation,
        });
    }
    pub fn shutdown(&mut self) {
        self.state.shutdown();
    }
    pub fn release_and_shutdown(&mut self) {
        *self.sink.gate.0.lock().unwrap() = true;
        self.sink.gate.1.notify_all();
        self.state.shutdown();
    }
    pub fn recorded_order(&self) -> Vec<String> {
        self.sink.order.lock().unwrap().clone()
    }
    pub fn latest_observed_endpoint(&self) -> Option<u32> {
        *self.sink.observed.lock().unwrap()
    }
    pub fn metrics(&self) -> CaptureMetrics {
        self.state.metrics()
    }
    pub fn worker_generations(&self) -> Vec<u64> {
        self.state
            .worker_generations
            .as_ref()
            .expect("test callback state generation trace")
            .lock()
            .unwrap()
            .clone()
    }
    pub fn fatal_count(&self) -> u64 {
        self.sink.fatal_count.load(Ordering::Acquire)
    }
}

#[async_trait]
impl CaptureAdapter for MacOsCaptureAdapter {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        self.preferred_microphone = config.microphone_device_id;
        Ok(PreparedCapture)
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        self.lifecycle.begin_start()?;
        self.metrics = CaptureMetrics::default();
        let state = CallbackState::new(Arc::clone(&sink));
        let system_level = Arc::clone(&state.system_level);
        let microphone_level = Arc::clone(&state.microphone_level);
        // Convert to a raw pointer BEFORE exposing the context pointer to native threads so
        // moving `NonNull<CallbackState>` into `self.state` never asserts LLVM `noalias`/Unique.
        let state_ptr =
            NonNull::new(Box::into_raw(Box::new(state))).expect("Box::into_raw returned null");
        let native = self.native_bridge.create(
            state_ptr.as_ptr().cast::<c_void>(),
            event_callback,
            pcm_callback,
        );
        if native.is_null() {
            // SAFETY: native session creation failed, so no native threads hold `state_ptr`.
            let mut state = unsafe { Box::from_raw(state_ptr.as_ptr()) };
            state.shutdown();
            self.lifecycle.finish_stop();
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            return Err(CaptureError::UnsupportedPlatform);
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            return Err(CaptureError::NativeFailure(1));
        }
        self.system_level = system_level;
        self.microphone_level = microphone_level;
        self.native_bridge
            .set_microphone(native, self.preferred_microphone.as_deref());
        let start_status = self.native_bridge.start(native);
        if start_status != 0 {
            let start_error = CaptureError::NativeFailure(start_status.unsigned_abs());
            let stop_status = self.native_bridge.stop(native);
            if stop_status == 0 {
                self.native_bridge.destroy(native);
                // SAFETY: `stop()` returned 0 and `destroy()` completed, so callbacks are quiescent.
                let mut state = unsafe { Box::from_raw(state_ptr.as_ptr()) };
                state.shutdown();
                self.metrics = state.metrics();
                self.lifecycle.finish_stop();
            } else {
                // Native callbacks can still reach this state. Retain both allocations under
                // the callback ownership rule and preserve the original start failure as sink
                // evidence while reporting the failed quiescence acknowledgement.
                sink.push_event(CaptureEvent::Fatal {
                    code: start_status.unsigned_abs(),
                });
                self.native = native;
                self.state = Some(state_ptr);
                return Err(CaptureError::NativeFailure(stop_status.unsigned_abs()));
            }
            return Err(start_error);
        }
        self.native = native;
        self.state = Some(state_ptr);
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        if !self.native.is_null() {
            let status = self.native_bridge.stop(self.native);
            if status != 0 {
                return Err(CaptureError::NativeFailure(status.unsigned_abs()));
            }
            self.native_bridge.destroy(self.native);
        }
        self.native = std::ptr::null_mut();
        if let Some(state_ptr) = self.state.take() {
            // SAFETY: `stop()` returned 0 and `destroy()` completed, so callbacks are quiescent.
            let mut state = unsafe { Box::from_raw(state_ptr.as_ptr()) };
            state.shutdown();
            self.metrics = state.metrics();
        }
        self.lifecycle.finish_stop();
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels {
            system_rms: load_level(&self.system_level),
            microphone_rms: load_level(&self.microphone_level),
        }
    }

    fn metrics(&self) -> CaptureMetrics {
        self.state.map_or(self.metrics, |state_ptr| {
            // SAFETY: `state_ptr` remains valid until `stop() == 0` and `destroy()`,
            // and `CallbackState::metrics` only reads atomics through a shared reference.
            unsafe { state_ptr.as_ref() }.metrics()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    };

    use super::*;

    #[derive(Default)]
    struct SaturatedSink {
        blocked: AtomicBool,
        gate: (Mutex<bool>, Condvar),
        events: Mutex<Vec<CaptureEvent>>,
    }

    impl SaturatedSink {
        fn wait_until_worker_is_blocked(&self) {
            let (lock, ready) = &self.gate;
            let mut released = lock.lock().expect("gate lock");
            while !self.blocked.load(Ordering::Acquire) {
                released = ready.wait(released).expect("gate wait");
            }
        }

        fn release_worker(&self) {
            let (lock, ready) = &self.gate;
            *lock.lock().expect("gate lock") = true;
            ready.notify_all();
        }

        fn events(&self) -> Vec<CaptureEvent> {
            self.events.lock().expect("event lock").clone()
        }
    }

    impl CaptureSink for SaturatedSink {
        fn push_pcm(&self, _frame: PcmFrame) {
            let (lock, ready) = &self.gate;
            let mut released = lock.lock().expect("gate lock");
            if !self.blocked.swap(true, Ordering::AcqRel) {
                ready.notify_all();
                while !*released {
                    released = ready.wait(released).expect("gate wait");
                }
            }
        }

        fn push_event(&self, event: CaptureEvent) {
            self.events.lock().expect("event lock").push(event);
        }
    }

    #[test]
    fn production_callback_state_has_no_worker_generation_trace() {
        let sink = Arc::new(SaturatedSink::default());
        let mut state = CallbackState::new(sink);

        assert!(state.worker_generations.is_none());

        state.shutdown();
    }

    #[test]
    fn production_event_callback_preserves_latest_controls_when_data_queue_is_full() {
        let sink = Arc::new(SaturatedSink::default());
        let mut state = Box::new(CallbackState::with_capacities(
            sink.clone(),
            QUEUE_CAPACITY,
            1,
            None,
        ));
        let context = (&mut *state) as *mut CallbackState as *mut c_void;
        let sample = 0.5_f32;

        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 1, 1) };
        sink.wait_until_worker_is_blocked();
        for timestamp in 2..=(QUEUE_CAPACITY as u64 + 16) {
            unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, timestamp, 1) };
        }

        unsafe {
            event_callback(context, EVENT_PERMISSION_DENIED, 0, 10, 1, 0, 1);
            event_callback(context, EVENT_DEVICE_CHANGED, ROLE_MICROPHONE, 20, 2, 0, 2);
            event_callback(context, EVENT_FORMAT_CHANGED, ROLE_SYSTEM, 30, 44_100, 1, 1);
            event_callback(context, EVENT_FORMAT_CHANGED, ROLE_SYSTEM, 31, 48_000, 2, 1);
            event_callback(context, EVENT_GAP, ROLE_MICROPHONE, 40, 4, 0, 2);
            event_callback(context, EVENT_FATAL, 0, 50, 7, 0, 1);
            event_callback(context, EVENT_FATAL, 0, 51, 9, 0, 1);
        }

        sink.release_worker();
        state.shutdown();
        let events = sink.events();

        assert!(events.contains(&CaptureEvent::PermissionDenied));
        assert!(events.contains(&CaptureEvent::DeviceChanged {
            role: TrackRole::Microphone,
            endpoint_id: 2,
        }));
        assert!(events.contains(&CaptureEvent::FormatChanged {
            role: TrackRole::System,
            sample_rate: 48_000,
            channels: 2,
        }));
        assert!(events.contains(&CaptureEvent::Gap {
            role: TrackRole::Microphone,
            timestamp_ns: TimestampNs(40),
        }));
        assert!(events.contains(&CaptureEvent::Fatal { code: 9 }));
        assert!(!events.contains(&CaptureEvent::Fatal { code: 7 }));
        assert!(events.contains(&CaptureEvent::Overrun {
            role: TrackRole::System,
            timestamp_ns: TimestampNs(51),
        }));
    }

    #[test]
    fn saturated_pcm_queue_counts_every_rejected_frame() {
        let sink = Arc::new(SaturatedSink::default());
        let mut state = Box::new(CallbackState::with_capacities(sink.clone(), 1, 1, None));
        let context = (&mut *state) as *mut CallbackState as *mut c_void;
        let sample = 0.5_f32;

        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 0, 1) };
        sink.wait_until_worker_is_blocked();
        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 1, 1) };
        for timestamp in 2..=4 {
            unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, timestamp, 1) };
        }

        sink.release_worker();
        state.shutdown();
        assert_eq!(state.metrics().dropped_system_frames, 3);
    }

    #[test]
    fn saturated_control_queue_counts_every_rejected_event() {
        let sink = Arc::new(SaturatedSink::default());
        let mut state = CallbackState::with_capacities(sink.clone(), 1, 0, None);
        let context = (&mut state) as *mut CallbackState as *mut c_void;
        let sample = 0.5_f32;

        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 0, 1) };
        sink.wait_until_worker_is_blocked();

        for timestamp in 1..=3 {
            unsafe {
                event_callback(
                    context,
                    EVENT_DEVICE_OBSERVED,
                    ROLE_MICROPHONE,
                    timestamp,
                    91,
                    0,
                    1,
                )
            };
        }

        sink.release_worker();
        state.shutdown();
        assert_eq!(state.metrics().dropped_control_events, 3);
    }

    #[test]
    fn observation_and_boundary_keep_endpoint_id() {
        let events = [
            ControlEvent {
                kind: EVENT_DEVICE_OBSERVED,
                role: ROLE_MICROPHONE,
                timestamp_ns: 0,
                detail: 91,
                channels: 0,
                generation: 1,
            },
            ControlEvent {
                kind: EVENT_DEVICE_CHANGED,
                role: ROLE_MICROPHONE,
                timestamp_ns: 5,
                detail: 91,
                channels: 0,
                generation: 1,
            },
        ]
        .map(|event| event.into_capture_event().expect("valid device event"));

        assert_eq!(
            events[0],
            CaptureEvent::DeviceObserved {
                role: TrackRole::Microphone,
                endpoint_id: 91,
            }
        );
        assert_eq!(
            events[1],
            CaptureEvent::DeviceChanged {
                role: TrackRole::Microphone,
                endpoint_id: 91,
            }
        );
    }
}

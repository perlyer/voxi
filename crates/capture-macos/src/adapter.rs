use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{sync_channel, SyncSender, TrySendError},
        Arc,
    },
    thread::JoinHandle,
    time::Duration,
};

use async_trait::async_trait;
use voxi_capture_api::{
    load_level, CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureLevels,
    CaptureMetrics, CaptureSink, PcmFrame, PreparedCapture, LEVEL_NONE_BITS,
};
use voxi_domain::{TimestampNs, TrackRole};

use crate::{
    control::{
        drain_controls, ControlEvent, ControlMailbox, GenerationGate, Handoff,
        CONTROL_QUEUE_CAPACITY, QUEUE_CAPACITY, ROLE_MICROPHONE, ROLE_SYSTEM,
    },
    ffi::{NativeCaptureBridge, SystemNativeCaptureBridge},
};

pub(crate) struct CallbackState {
    pub(crate) sender: SyncSender<Handoff>,
    pub(crate) control: Arc<ControlMailbox>,
    pub(crate) system_overrun: Arc<AtomicU64>,
    pub(crate) microphone_overrun: Arc<AtomicU64>,
    pub(crate) dropped_system_frames: Arc<AtomicU64>,
    pub(crate) dropped_microphone_frames: Arc<AtomicU64>,
    pub(crate) system_level: Arc<AtomicU32>,
    pub(crate) microphone_level: Arc<AtomicU32>,
    pub(crate) worker_generations: Option<Arc<std::sync::Mutex<Vec<u64>>>>,
    pub(crate) worker: Option<JoinHandle<()>>,
}

impl CallbackState {
    pub(crate) fn new(sink: Arc<dyn CaptureSink>) -> Self {
        Self::with_capacities(sink, QUEUE_CAPACITY, CONTROL_QUEUE_CAPACITY, None)
    }

    pub(crate) fn with_capacities(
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

    pub(crate) fn shutdown(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.sender.send(Handoff::Shutdown);
            let _ = worker.join();
        }
    }

    pub(crate) fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: self.dropped_system_frames.load(Ordering::Acquire),
            dropped_microphone_frames: self.dropped_microphone_frames.load(Ordering::Acquire),
            dropped_control_events: self.control.dropped_events.load(Ordering::Acquire),
        }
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

pub(crate) unsafe extern "C" fn pcm_callback(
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

pub(crate) unsafe extern "C" fn event_callback(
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
    pub(crate) system_level: Arc<AtomicU32>,
    pub(crate) microphone_level: Arc<AtomicU32>,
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

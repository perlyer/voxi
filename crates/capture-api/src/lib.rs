use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use voxi_domain::{TimestampNs, TrackRole};

/// Bit pattern used to represent "no level reported yet" (`None`) without colliding with `0.0`.
pub const LEVEL_NONE_BITS: u32 = u32::MAX;

/// Default bounded wait before detaching blocked capture worker threads during stop/drop.
pub const DEFAULT_THREAD_JOIN_TIMEOUT: Duration = Duration::from_millis(1500);

/// Joins worker threads within `timeout`, detaching any still-blocked thread onto a reaper
/// so `stop()` / `Drop` never hangs indefinitely on a stalled audio backend.
pub fn join_threads_bounded(threads: Vec<JoinHandle<()>>, timeout: Duration) {
    let started = Instant::now();
    for handle in threads {
        while !handle.is_finished() && started.elapsed() < timeout {
            thread::sleep(Duration::from_millis(20));
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            let _ = thread::Builder::new()
                .name("voxi-capture-reaper".to_owned())
                .spawn(move || {
                    let _ = handle.join();
                });
        }
    }
}

/// Computes RMS over finite samples only (ignoring NaN/Inf).
pub fn rms_f32(samples: &[f32]) -> Option<f32> {
    let mut count = 0usize;
    let mut sum_sq = 0.0_f64;
    for &s in samples {
        if s.is_finite() {
            sum_sq += f64::from(s) * f64::from(s);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some((sum_sq / count as f64).sqrt() as f32)
}

pub fn store_level(slot: &AtomicU32, rms: Option<f32>) {
    match rms {
        Some(value) if value.is_finite() => slot.store(value.to_bits(), Ordering::Release),
        _ => slot.store(LEVEL_NONE_BITS, Ordering::Release),
    }
}

pub fn load_level(slot: &AtomicU32) -> Option<f32> {
    let bits = slot.load(Ordering::Acquire);
    if bits == LEVEL_NONE_BITS {
        None
    } else {
        Some(f32::from_bits(bits))
    }
}

pub fn monotonic_ns(start: Instant) -> TimestampNs {
    TimestampNs(start.elapsed().as_nanos().min(u64::MAX as u128) as u64)
}

/// Per-session atomic lifecycle and level handles isolated across capture restarts.
///
/// Rotating creates fresh `Arc`s so detached threads from a timed-out `stop()`
/// cannot observe `running == true` again or mutate the next session's levels.
pub struct SessionHandles {
    running: Arc<AtomicBool>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
}

impl Default for SessionHandles {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            system_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            microphone_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
        }
    }
}

impl SessionHandles {
    pub fn rotate(&mut self) -> (Arc<AtomicBool>, Arc<AtomicU32>, Arc<AtomicU32>) {
        let running = Arc::new(AtomicBool::new(true));
        let system_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        let microphone_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        self.running = Arc::clone(&running);
        self.system_level = Arc::clone(&system_level);
        self.microphone_level = Arc::clone(&microphone_level);
        (running, system_level, microphone_level)
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::Release);
    }

    pub fn stop_and_join(&self, threads: &mut Vec<JoinHandle<()>>) {
        self.stop();
        let handles = std::mem::take(threads);
        if !handles.is_empty() {
            join_threads_bounded(handles, DEFAULT_THREAD_JOIN_TIMEOUT);
        }
    }

    pub fn levels(&self) -> CaptureLevels {
        CaptureLevels {
            system_rms: load_level(&self.system_level),
            microphone_rms: load_level(&self.microphone_level),
        }
    }
}

/// Trims an optional microphone device identifier, treating empty/whitespace values as `None`.
pub fn normalize_device_id(device_id: Option<String>) -> Option<String> {
    device_id
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureConfig {
    pub system_sample_rate: u32,
    pub excludes_current_process_audio: bool,
    pub microphone_device_id: Option<String>,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            system_sample_rate: 48_000,
            excludes_current_process_audio: true,
            microphone_device_id: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedCapture;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureLevels {
    pub system_rms: Option<f32>,
    pub microphone_rms: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CaptureMetrics {
    pub dropped_system_frames: u64,
    pub dropped_microphone_frames: u64,
    pub dropped_control_events: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CaptureEvent {
    PermissionDenied,
    DeviceObserved {
        role: TrackRole,
        endpoint_id: u32,
    },
    DeviceChanged {
        role: TrackRole,
        endpoint_id: u32,
    },
    FormatChanged {
        role: TrackRole,
        sample_rate: u32,
        channels: u32,
    },
    Gap {
        role: TrackRole,
        timestamp_ns: TimestampNs,
    },
    Overrun {
        role: TrackRole,
        timestamp_ns: TimestampNs,
    },
    Fatal {
        code: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PcmFrame {
    pub role: TrackRole,
    pub samples: Vec<f32>,
    pub timestamp_ns: TimestampNs,
}

pub trait CaptureSink: Send + Sync {
    fn push_pcm(&self, frame: PcmFrame);
    fn push_event(&self, _event: CaptureEvent) {}
}

#[derive(Debug)]
pub enum CaptureError {
    UnsupportedPlatform,
    InvalidLifecycle,
    NativeFailure(u32),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedPlatform => {
                f.write_str("audio capture is not supported on this platform")
            }
            Self::InvalidLifecycle => f.write_str("invalid capture lifecycle transition"),
            Self::NativeFailure(code) => write!(f, "native capture failure: {code}"),
        }
    }
}

impl std::error::Error for CaptureError {}

#[async_trait]
pub trait CaptureAdapter: Send {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError>;
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError>;
    async fn stop(&mut self) -> Result<(), CaptureError>;
    fn levels(&self) -> CaptureLevels;
    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics::default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex,
    };

    use super::*;

    #[test]
    fn join_threads_bounded_joins_prompt_workers() {
        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let handle = thread::spawn(move || {
            flag.store(true, Ordering::Release);
        });
        join_threads_bounded(vec![handle], Duration::from_millis(500));
        assert!(finished.load(Ordering::Acquire));
    }

    #[test]
    fn join_threads_bounded_detaches_stalled_workers_without_hanging() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let gate_for_worker = Arc::clone(&gate);
        let handle = thread::spawn(move || {
            let (lock, cvar) = &*gate_for_worker;
            let mut released = lock.lock().expect("gate lock");
            while !*released {
                released = cvar.wait(released).expect("gate wait");
            }
        });

        let start = Instant::now();
        join_threads_bounded(vec![handle], Duration::from_millis(60));
        assert!(start.elapsed() < Duration::from_millis(500));

        // Release the background thread so it exits cleanly before process teardown.
        let (lock, cvar) = &*gate;
        *lock.lock().expect("gate lock") = true;
        cvar.notify_all();
    }
}

use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::Instant,
};

use async_trait::async_trait;
use voxi_domain::{TimestampNs, TrackRole};

/// Bit pattern used to represent "no level reported yet" (`None`) without colliding with `0.0`.
pub const LEVEL_NONE_BITS: u32 = u32::MAX;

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

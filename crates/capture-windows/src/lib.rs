use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};
#[cfg(windows)]
use std::thread::JoinHandle;

use async_trait::async_trait;
use voxi_capture_api::{
    load_level, CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureMetrics,
    CaptureSink, PreparedCapture, LEVEL_NONE_BITS,
};
pub use voxi_capture_api::{rms_f32, store_level};

/// Shared pure-Rust helpers for Windows WASAPI PCM conversion and RMS metering.
pub fn bytes_le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

pub fn remap_channels(samples: &[f32], src_channels: usize, dst_channels: usize) -> Vec<f32> {
    if src_channels == 0 || dst_channels == 0 || samples.is_empty() {
        return Vec::new();
    }
    if src_channels == dst_channels {
        return samples.to_vec();
    }
    let frames = samples.len() / src_channels;
    let mut out = Vec::with_capacity(frames * dst_channels);
    for frame in samples.chunks_exact(src_channels) {
        match (src_channels, dst_channels) {
            (_, 1) => {
                let sum: f32 = frame.iter().copied().sum();
                out.push(sum / src_channels as f32);
            }
            (1, _) => {
                let v = frame[0];
                for _ in 0..dst_channels {
                    out.push(v);
                }
            }
            _ => {
                for ch in 0..dst_channels {
                    out.push(frame[ch % src_channels]);
                }
            }
        }
    }
    out
}

pub struct WindowsCaptureAdapter {
    running: Arc<AtomicBool>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
    #[cfg(windows)]
    microphone_device_id: Option<String>,
    #[cfg(windows)]
    threads: Vec<JoinHandle<()>>,
    started: bool,
}

impl Default for WindowsCaptureAdapter {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            system_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            microphone_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            #[cfg(windows)]
            microphone_device_id: None,
            #[cfg(windows)]
            threads: Vec::new(),
            started: false,
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        collections::VecDeque,
        sync::{
            atomic::{AtomicBool, AtomicU32, Ordering},
            Arc,
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };

    use voxi_capture_api::{monotonic_ns, CaptureError, CaptureEvent, CaptureSink, PcmFrame};
    use voxi_domain::TrackRole;
    use wasapi::{
        get_default_device, get_default_device_for_role, initialize_mta, DeviceCollection,
        Direction, Role, SampleType, ShareMode, WasapiError, WaveFormat,
    };

    use super::{bytes_le_to_f32, rms_f32, store_level};

    const TARGET_SAMPLE_RATE: usize = 48_000;
    const SILENCE_STEP_MS: u64 = 40;

    pub fn spawn_capture_threads(
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        mic_level: Arc<AtomicU32>,
        sys_level: Arc<AtomicU32>,
        mic_device_id: Option<String>,
    ) -> Result<Vec<JoinHandle<()>>, CaptureError> {
        let start = Instant::now();
        let mic_thread = {
            let sink = Arc::clone(&sink);
            let running = Arc::clone(&running);
            thread::Builder::new()
                .name("voxi-wasapi-mic".to_owned())
                .spawn(move || {
                    if let Err(err) = capture_loop(
                        TrackRole::Microphone,
                        1,
                        false,
                        mic_device_id.as_deref(),
                        sink.clone(),
                        running,
                        mic_level,
                        start,
                    ) {
                        let _ = err;
                        sink.push_event(CaptureEvent::Fatal { code: 101 });
                    }
                })
                .map_err(|_| CaptureError::NativeFailure(101))?
        };

        let sys_thread = {
            let sink = Arc::clone(&sink);
            let running_sys = Arc::clone(&running);
            match thread::Builder::new()
                .name("voxi-wasapi-loopback".to_owned())
                .spawn(move || {
                    if let Err(err) = capture_loop(
                        TrackRole::System,
                        2,
                        true,
                        None,
                        sink.clone(),
                        running_sys,
                        sys_level,
                        start,
                    ) {
                        let _ = err;
                        sink.push_event(CaptureEvent::Fatal { code: 102 });
                    }
                }) {
                Ok(handle) => handle,
                Err(_) => {
                    running.store(false, Ordering::Release);
                    let _ = mic_thread.join();
                    return Err(CaptureError::NativeFailure(102));
                }
            }
        };

        Ok(vec![mic_thread, sys_thread])
    }

    fn open_device(loopback: bool, device_id: Option<&str>) -> Result<wasapi::Device, WasapiError> {
        if loopback {
            get_default_device(&Direction::Render)
        } else {
            if let Some(id) = device_id.map(str::trim).filter(|s| !s.is_empty()) {
                if let Ok(collection) = DeviceCollection::new(&Direction::Capture) {
                    for dev in &collection {
                        let Ok(dev) = dev else {
                            continue;
                        };
                        if dev.get_id().ok().as_deref() == Some(id)
                            || dev.get_friendlyname().ok().as_deref() == Some(id)
                        {
                            return Ok(dev);
                        }
                    }
                }
            }
            get_default_device_for_role(&Direction::Capture, &Role::Communications)
                .or_else(|_| get_default_device(&Direction::Capture))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_loop(
        role: TrackRole,
        target_channels: usize,
        loopback: bool,
        device_id: Option<&str>,
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        level_slot: Arc<AtomicU32>,
        start: Instant,
    ) -> Result<(), WasapiError> {
        let _ = initialize_mta();
        let device = open_device(loopback, device_id)?;
        let mut audio_client = device.get_iaudioclient()?;
        let desired_format = WaveFormat::new(
            32,
            32,
            &SampleType::Float,
            TARGET_SAMPLE_RATE,
            target_channels,
            None,
        );
        let (_, min_time) = audio_client.get_periods()?;
        audio_client.initialize_client(
            &desired_format,
            min_time.max(200_000),
            &Direction::Capture,
            &ShareMode::Shared,
            true,
        )?;
        let h_event = audio_client.set_get_eventhandle()?;
        let capture_client = audio_client.get_audiocaptureclient()?;
        let mut queue: VecDeque<u8> =
            VecDeque::with_capacity(TARGET_SAMPLE_RATE * target_channels * 4);
        let mut last_audio_at = Instant::now();

        audio_client.start_stream()?;

        while running.load(Ordering::Acquire) {
            match h_event.wait_for_event(SILENCE_STEP_MS as u32) {
                Ok(()) => {
                    while let Some(frames) = capture_client.get_next_nbr_frames()? {
                        if frames == 0 {
                            break;
                        }
                        let flags = capture_client.read_from_device_to_deque(&mut queue)?;
                        let bytes: Vec<u8> = queue.drain(..).collect();
                        let samples = if flags.silent {
                            vec![0.0_f32; bytes.len() / 4]
                        } else {
                            bytes_le_to_f32(&bytes)
                        };
                        if !samples.is_empty() {
                            store_level(&level_slot, rms_f32(&samples));
                            sink.push_pcm(PcmFrame {
                                role,
                                samples,
                                timestamp_ns: monotonic_ns(start),
                            });
                            last_audio_at = Instant::now();
                        }
                    }
                }
                Err(WasapiError::EventTimeout) => {
                    // WASAPI loopback only signals buffer events while audio is playing.
                    // Emit wall-clock-accurate silence chunks so system & mic tracks stay aligned.
                    let elapsed = last_audio_at.elapsed();
                    if loopback && elapsed >= Duration::from_millis(SILENCE_STEP_MS) {
                        let elapsed_frames = ((elapsed.as_nanos() * TARGET_SAMPLE_RATE as u128)
                            / 1_000_000_000)
                            .min((TARGET_SAMPLE_RATE * 2) as u128)
                            as usize;
                        let silence = vec![0.0_f32; elapsed_frames * target_channels];
                        store_level(&level_slot, Some(0.0));
                        sink.push_pcm(PcmFrame {
                            role,
                            samples: silence,
                            timestamp_ns: monotonic_ns(start),
                        });
                        last_audio_at = Instant::now();
                    }
                }
                Err(err) => {
                    let _ = audio_client.stop_stream();
                    return Err(err);
                }
            }
        }

        let _ = audio_client.stop_stream();
        Ok(())
    }
}

#[async_trait]
impl CaptureAdapter for WindowsCaptureAdapter {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        #[cfg(windows)]
        {
            self.microphone_device_id = config
                .microphone_device_id
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            Ok(PreparedCapture)
        }
        #[cfg(not(windows))]
        {
            let _ = config;
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        if self.started {
            return Err(CaptureError::InvalidLifecycle);
        }
        #[cfg(windows)]
        {
            self.system_level.store(LEVEL_NONE_BITS, Ordering::Release);
            self.microphone_level
                .store(LEVEL_NONE_BITS, Ordering::Release);
            self.running.store(true, Ordering::Release);
            match platform::spawn_capture_threads(
                sink,
                Arc::clone(&self.running),
                Arc::clone(&self.microphone_level),
                Arc::clone(&self.system_level),
                self.microphone_device_id.clone(),
            ) {
                Ok(threads) => {
                    self.threads = threads;
                    self.started = true;
                    Ok(())
                }
                Err(err) => {
                    self.running.store(false, Ordering::Release);
                    Err(err)
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = sink;
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        self.running.store(false, Ordering::Release);
        #[cfg(windows)]
        {
            for handle in self.threads.drain(..) {
                let _ = handle.join();
            }
        }
        self.started = false;
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels {
            system_rms: load_level(&self.system_level),
            microphone_rms: load_level(&self.microphone_level),
        }
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics::default()
    }
}

impl Drop for WindowsCaptureAdapter {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        #[cfg(windows)]
        {
            for handle in self.threads.drain(..) {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_little_endian_f32_pcm() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0.5_f32.to_le_bytes());
        bytes.extend_from_slice(&(-0.25_f32).to_le_bytes());
        bytes.push(0xAA); // trailing incomplete byte ignored
        assert_eq!(bytes_le_to_f32(&bytes), vec![0.5, -0.25]);
    }

    #[test]
    fn remaps_stereo_to_mono_and_mono_to_stereo() {
        assert_eq!(remap_channels(&[0.5, -0.5, 0.2, 0.4], 2, 1), vec![0.0, 0.3]);
        assert_eq!(
            remap_channels(&[0.25, -0.5], 1, 2),
            vec![0.25, 0.25, -0.5, -0.5]
        );
    }

    #[test]
    fn rms_and_atomic_levels_round_trip() {
        let slot = AtomicU32::new(LEVEL_NONE_BITS);
        assert_eq!(load_level(&slot), None);
        store_level(&slot, Some(0.0));
        assert_eq!(load_level(&slot), Some(0.0));
        let rms = rms_f32(&[0.5, -0.5, f32::NAN]).unwrap();
        assert!((rms - 0.5).abs() < 1e-6);
        store_level(&slot, Some(rms));
        assert!((load_level(&slot).unwrap() - 0.5).abs() < 1e-6);
    }
}

use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};
#[cfg(target_os = "linux")]
use std::thread::JoinHandle;

use async_trait::async_trait;
#[cfg(target_os = "linux")]
use voxi_capture_api::{join_threads_bounded, DEFAULT_THREAD_JOIN_TIMEOUT};
use voxi_capture_api::{
    load_level, CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureMetrics,
    CaptureSink, PreparedCapture, LEVEL_NONE_BITS,
};
pub use voxi_capture_api::{rms_f32, store_level};

pub fn bytes_ne_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

pub fn resolve_monitor_device_name(pactl_default_sink: Option<&str>) -> String {
    match pactl_default_sink.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sink) if sink.ends_with(".monitor") => sink.to_owned(),
        Some(sink) => format!("{sink}.monitor"),
        None => "@DEFAULT_MONITOR@".to_owned(),
    }
}

pub struct LinuxCaptureAdapter {
    running: Arc<AtomicBool>,
    system_level: Arc<AtomicU32>,
    microphone_level: Arc<AtomicU32>,
    #[cfg(target_os = "linux")]
    microphone_device_id: Option<String>,
    #[cfg(target_os = "linux")]
    threads: Vec<JoinHandle<()>>,
    started: bool,
}

impl Default for LinuxCaptureAdapter {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            system_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            microphone_level: Arc::new(AtomicU32::new(LEVEL_NONE_BITS)),
            #[cfg(target_os = "linux")]
            microphone_device_id: None,
            #[cfg(target_os = "linux")]
            threads: Vec::new(),
            started: false,
        }
    }
}

impl LinuxCaptureAdapter {
    #[cfg(any(target_os = "linux", test))]
    fn rotate_session_handles(&mut self) -> (Arc<AtomicBool>, Arc<AtomicU32>, Arc<AtomicU32>) {
        // Fresh per-session atomics prevent a detached thread from a timed-out stop()
        // from observing running == true again or mutating the next session's levels.
        let running = Arc::new(AtomicBool::new(true));
        let system_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        let microphone_level = Arc::new(AtomicU32::new(LEVEL_NONE_BITS));
        self.running = Arc::clone(&running);
        self.system_level = Arc::clone(&system_level);
        self.microphone_level = Arc::clone(&microphone_level);
        (running, system_level, microphone_level)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{
        process::Command,
        sync::{
            atomic::{AtomicBool, AtomicU32, Ordering},
            Arc,
        },
        thread::{self, JoinHandle},
        time::Instant,
    };

    use libpulse_binding::{
        def::BufferAttr,
        sample::{Format, Spec},
        stream::Direction,
    };
    use libpulse_simple_binding::Simple;
    use voxi_capture_api::{
        join_threads_bounded, monotonic_ns, CaptureError, CaptureEvent, CaptureSink, PcmFrame,
        DEFAULT_THREAD_JOIN_TIMEOUT,
    };
    use voxi_domain::TrackRole;

    use super::{bytes_ne_to_f32, resolve_monitor_device_name, rms_f32, store_level};

    const SAMPLE_RATE: u32 = 48_000;
    const CHUNK_FRAMES: usize = 1920; // 40ms @ 48kHz

    fn detect_monitor_source() -> String {
        let output = Command::new("pactl").arg("get-default-sink").output().ok();
        let default_sink = output
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok());
        resolve_monitor_device_name(default_sink.as_deref())
    }

    pub fn spawn_capture_threads(
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        mic_level: Arc<AtomicU32>,
        sys_level: Arc<AtomicU32>,
        mic_device_id: Option<String>,
    ) -> Result<Vec<JoinHandle<()>>, CaptureError> {
        let start = Instant::now();
        let monitor_source = detect_monitor_source();

        let mic_thread = {
            let sink = Arc::clone(&sink);
            let running = Arc::clone(&running);
            let running_for_err = Arc::clone(&running);
            thread::Builder::new()
                .name("voxi-pulse-mic".to_owned())
                .spawn(move || {
                    let res = if let Some(dev) = mic_device_id.as_deref() {
                        capture_stream(
                            Some(dev),
                            "Voxi Microphone",
                            TrackRole::Microphone,
                            1,
                            sink.clone(),
                            Arc::clone(&running),
                            Arc::clone(&mic_level),
                            start,
                        )
                        .or_else(|_| {
                            if !running.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            capture_stream(
                                None,
                                "Voxi Microphone",
                                TrackRole::Microphone,
                                1,
                                sink.clone(),
                                running,
                                mic_level,
                                start,
                            )
                        })
                    } else {
                        capture_stream(
                            None,
                            "Voxi Microphone",
                            TrackRole::Microphone,
                            1,
                            sink.clone(),
                            running,
                            mic_level,
                            start,
                        )
                    };
                    if res.is_err() && running_for_err.load(Ordering::Acquire) {
                        sink.push_event(CaptureEvent::Fatal { code: 201 });
                    }
                })
                .map_err(|_| CaptureError::NativeFailure(201))?
        };

        let sys_thread = {
            let sink = Arc::clone(&sink);
            let running_sys = Arc::clone(&running);
            let running_for_err = Arc::clone(&running_sys);
            match thread::Builder::new()
                .name("voxi-pulse-monitor".to_owned())
                .spawn(move || {
                    if capture_stream(
                        Some(monitor_source.as_str()),
                        "Voxi System Audio",
                        TrackRole::System,
                        2,
                        sink.clone(),
                        running_sys,
                        sys_level,
                        start,
                    )
                    .is_err()
                        && running_for_err.load(Ordering::Acquire)
                    {
                        sink.push_event(CaptureEvent::Fatal { code: 202 });
                    }
                }) {
                Ok(handle) => handle,
                Err(_) => {
                    running.store(false, Ordering::Release);
                    join_threads_bounded(vec![mic_thread], DEFAULT_THREAD_JOIN_TIMEOUT);
                    return Err(CaptureError::NativeFailure(202));
                }
            }
        };

        Ok(vec![mic_thread, sys_thread])
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_stream(
        device: Option<&str>,
        stream_name: &str,
        role: TrackRole,
        channels: u8,
        sink: Arc<dyn CaptureSink>,
        running: Arc<AtomicBool>,
        level_slot: Arc<AtomicU32>,
        start: Instant,
    ) -> Result<(), ()> {
        let spec = Spec {
            format: Format::FLOAT32NE,
            channels,
            rate: SAMPLE_RATE,
        };
        let chunk_bytes = CHUNK_FRAMES * usize::from(channels) * 4;
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: chunk_bytes as u32,
        };
        let simple = Simple::new(
            None,
            "Voxi",
            Direction::Record,
            device,
            stream_name,
            &spec,
            None,
            Some(&attr),
        )
        .map_err(|_| ())?;

        let mut buffer = vec![0u8; chunk_bytes];
        while running.load(Ordering::Acquire) {
            simple.read(&mut buffer).map_err(|_| ())?;
            if !running.load(Ordering::Acquire) {
                break;
            }
            let samples = bytes_ne_to_f32(&buffer);
            store_level(&level_slot, rms_f32(&samples));
            sink.push_pcm(PcmFrame {
                role,
                samples,
                timestamp_ns: monotonic_ns(start),
            });
        }
        Ok(())
    }
}

#[async_trait]
impl CaptureAdapter for LinuxCaptureAdapter {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        #[cfg(target_os = "linux")]
        {
            self.microphone_device_id = config
                .microphone_device_id
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            Ok(PreparedCapture)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = config;
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        if self.started {
            return Err(CaptureError::InvalidLifecycle);
        }
        #[cfg(target_os = "linux")]
        {
            let (running, system_level, microphone_level) = self.rotate_session_handles();
            match platform::spawn_capture_threads(
                sink,
                Arc::clone(&running),
                microphone_level,
                system_level,
                self.microphone_device_id.clone(),
            ) {
                Ok(threads) => {
                    self.threads = threads;
                    self.started = true;
                    Ok(())
                }
                Err(err) => {
                    running.store(false, Ordering::Release);
                    Err(err)
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = sink;
            Err(CaptureError::UnsupportedPlatform)
        }
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        self.running.store(false, Ordering::Release);
        #[cfg(target_os = "linux")]
        {
            let threads = std::mem::take(&mut self.threads);
            join_threads_bounded(threads, DEFAULT_THREAD_JOIN_TIMEOUT);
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

impl Drop for LinuxCaptureAdapter {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        #[cfg(target_os = "linux")]
        {
            let threads = std::mem::take(&mut self.threads);
            join_threads_bounded(threads, DEFAULT_THREAD_JOIN_TIMEOUT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_monitor_name() {
        assert_eq!(
            resolve_monitor_device_name(Some("alsa_output.pci.analog-stereo\n")),
            "alsa_output.pci.analog-stereo.monitor"
        );
        assert_eq!(
            resolve_monitor_device_name(Some("custom.monitor")),
            "custom.monitor"
        );
        assert_eq!(resolve_monitor_device_name(None), "@DEFAULT_MONITOR@");
        assert_eq!(
            resolve_monitor_device_name(Some("   ")),
            "@DEFAULT_MONITOR@"
        );
    }

    #[test]
    fn decodes_native_endian_f32_pcm() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0.75_f32.to_ne_bytes());
        bytes.extend_from_slice(&(-0.5_f32).to_ne_bytes());
        assert_eq!(bytes_ne_to_f32(&bytes), vec![0.75, -0.5]);
    }

    #[test]
    fn session_handles_do_not_resurrect_previous_session_threads() {
        let mut adapter = LinuxCaptureAdapter::default();
        let (run1, sys1, mic1) = adapter.rotate_session_handles();
        store_level(&sys1, Some(0.5));
        store_level(&mic1, Some(0.25));
        assert_eq!(adapter.levels().system_rms, Some(0.5));
        assert_eq!(adapter.levels().microphone_rms, Some(0.25));

        // Simulate stop() marking session 1 stopped while a detached thread still holds run1/sys1/mic1.
        adapter.running.store(false, Ordering::Release);
        assert!(!run1.load(Ordering::Acquire));

        let (run2, sys2, mic2) = adapter.rotate_session_handles();
        assert!(run2.load(Ordering::Acquire));
        assert!(
            !run1.load(Ordering::Acquire),
            "starting session 2 must never flip session 1's running flag back to true"
        );
        assert!(!Arc::ptr_eq(&run1, &run2));
        assert!(!Arc::ptr_eq(&sys1, &sys2));
        assert!(!Arc::ptr_eq(&mic1, &mic2));

        // Stale writes to session 1 level slots must not contaminate session 2 levels.
        store_level(&sys1, Some(0.9));
        store_level(&mic1, Some(0.8));
        assert_eq!(adapter.levels(), CaptureLevels::default());
    }
}

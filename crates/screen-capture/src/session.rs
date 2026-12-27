use std::{
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use image::codecs::jpeg::JpegEncoder;
use serde::{Deserialize, Serialize};
use voxi_domain::{AnnotationsV1, ScreenshotInterval, ScreenshotTrigger, TrackRole};
use voxi_storage::{DiskBudget, DiskBudgetState};

use crate::{
    backend::{CaptureFrameError, RawScreenFrame, ScreenFrameProvider},
    diff::{compute_dhash64, downscale_luma_320x180, ChangeDetector, DiffAction},
    RecordingScreenStatus, ScreenCaptureMode, ScreenCaptureSettings, VadSpeechMarker,
};

const AUTO_POLL_MS: u64 = 2_000;
const SETTLE_POLL_MS: u64 = 1_000;
const MAX_FRAMES_PER_HOUR: usize = 300;
const JPEG_QUALITY: u8 = 92;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpoolVisualFrame {
    pub id: String,
    pub timestamp_ms: u64,
    pub end_timestamp_ms: u64,
    pub intervals: Vec<ScreenshotInterval>,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    pub dhash64: u64,
    pub dirty_ratio: f32,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
    pub trigger: ScreenshotTrigger,
    pub pinned: bool,
    pub caption: Option<String>,
    pub annotations: AnnotationsV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SpoolEventLine {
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

#[derive(Clone, Debug, PartialEq)]
pub struct CapturedVisualSession {
    pub spool_dir: PathBuf,
    pub frames: Vec<SpoolVisualFrame>,
    pub vad_markers: Vec<VadSpeechMarker>,
}

enum WorkerCommand {
    ManualCapture {
        elapsed_ms: u64,
        reply: mpsc::Sender<Result<SpoolVisualFrame, String>>,
    },
    Stop,
}

struct SharedSessionState {
    frames: Vec<SpoolVisualFrame>,
    active_frame_id: Option<String>,
    vad_markers: Vec<VadSpeechMarker>,
    paused: bool,
    excluded_app_active: bool,
    last_capture_ms: Option<u64>,
    last_error: Option<String>,
    next_seq: u32,
}

pub struct ScreenCaptureSession {
    spool_dir: PathBuf,
    settings: ScreenCaptureSettings,
    started_at: Instant,
    shared: Arc<Mutex<SharedSessionState>>,
    paused_flag: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    cmd_tx: mpsc::Sender<WorkerCommand>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl ScreenCaptureSession {
    pub fn start(
        spool_dir: PathBuf,
        settings: ScreenCaptureSettings,
        provider: Box<dyn ScreenFrameProvider>,
    ) -> Result<Self, String> {
        let frames_dir = spool_dir.join("frames");
        fs::create_dir_all(&frames_dir).map_err(|e| format!("Create visual spool dir: {e}"))?;
        let events_path = spool_dir.join("events.jsonl");

        let shared = Arc::new(Mutex::new(SharedSessionState {
            frames: Vec::new(),
            active_frame_id: None,
            vad_markers: Vec::new(),
            paused: false,
            excluded_app_active: false,
            last_capture_ms: None,
            last_error: None,
            next_seq: 1,
        }));
        let paused_flag = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();

        let started_at = Instant::now();
        let w_settings = settings.clone();
        let w_shared = Arc::clone(&shared);
        let w_paused = Arc::clone(&paused_flag);
        let w_stop = Arc::clone(&stop_flag);
        let w_spool = spool_dir.clone();

        let worker = thread::Builder::new()
            .name("voxi-screen-cap".to_owned())
            .spawn(move || {
                run_worker(
                    w_spool,
                    events_path,
                    w_settings,
                    provider,
                    started_at,
                    w_shared,
                    w_paused,
                    w_stop,
                    cmd_rx,
                );
            })
            .map_err(|e| format!("Spawn screen capture thread: {e}"))?;

        Ok(Self {
            spool_dir,
            settings,
            started_at,
            shared,
            paused_flag,
            stop_flag,
            cmd_tx,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn spool_dir(&self) -> &Path {
        &self.spool_dir
    }

    pub fn capture_manual(&self, elapsed_ms: u64) -> Result<SpoolVisualFrame, String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx
            .send(WorkerCommand::ManualCapture {
                elapsed_ms,
                reply: tx,
            })
            .map_err(|_| "Screen capture worker stopped".to_owned())?;
        rx.recv_timeout(Duration::from_secs(6))
            .map_err(|_| "Timed out waiting for screenshot".to_owned())?
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused_flag.store(paused, Ordering::Release);
        self.shared.lock().unwrap().paused = paused;
    }

    pub fn toggle_paused(&self) -> bool {
        let next = !self.paused_flag.load(Ordering::Acquire);
        self.set_paused(next);
        next
    }

    pub fn update_frame_annotations(
        &self,
        frame_id: &str,
        annotations: AnnotationsV1,
        caption: Option<String>,
    ) -> Result<SpoolVisualFrame, String> {
        let mut guard = self.shared.lock().unwrap();
        let Some(frame) = guard.frames.iter_mut().find(|f| f.id == frame_id) else {
            return Err("Screenshot not found in active session".to_owned());
        };
        frame.annotations = annotations.clone();
        frame.caption = caption.clone();
        frame.pinned = true;
        let updated = frame.clone();
        drop(guard);

        let _ = append_event_line(
            &self.spool_dir.join("events.jsonl"),
            &SpoolEventLine::Annotate {
                id: frame_id.to_owned(),
                caption,
                annotations,
            },
        );
        Ok(updated)
    }

    pub fn record_vad_speech(&self, role: TrackRole, elapsed_ms: u64) {
        let mut guard = self.shared.lock().unwrap();
        if let Some(last) = guard.vad_markers.last() {
            if last.role == role && elapsed_ms.saturating_sub(last.timestamp_ms) < 700 {
                return;
            }
        }
        guard.vad_markers.push(VadSpeechMarker {
            role,
            timestamp_ms: elapsed_ms,
        });
    }

    pub fn status(&self) -> RecordingScreenStatus {
        let guard = self.shared.lock().unwrap();
        RecordingScreenStatus {
            mode: self.settings.mode,
            paused: guard.paused,
            captured_count: guard.frames.len() as u32,
            excluded_app_active: guard.excluded_app_active,
            last_capture_ms: guard.last_capture_ms,
            last_error: guard.last_error.clone(),
        }
    }

    pub fn frames_snapshot(&self) -> Vec<SpoolVisualFrame> {
        self.shared.lock().unwrap().frames.clone()
    }

    pub fn stop(&self) -> CapturedVisualSession {
        self.stop_flag.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(WorkerCommand::Stop);
        if let Some(handle) = self.worker.lock().unwrap().take() {
            let _ = handle.join();
        }
        let guard = self.shared.lock().unwrap();
        let mut frames = guard.frames.clone();
        let active_id = guard.active_frame_id.as_deref();
        let total_ms = self.started_at.elapsed().as_millis() as u64;
        extend_active_frame(&mut frames, active_id, total_ms);
        CapturedVisualSession {
            spool_dir: self.spool_dir.clone(),
            frames,
            vad_markers: guard.vad_markers.clone(),
        }
    }
}

impl Drop for ScreenCaptureSession {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(WorkerCommand::Stop);
        if let Some(handle) = self.worker.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    spool_dir: PathBuf,
    events_path: PathBuf,
    settings: ScreenCaptureSettings,
    mut provider: Box<dyn ScreenFrameProvider>,
    started_at: Instant,
    shared: Arc<Mutex<SharedSessionState>>,
    paused_flag: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    cmd_rx: mpsc::Receiver<WorkerCommand>,
) {
    let mut detector = ChangeDetector::new();
    let frames_dir = spool_dir.join("frames");

    loop {
        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        let wait_duration =
            if settings.mode == ScreenCaptureMode::Auto && !paused_flag.load(Ordering::Acquire) {
                if detector.is_settling() {
                    Duration::from_millis(SETTLE_POLL_MS)
                } else {
                    Duration::from_millis(AUTO_POLL_MS)
                }
            } else {
                Duration::from_millis(500)
            };

        match cmd_rx.recv_timeout(wait_duration) {
            Ok(WorkerCommand::Stop) => break,
            Ok(WorkerCommand::ManualCapture { elapsed_ms, reply }) => {
                let res = handle_manual_capture(
                    &frames_dir,
                    &events_path,
                    &settings,
                    provider.as_mut(),
                    &mut detector,
                    &shared,
                    elapsed_ms,
                );
                let _ = reply.send(res);
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        if stop_flag.load(Ordering::Acquire)
            || settings.mode != ScreenCaptureMode::Auto
            || paused_flag.load(Ordering::Acquire)
        {
            continue;
        }

        let elapsed_ms = started_at.elapsed().as_millis() as u64;
        if let Some(free) = available_disk_bytes(&spool_dir) {
            if DiskBudget::new(free).state() == DiskBudgetState::Stop {
                paused_flag.store(true, Ordering::Release);
                let mut guard = shared.lock().unwrap();
                guard.paused = true;
                guard.last_error = Some("Low disk space: screen capture paused".to_owned());
                continue;
            }
        }

        let frame_cap = max_frames_for_elapsed(elapsed_ms);
        if shared.lock().unwrap().frames.len() >= frame_cap {
            continue;
        }

        match provider.capture(
            settings.scope,
            settings.max_dimension,
            &settings.excluded_apps,
        ) {
            Ok(raw) => {
                {
                    let mut guard = shared.lock().unwrap();
                    guard.excluded_app_active = false;
                    guard.last_error = None;
                }
                let window_key = format!(
                    "{}::{}",
                    raw.app_name.as_deref().unwrap_or(""),
                    raw.window_title.as_deref().unwrap_or("")
                );
                match detector.observe(&raw.rgba, raw.width, raw.height, &window_key, elapsed_ms) {
                    DiffAction::CommitNew {
                        dhash64,
                        dirty_ratio,
                    } => {
                        if let Ok(saved) = persist_frame(
                            &frames_dir,
                            &events_path,
                            &raw,
                            elapsed_ms,
                            dhash64,
                            dirty_ratio,
                            ScreenshotTrigger::Auto,
                            false,
                            &shared,
                        ) {
                            detector.register_committed_frame(saved.id, dhash64);
                        }
                    }
                    DiffAction::RevisitExisting { frame_id, .. } => {
                        let mut guard = shared.lock().unwrap();
                        if let Some(existing) = guard.frames.iter_mut().find(|f| f.id == frame_id) {
                            existing.end_timestamp_ms = existing.end_timestamp_ms.max(elapsed_ms);
                            existing.intervals.push(ScreenshotInterval {
                                start_ms: elapsed_ms,
                                end_ms: elapsed_ms,
                            });
                            let _ = append_event_line(
                                &events_path,
                                &SpoolEventLine::Revisit {
                                    id: frame_id.clone(),
                                    start_ms: elapsed_ms,
                                    end_ms: elapsed_ms,
                                },
                            );
                            guard.active_frame_id = Some(frame_id);
                        }
                    }
                    DiffAction::Settling => {}
                    DiffAction::Unchanged => {
                        let mut guard = shared.lock().unwrap();
                        let active_id = guard.active_frame_id.clone();
                        extend_active_frame(&mut guard.frames, active_id.as_deref(), elapsed_ms);
                    }
                }
            }
            Err(CaptureFrameError::ExcludedApp) => {
                let mut guard = shared.lock().unwrap();
                guard.excluded_app_active = true;
            }
            Err(CaptureFrameError::PermissionDenied) => {
                paused_flag.store(true, Ordering::Release);
                let mut guard = shared.lock().unwrap();
                guard.paused = true;
                guard.last_error = Some("Screen Recording permission required".to_owned());
            }
            Err(CaptureFrameError::Unavailable(msg)) => {
                let mut guard = shared.lock().unwrap();
                guard.last_error = Some(msg);
            }
        }
    }
}

fn extend_active_frame(
    frames: &mut [SpoolVisualFrame],
    active_frame_id: Option<&str>,
    elapsed_ms: u64,
) {
    let target_idx = active_frame_id
        .and_then(|id| frames.iter().position(|f| f.id == id))
        .or_else(|| frames.len().checked_sub(1));
    if let Some(idx) = target_idx {
        let active = &mut frames[idx];
        if active.end_timestamp_ms < elapsed_ms {
            active.end_timestamp_ms = elapsed_ms;
            if let Some(iv) = active.intervals.last_mut() {
                iv.end_ms = iv.end_ms.max(elapsed_ms);
            }
        }
    }
}

fn handle_manual_capture(
    frames_dir: &Path,
    events_path: &Path,
    settings: &ScreenCaptureSettings,
    provider: &mut dyn ScreenFrameProvider,
    detector: &mut ChangeDetector,
    shared: &Arc<Mutex<SharedSessionState>>,
    elapsed_ms: u64,
) -> Result<SpoolVisualFrame, String> {
    let raw = match provider.capture(
        settings.scope,
        settings.max_dimension,
        &settings.excluded_apps,
    ) {
        Ok(frame) => frame,
        Err(CaptureFrameError::ExcludedApp) => {
            return Err("Focused window is in the privacy exclusion list".to_owned());
        }
        Err(CaptureFrameError::PermissionDenied) => {
            return Err("Screen Recording permission required".to_owned());
        }
        Err(CaptureFrameError::Unavailable(msg)) => return Err(msg),
    };

    let luma = downscale_luma_320x180(&raw.rgba, raw.width, raw.height);
    let dhash64 = compute_dhash64(&luma);
    let saved = persist_frame(
        frames_dir,
        events_path,
        &raw,
        elapsed_ms,
        dhash64,
        1.0,
        ScreenshotTrigger::Manual,
        true,
        shared,
    )?;
    detector.register_committed_frame_with_luma(saved.id.clone(), dhash64, luma);
    Ok(saved)
}

#[allow(clippy::too_many_arguments)]
fn persist_frame(
    frames_dir: &Path,
    events_path: &Path,
    raw: &RawScreenFrame,
    elapsed_ms: u64,
    dhash64: u64,
    dirty_ratio: f32,
    trigger: ScreenshotTrigger,
    pinned: bool,
    shared: &Arc<Mutex<SharedSessionState>>,
) -> Result<SpoolVisualFrame, String> {
    let seq = {
        let mut guard = shared.lock().unwrap();
        let s = guard.next_seq;
        guard.next_seq += 1;
        s
    };
    let id = format!("s_{elapsed_ms:06}_{seq:03}");
    let file_name = format!("{id}.jpg");
    let dst_path = frames_dir.join(&file_name);

    let jpeg_bytes = encode_rgba_to_jpeg(&raw.rgba, raw.width, raw.height, JPEG_QUALITY)?;
    fs::write(&dst_path, &jpeg_bytes).map_err(|e| format!("Write screenshot JPEG: {e}"))?;

    let frame = SpoolVisualFrame {
        id: id.clone(),
        timestamp_ms: elapsed_ms,
        end_timestamp_ms: elapsed_ms,
        intervals: vec![ScreenshotInterval {
            start_ms: elapsed_ms,
            end_ms: elapsed_ms,
        }],
        file_name,
        width: raw.width,
        height: raw.height,
        dhash64,
        dirty_ratio,
        app_name: raw.app_name.clone(),
        window_title: raw.window_title.clone(),
        trigger,
        pinned,
        caption: None,
        annotations: AnnotationsV1::default(),
    };

    let _ = append_event_line(events_path, &SpoolEventLine::Frame(frame.clone()));
    {
        let mut guard = shared.lock().unwrap();
        guard.last_capture_ms = Some(elapsed_ms);
        guard.excluded_app_active = false;
        guard.last_error = None;
        guard.frames.push(frame.clone());
        guard.active_frame_id = Some(id);
    }
    Ok(frame)
}

pub fn encode_rgba_to_jpeg(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("Empty frame dimensions".to_owned());
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected {
        return Err("Truncated RGBA buffer".to_owned());
    }
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba[..expected].chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Vec::with_capacity(64 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok(out)
}

fn append_event_line(path: &Path, line: &SpoolEventLine) -> Result<(), String> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(file);
    serde_json::to_writer(&mut writer, line).map_err(|e| e.to_string())?;
    writer.write_all(b"\n").map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

fn max_frames_for_elapsed(elapsed_ms: u64) -> usize {
    let hours = ((elapsed_ms as f64) / 3_600_000.0).ceil().max(1.0) as usize;
    hours.saturating_mul(MAX_FRAMES_PER_HOUR)
}

pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } == 0 {
            #[allow(clippy::unnecessary_cast)]
            return Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64));
        }
        None
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail: u64 = 0;
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(free_avail)
        } else {
            None
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockScreenProvider;
    use crate::CaptureScope;

    #[test]
    fn session_captures_manual_and_auto_frames_with_annotations() {
        let dir = tempfile::tempdir().unwrap();
        let provider = MockScreenProvider::from_results(vec![
            Ok(MockScreenProvider::solid(
                320,
                180,
                [20, 40, 80, 255],
                "Figma",
                "Spec",
            )),
            Ok(MockScreenProvider::solid(
                320,
                180,
                [210, 210, 210, 255],
                "VS Code",
                "main.rs",
            )),
        ]);
        let settings = ScreenCaptureSettings {
            mode: ScreenCaptureMode::Manual,
            scope: CaptureScope::ActiveWindow,
            max_dimension: 1920,
            ..Default::default()
        };

        let session =
            ScreenCaptureSession::start(dir.path().to_path_buf(), settings, Box::new(provider))
                .unwrap();

        let snap = session.capture_manual(1200).unwrap();
        assert_eq!(snap.trigger, ScreenshotTrigger::Manual);
        assert!(snap.pinned);
        assert!(dir.path().join("frames").join(&snap.file_name).is_file());

        let updated = session
            .update_frame_annotations(
                &snap.id,
                AnnotationsV1::default(),
                Some("Key architecture slide".to_owned()),
            )
            .unwrap();
        assert_eq!(updated.caption.as_deref(), Some("Key architecture slide"));

        session.record_vad_speech(TrackRole::Microphone, 1500);
        let status = session.status();
        assert_eq!(status.captured_count, 1);

        let finished = session.stop();
        assert_eq!(finished.frames.len(), 1);
        assert_eq!(finished.vad_markers.len(), 1);
    }

    #[test]
    fn revisit_and_unchanged_extend_active_frame_not_last_frame() {
        let make_frame = |id: &str, start_ms: u64| SpoolVisualFrame {
            id: id.to_owned(),
            timestamp_ms: start_ms,
            end_timestamp_ms: start_ms,
            intervals: vec![ScreenshotInterval {
                start_ms,
                end_ms: start_ms,
            }],
            file_name: format!("{id}.jpg"),
            width: 320,
            height: 180,
            dhash64: 0,
            dirty_ratio: 1.0,
            app_name: None,
            window_title: None,
            trigger: ScreenshotTrigger::Auto,
            pinned: false,
            caption: None,
            annotations: AnnotationsV1::default(),
        };

        let mut frames = vec![make_frame("frame_a", 1_000), make_frame("frame_b", 5_000)];
        // Revisit frame_a at 9_000ms.
        frames[0].end_timestamp_ms = 9_000;
        frames[0].intervals.push(ScreenshotInterval {
            start_ms: 9_000,
            end_ms: 9_000,
        });
        let active_id = Some("frame_a");

        // Unchanged tick at 12_000ms and stop at 15_000ms must extend frame_a, not frame_b.
        extend_active_frame(&mut frames, active_id, 12_000);
        extend_active_frame(&mut frames, active_id, 15_000);

        assert_eq!(frames[0].end_timestamp_ms, 15_000);
        assert_eq!(frames[0].intervals.last().unwrap().start_ms, 9_000);
        assert_eq!(frames[0].intervals.last().unwrap().end_ms, 15_000);
        assert_eq!(frames[1].end_timestamp_ms, 5_000);
        assert_eq!(frames[1].intervals.last().unwrap().end_ms, 5_000);
    }
}

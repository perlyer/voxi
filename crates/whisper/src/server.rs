use std::{
    fs::{self, OpenOptions},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use reqwest::blocking::multipart::{Form, Part};
use serde::Deserialize;

use crate::assets::BackendMode;

const IDLE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(180);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(35);
const MAX_SPAWN_ATTEMPTS: usize = 3;
static LOG_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn create_private_log_dir() -> std::io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = LOG_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = base.join(format!("voxi-whisper-{pid}-{nanos:x}-{seq}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to create private whisper-server log directory",
    ))
}

fn create_private_log_file(dir: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    let path = dir.join("whisper-server.log");
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path)?;
    Ok((path, file))
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawWhisperSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub no_speech_prob: f64,
}

#[derive(Debug)]
pub enum ServerError {
    Spawn(String),
    StartupTimeout,
    Http(String),
    Parse(String),
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "failed to launch whisper-server: {msg}"),
            Self::StartupTimeout => f.write_str("whisper-server did not become ready in time"),
            Self::Http(msg) => write!(f, "whisper-server request failed: {msg}"),
            Self::Parse(msg) => write!(f, "failed to parse whisper-server response: {msg}"),
        }
    }
}

impl std::error::Error for ServerError {}

#[derive(Deserialize)]
struct VerboseSegment {
    start: Option<f64>,
    end: Option<f64>,
    text: Option<String>,
    no_speech_prob: Option<f64>,
}

#[derive(Deserialize)]
struct VerboseResponse {
    text: Option<String>,
    segments: Option<Vec<VerboseSegment>>,
}

#[derive(Clone, Eq, PartialEq)]
struct ServerKey {
    server_path: PathBuf,
    model_path: PathBuf,
    backend: BackendMode,
}

pub struct WhisperServer {
    key: ServerKey,
    port: u16,
    child: Child,
    client: reqwest::blocking::Client,
    log_dir: PathBuf,
    last_used: Instant,
}

impl WhisperServer {
    pub fn spawn(
        server_path: PathBuf,
        model_path: PathBuf,
        backend: BackendMode,
    ) -> Result<Self, ServerError> {
        let mut last_err = None;
        for attempt in 0..MAX_SPAWN_ATTEMPTS {
            match Self::spawn_once(server_path.clone(), model_path.clone(), backend) {
                Ok(server) => return Ok(server),
                Err((err, retryable)) if retryable && attempt + 1 < MAX_SPAWN_ATTEMPTS => {
                    last_err = Some(err);
                    continue;
                }
                Err((err, _)) => return Err(err),
            }
        }
        Err(last_err.unwrap_or(ServerError::StartupTimeout))
    }

    fn spawn_once(
        server_path: PathBuf,
        model_path: PathBuf,
        backend: BackendMode,
    ) -> Result<Self, (ServerError, bool)> {
        let port = pick_free_port().map_err(|e| (ServerError::Spawn(e.to_string()), false))?;
        let threads = recommended_threads(backend);

        let log_dir =
            create_private_log_dir().map_err(|e| (ServerError::Spawn(e.to_string()), false))?;
        let (log_path, stderr_cfg) = match create_private_log_file(&log_dir) {
            Ok((p, f)) => (p, Stdio::from(f)),
            Err(e) => {
                let _ = fs::remove_dir_all(&log_dir);
                return Err((ServerError::Spawn(e.to_string()), false));
            }
        };

        let mut cmd = Command::new(&server_path);
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-m")
            .arg(&model_path)
            .arg("-l")
            .arg("auto")
            .arg("-t")
            .arg(threads.to_string())
            .arg("-fa")
            .arg("-sns")
            .arg("-nth")
            .arg("0.60")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_cfg);

        if backend == BackendMode::Cpu {
            cmd.arg("-ng");
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_dir_all(&log_dir);
                return Err((ServerError::Spawn(e.to_string()), false));
            }
        };

        let probe_client = match reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(1))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&log_dir);
                return Err((ServerError::Spawn(e.to_string()), false));
            }
        };
        let client = match reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(120))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&log_dir);
                return Err((ServerError::Spawn(e.to_string()), false));
            }
        };

        let probe_url = format!("http://127.0.0.1:{port}/");
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                let tail = read_log_tail(&log_path);
                let _ = fs::remove_dir_all(&log_dir);
                let retryable = is_bind_conflict(&tail);
                let msg = if tail.is_empty() {
                    format!("whisper-server exited during startup ({status})")
                } else {
                    format!("whisper-server exited during startup ({status}): {tail}")
                };
                return Err((ServerError::Spawn(msg), retryable));
            }
            if let Ok(resp) = probe_client
                .get(&probe_url)
                .header("connection", "close")
                .send()
            {
                if resp.status().is_success() {
                    // Re-verify our spawned child is still running and did not exit with EADDRINUSE
                    // against a local port squatter.
                    std::thread::sleep(Duration::from_millis(25));
                    match child.try_wait() {
                        Ok(None) => break,
                        Ok(Some(status)) => {
                            let tail = read_log_tail(&log_path);
                            let _ = fs::remove_dir_all(&log_dir);
                            return Err((
                                ServerError::Spawn(format!(
                                    "whisper-server port conflict during startup ({status}): {tail}"
                                )),
                                true,
                            ));
                        }
                        Err(e) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = fs::remove_dir_all(&log_dir);
                            return Err((ServerError::Spawn(e.to_string()), false));
                        }
                    }
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&log_dir);
                return Err((ServerError::StartupTimeout, false));
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        Ok(Self {
            key: ServerKey {
                server_path,
                model_path,
                backend,
            },
            port,
            child,
            client,
            log_dir,
            last_used: Instant::now(),
        })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn transcribe_wav(
        &mut self,
        wav_bytes: Vec<u8>,
        language: &str,
        prompt: Option<&str>,
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        self.last_used = Instant::now();
        let url = format!("http://127.0.0.1:{}/inference", self.port);
        let file_part = Part::bytes(wav_bytes)
            .file_name("chunk.wav")
            .mime_str("audio/wav")
            .map_err(|e| ServerError::Http(e.to_string()))?;

        let lang = normalize_whisper_language(language);
        let mut form = Form::new()
            .part("file", file_part)
            .text("response_format", "verbose_json")
            .text("language", lang.to_owned())
            .text("translate", "false")
            .text("temperature", "0.0")
            .text("temperature_inc", "0.2");
        if let Some(p) = prompt.map(str::trim).filter(|s| !s.is_empty()) {
            form = form.text("prompt", p.to_owned());
        }

        let response = self
            .client
            .post(&url)
            // whisper-server closes idle HTTP connections after 5s; avoid pooled dead sockets.
            .header("connection", "close")
            .multipart(form)
            .send()
            .map_err(|e| ServerError::Http(e.to_string()))?;

        if !response.status().is_success() {
            return Err(ServerError::Http(format!("HTTP {}", response.status())));
        }

        let body = response
            .text()
            .map_err(|e| ServerError::Parse(e.to_string()))?;
        parse_verbose_json(&body)
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.log_dir);
    }
}

fn read_log_tail(log_path: &Path) -> String {
    fs::read_to_string(log_path)
        .ok()
        .map(|t| {
            t.lines()
                .rev()
                .filter(|l| !l.trim().is_empty())
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

fn is_bind_conflict(tail: &str) -> bool {
    let lower = tail.to_ascii_lowercase();
    lower.contains("address already in use")
        || lower.contains("bind")
        || lower.contains("eaddrinuse")
        || lower.contains("failed to listen")
}

pub fn parse_verbose_json(body: &str) -> Result<Vec<RawWhisperSegment>, ServerError> {
    let parsed: VerboseResponse =
        serde_json::from_str(body).map_err(|e| ServerError::Parse(e.to_string()))?;

    if let Some(segments) = parsed.segments {
        let mapped = segments
            .into_iter()
            .filter_map(|seg| {
                let text = seg.text?.trim().to_owned();
                if text.is_empty() {
                    return None;
                }
                let start_ms = (seg.start.unwrap_or(0.0).max(0.0) * 1_000.0).round() as u64;
                let end_ms = (seg.end.unwrap_or(0.0).max(0.0) * 1_000.0).round() as u64;
                Some(RawWhisperSegment {
                    start_ms,
                    end_ms: end_ms.max(start_ms),
                    text,
                    no_speech_prob: seg.no_speech_prob.unwrap_or(0.0),
                })
            })
            .collect::<Vec<_>>();
        return Ok(mapped);
    }

    if let Some(text) = parsed.text {
        let trimmed = text.trim().to_owned();
        if !trimmed.is_empty() {
            return Ok(vec![RawWhisperSegment {
                start_ms: 0,
                end_ms: 0,
                text: trimmed,
                no_speech_prob: 0.0,
            }]);
        }
    }

    Ok(Vec::new())
}

#[derive(Clone, Default)]
pub struct WhisperServerManager {
    inner: Arc<Mutex<Option<WhisperServer>>>,
}

impl WhisperServerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn transcribe_wav_with_prompt(
        &self,
        server_path: &Path,
        model_path: &Path,
        backend: BackendMode,
        wav_bytes: Vec<u8>,
        language: &str,
        prompt: Option<&str>,
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        let desired_key = ServerKey {
            server_path: server_path.to_path_buf(),
            model_path: model_path.to_path_buf(),
            backend,
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for attempt in 0..2 {
            let needs_spawn = match guard.as_mut() {
                Some(server) => server.key != desired_key || !server.is_alive(),
                None => true,
            };
            if needs_spawn {
                *guard = None;
                let server = WhisperServer::spawn(
                    server_path.to_path_buf(),
                    model_path.to_path_buf(),
                    backend,
                )?;
                *guard = Some(server);
            }
            let res = guard.as_mut().expect("server initialized").transcribe_wav(
                wav_bytes.clone(),
                language,
                prompt,
            );
            match res {
                Ok(segs) => return Ok(segs),
                Err(ServerError::Http(_)) if attempt == 0 => {
                    *guard = None;
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        unreachable!()
    }

    pub fn stop_if_idle(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(server) = guard.as_ref() {
            if server.last_used.elapsed() >= IDLE_SHUTDOWN_TIMEOUT {
                *guard = None;
            }
        }
    }

    pub fn stop(&self) {
        *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn normalize_whisper_language(language: &str) -> &str {
    let trimmed = language.trim();
    if trimmed.is_empty() {
        "auto"
    } else {
        trimmed
    }
}

fn pick_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn recommended_threads(backend: BackendMode) -> usize {
    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4);
    match backend {
        // When Metal/CUDA handles inference, reserve host cores for live audio and macOS UI.
        BackendMode::Cpu => cpus.saturating_sub(2).clamp(2, 6),
        BackendMode::Auto | BackendMode::Cuda | BackendMode::Metal => (cpus / 2).clamp(2, 4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_whisper_language_with_auto_default() {
        assert_eq!(normalize_whisper_language(""), "auto");
        assert_eq!(normalize_whisper_language("   "), "auto");
        assert_eq!(normalize_whisper_language("auto"), "auto");
        assert_eq!(normalize_whisper_language("ru"), "ru");
        assert_eq!(normalize_whisper_language(" en "), "en");
    }

    #[test]
    fn keeps_recommended_threads_bounded() {
        assert!((2..=4).contains(&recommended_threads(BackendMode::Auto)));
        assert!((2..=4).contains(&recommended_threads(BackendMode::Metal)));
        assert!((2..=6).contains(&recommended_threads(BackendMode::Cpu)));
    }

    #[test]
    fn parses_verbose_json_segments_and_fallback_text() {
        let json = r#"{"text":"hello world","segments":[{"start":0.12,"end":1.45,"text":" hello ","no_speech_prob":0.04}]}"#;
        let segs = parse_verbose_json(json).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_ms, 120);
        assert_eq!(segs[0].end_ms, 1450);
        assert_eq!(segs[0].text, "hello");

        let fallback = parse_verbose_json(r#"{"text":"fallback only"}"#).unwrap();
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].text, "fallback only");
    }

    #[cfg(unix)]
    #[test]
    fn private_log_dir_and_file_enforce_0700_and_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = create_private_log_dir().unwrap();
        let dir_meta = fs::symlink_metadata(&dir).unwrap();
        assert_eq!(dir_meta.permissions().mode() & 0o777, 0o700);
        let (log_path, _file) = create_private_log_file(&dir).unwrap();
        let file_meta = fs::symlink_metadata(&log_path).unwrap();
        assert_eq!(file_meta.permissions().mode() & 0o777, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manager_stop_and_stop_if_idle_tolerate_poisoned_mutex() {
        let mgr = WhisperServerManager::new();
        let inner = Arc::clone(&mgr.inner);
        let _ = std::thread::spawn(move || {
            let _g = inner.lock().unwrap();
            panic!("poison");
        })
        .join();
        mgr.stop_if_idle();
        mgr.stop();
    }
}

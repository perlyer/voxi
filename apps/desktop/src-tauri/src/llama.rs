use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use voxi_whisper::BackendMode;

const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(250);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(45);
const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const LOG_TAIL_MAX_BYTES: u64 = 16 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LlamaCatalogModel {
    pub id: &'static str,
    pub name: &'static str,
    pub filename: &'static str,
    pub url: &'static str,
    #[serde(skip_serializing)]
    pub sha256: &'static str,
    pub size_mb: u64,
    pub summary: &'static str,
}

pub const LLAMA_CATALOG: &[LlamaCatalogModel] = &[
    LlamaCatalogModel {
        id: "qwen3_4b",
        name: "Qwen3 4B (Q4_K_M)",
        filename: "Qwen3-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/bc640142c66e1fdd12af0bd68f40445458f3869b/Qwen3-4B-Q4_K_M.gguf",
        sha256: "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
        size_mb: 2381,
        summary: "Быстрая и компактная модель (RU / EN)",
    },
    LlamaCatalogModel {
        id: "qwen3_8b",
        name: "Qwen3 8B (Q4_K_M)",
        filename: "Qwen3-8B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/7c41481f57cb95916b40956ab2f0b139b296d974/Qwen3-8B-Q4_K_M.gguf",
        sha256: "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785",
        size_mb: 4794,
        summary: "Высокое качество анализа длинных созвонов",
    },
    LlamaCatalogModel {
        id: "gemma3_4b",
        name: "Gemma 3 4B IT (Q4_K_M)",
        filename: "google_gemma-3-4b-it-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF/resolve/71506238f970075ca85125cd749c28b1b0eee84e/google_gemma-3-4b-it-Q4_K_M.gguf",
        sha256: "4996030242583a40aa151ff93f49ed787ac8c25e4120c3ae4588b2e2a7d1ae94",
        size_mb: 2374,
        summary: "Компактная мультиязычная модель от Google",
    },
];

pub fn catalog_for_lang(ui_language: &str) -> Vec<LlamaCatalogModel> {
    if !ui_language.eq_ignore_ascii_case("en") {
        return LLAMA_CATALOG.to_vec();
    }
    LLAMA_CATALOG
        .iter()
        .cloned()
        .map(|mut item| {
            item.summary = match item.id {
                "qwen3_4b" => "Fast and compact local model (RU / EN)",
                "qwen3_8b" => "High-quality analysis for long calls",
                "gemma3_4b" => "Compact multilingual model from Google",
                _ => item.summary,
            };
            item
        })
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InstalledGgufModel {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LlamaStatusView {
    pub server_found: bool,
    pub server_path: Option<String>,
    pub running: bool,
    pub active_model_path: Option<String>,
    pub active_model_name: Option<String>,
    pub base_url: Option<String>,
    pub installed_models: Vec<InstalledGgufModel>,
    pub catalog: Vec<LlamaCatalogModel>,
    pub last_error: Option<String>,
}

struct RunningLlama {
    model_path: PathBuf,
    base_url: String,
    child: Child,
}

impl Drop for RunningLlama {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct LlamaManagerState {
    running: Option<RunningLlama>,
    last_error: Option<String>,
}

#[derive(Default)]
pub struct LlamaServerManager {
    state: Mutex<LlamaManagerState>,
    start_lock: Mutex<()>,
    stop_generation: AtomicU64,
    permanently_shut_down: AtomicBool,
}

impl LlamaServerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_with_data_root(
        &self,
        data_root: &Path,
        server_path: &Path,
        model_path: &Path,
        backend: BackendMode,
    ) -> Result<String, String> {
        if self.permanently_shut_down.load(Ordering::Acquire) {
            return Err("llama-server is shutting down".to_owned());
        }
        let log_path = data_root.join("llama").join("llama-server.log");
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let start_gen = self.stop_generation.load(Ordering::Acquire);
        self.start_inner(server_path, model_path, backend, log_path, start_gen)
    }

    fn is_start_canceled(&self, start_gen: u64) -> bool {
        self.permanently_shut_down.load(Ordering::Acquire)
            || self.stop_generation.load(Ordering::Acquire) != start_gen
    }

    fn start_inner(
        &self,
        server_path: &Path,
        model_path: &Path,
        backend: BackendMode,
        log_path: PathBuf,
        start_gen: u64,
    ) -> Result<String, String> {
        if !server_path.is_file() {
            return Err(format!(
                "llama-server binary not found at {}",
                server_path.display()
            ));
        }
        if !model_path.is_file() {
            return Err(format!("GGUF model not found at {}", model_path.display()));
        }

        let _start_guard = self.start_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_start_canceled(start_gen) {
            return Err("llama-server startup canceled".to_owned());
        }

        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.last_error = None;
            if let Some(active) = guard.running.as_mut() {
                let alive = matches!(active.child.try_wait(), Ok(None));
                if alive && active.model_path == model_path {
                    return Ok(active.base_url.clone());
                }
                guard.running = None;
            }
        }

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|e| e.to_string())?;

        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let stderr_cfg = File::create(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        let port = pick_free_port().map_err(|e| format!("Failed to pick llama port: {e}"))?;
        let mut cmd = Command::new(server_path);
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-m")
            .arg(model_path)
            .arg("-c")
            .arg("16384")
            .arg("--jinja")
            .arg("-ngl")
            .arg(if backend == BackendMode::Cpu {
                "0"
            } else {
                "99"
            })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_cfg);

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let msg = format!("Failed to start llama-server: {err}");
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last_error = Some(msg.clone());
                return Err(msg);
            }
        };

        let health_url = format!("http://127.0.0.1:{port}/health");
        let base_url = format!("http://127.0.0.1:{port}/v1");

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while Instant::now() < deadline {
            if self.is_start_canceled(start_gen) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("llama-server startup canceled".to_owned());
            }
            if let Ok(Some(exit)) = child.try_wait() {
                let tail = read_log_tail(&log_path);
                let msg = if tail.is_empty() {
                    format!("llama-server exited during startup ({exit})")
                } else {
                    format!("llama-server exited during startup ({exit}): {tail}")
                };
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last_error = Some(msg.clone());
                return Err(msg);
            }
            if let Ok(resp) = client.get(&health_url).send() {
                if resp.status().is_success() {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if self.is_start_canceled(start_gen) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("llama-server startup canceled".to_owned());
                    }
                    guard.running = Some(RunningLlama {
                        model_path: model_path.to_path_buf(),
                        base_url: base_url.clone(),
                        child,
                    });
                    guard.last_error = None;
                    return Ok(base_url);
                }
            }
            thread::sleep(HEALTH_POLL_INTERVAL);
        }

        let _ = child.kill();
        let _ = child.wait();
        let tail = read_log_tail(&log_path);
        let msg = if tail.is_empty() {
            "Timed out waiting for llama-server /health".to_owned()
        } else {
            format!("Timed out waiting for llama-server /health: {tail}")
        };
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_error = Some(msg.clone());
        Err(msg)
    }

    pub fn stop(&self) {
        self.stop_generation.fetch_add(1, Ordering::AcqRel);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.running = None;
        guard.last_error = None;
    }

    pub fn shutdown(&self) {
        self.permanently_shut_down.store(true, Ordering::Release);
        self.stop();
        // Wait for any in-flight start_inner to observe permanent shutdown and kill its child.
        let _start_guard = self.start_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.running = None;
    }

    pub fn running_base_url_for(&self, expected_model: &Path) -> Option<String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let active = guard.running.as_mut()?;
        match active.child.try_wait() {
            Ok(None) if active.model_path == expected_model => Some(active.base_url.clone()),
            Ok(None) => None,
            _ => {
                guard.running = None;
                None
            }
        }
    }

    pub fn status(
        &self,
        data_root: &Path,
        extra_gguf: Option<&str>,
        server_path: Option<&Path>,
        ui_language: &str,
    ) -> LlamaStatusView {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = guard.running.as_mut() {
            match active.child.try_wait() {
                Ok(None) => {}
                Ok(Some(code)) => {
                    guard.last_error = Some(format!("llama-server stopped unexpectedly ({code})"));
                    guard.running = None;
                }
                Err(err) => {
                    guard.last_error = Some(format!("llama-server status check failed: {err}"));
                    guard.running = None;
                }
            }
        }

        let (running, active_model_path, active_model_name, base_url) = match &guard.running {
            Some(active) => {
                let name = active
                    .model_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_owned);
                (
                    true,
                    Some(active.model_path.to_string_lossy().into_owned()),
                    name,
                    Some(active.base_url.clone()),
                )
            }
            None => (false, None, None, None),
        };

        LlamaStatusView {
            server_found: server_path.is_some(),
            server_path: server_path.map(|p| p.to_string_lossy().into_owned()),
            running,
            active_model_path,
            active_model_name,
            base_url,
            installed_models: list_installed_gguf_models(data_root, extra_gguf),
            catalog: catalog_for_lang(ui_language),
            last_error: guard.last_error.clone(),
        }
    }
}

pub fn llama_models_dir(data_root: &Path) -> PathBuf {
    data_root.join("llama").join("models")
}

pub fn find_llama_server_binary(data_root: &Path) -> Option<PathBuf> {
    let bin = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };

    let local_bin = data_root.join("llama").join(bin);
    if local_bin.is_file() {
        return Some(local_bin);
    }

    for candidate in [
        "/opt/homebrew/bin/llama-server",
        "/usr/local/bin/llama-server",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub fn list_installed_gguf_models(
    data_root: &Path,
    extra_path: Option<&str>,
) -> Vec<InstalledGgufModel> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    let dir = llama_models_dir(data_root);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_valid_gguf(&path) {
                let canon = path.to_string_lossy().into_owned();
                if seen.insert(canon.clone()) {
                    let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("model")
                        .to_owned();
                    items.push(InstalledGgufModel {
                        name,
                        path: canon,
                        size_bytes,
                    });
                }
            }
        }
    }

    if let Some(raw) = extra_path.map(str::trim).filter(|s| !s.is_empty()) {
        let extra = PathBuf::from(raw);
        if is_valid_gguf(&extra) {
            let canon = extra.to_string_lossy().into_owned();
            if seen.insert(canon.clone()) {
                let size_bytes = fs::metadata(&extra).map(|m| m.len()).unwrap_or(0);
                let name = extra
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("custom-gguf")
                    .to_owned();
                items.push(InstalledGgufModel {
                    name,
                    path: canon,
                    size_bytes,
                });
            }
        }
    }

    items.sort_by_key(|a| a.name.to_lowercase());
    items
}

fn is_allowed_llama_host(host: &str) -> bool {
    let hl = host.to_ascii_lowercase();
    hl == "huggingface.co" || hl.ends_with(".huggingface.co") || hl.ends_with(".hf.co")
}

fn llama_download_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects while downloading GGUF model");
        }
        let url = attempt.url();
        let host_ok = url.host_str().is_some_and(is_allowed_llama_host);
        if url.scheme() == "https" && host_ok {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to untrusted GGUF host")
        }
    })
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected_hex)
}

pub fn download_gguf_model<F>(
    data_root: &Path,
    model_id: &str,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let entry = LLAMA_CATALOG
        .iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Unknown GGUF model id: {model_id}"))?;

    let dir = llama_models_dir(data_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create GGUF directory: {e}"))?;
    let final_path = dir.join(entry.filename);
    if final_path.is_file()
        && is_valid_gguf(&final_path)
        && verify_file_sha256(&final_path, entry.sha256)
    {
        let len = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
        on_progress(len, len);
        return Ok(final_path);
    }

    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(1800))
        .redirect(llama_download_redirect_policy())
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let mut resp = client
        .get(entry.url)
        .send()
        .map_err(|e| format!("Failed to download {}: {e}", entry.name))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Failed to download {}: HTTP {}",
            entry.name,
            resp.status()
        ));
    }

    let expected_len = resp.content_length();
    let total_bytes = expected_len.unwrap_or_else(|| entry.size_mb * 1024 * 1024);
    let tmp_path = dir.join(format!("{}.tmp", entry.filename));
    let mut file = File::create(&tmp_path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    let mut received: u64 = 0;
    let mut last_emit = Instant::now();
    let mut header = [0u8; 4];
    let mut header_len = 0usize;

    loop {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err("Download canceled".to_owned());
        }
        let n = match resp.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Download interrupted: {e}"));
            }
        };
        if n == 0 {
            break;
        }
        if header_len < 4 {
            let take = (4 - header_len).min(n);
            header[header_len..header_len + take].copy_from_slice(&buf[..take]);
            header_len += take;
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(e.to_string());
        }
        hasher.update(&buf[..n]);
        received = received.saturating_add(n as u64);
        if last_emit.elapsed() >= Duration::from_millis(120) {
            on_progress(received, total_bytes.max(received));
            last_emit = Instant::now();
        }
    }

    if let Some(expected) = expected_len {
        if received != expected {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Incomplete GGUF download: received {received} of {expected} bytes"
            ));
        }
    }
    if header_len < 4 || &header != b"GGUF" {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err("Downloaded file is not a valid GGUF archive".to_owned());
    }
    let actual_sha = format!("{:x}", hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(entry.sha256) {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "SHA-256 verification failed for {} (expected {}, got {actual_sha})",
            entry.name, entry.sha256
        ));
    }

    let sync_res = file.sync_all();
    drop(file);
    sync_res.map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    on_progress(received, total_bytes.max(received));
    fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    Ok(final_path)
}

fn read_log_tail(path: &Path) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len > LOG_TAIL_MAX_BYTES {
        let _ = file.seek(SeekFrom::Start(len - LOG_TAIL_MAX_BYTES));
    }
    let mut raw = Vec::new();
    if file.take(LOG_TAIL_MAX_BYTES).read_to_end(&mut raw).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&raw);
    let lines: Vec<&str> = text
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .collect();
    lines
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .take(220)
        .collect()
}

fn is_valid_gguf(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        && voxi_whisper::is_valid_gguf_file(path)
}

fn pick_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_installed_gguf_scanning_work_cleanly() {
        assert_eq!(LLAMA_CATALOG.len(), 3);
        for item in LLAMA_CATALOG {
            assert!(item.url.starts_with("https://huggingface.co/"));
            assert!(!item.url.contains("/resolve/main/"));
            assert_eq!(item.sha256.len(), 64);
            assert!(item.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(item.filename.ends_with(".gguf"));
        }
        assert!(is_allowed_llama_host("huggingface.co"));
        assert!(is_allowed_llama_host("cdn-lfs-us-1.hf.co"));
        assert!(!is_allowed_llama_host("evil.example.com"));

        let en_catalog = catalog_for_lang("en");
        assert!(en_catalog.iter().all(|m| m.summary.is_ascii()));

        let tmp = tempfile::tempdir().unwrap();
        let models_dir = llama_models_dir(tmp.path());
        fs::create_dir_all(&models_dir).unwrap();
        let mut fake_gguf = vec![0u8; 32];
        fake_gguf[..4].copy_from_slice(b"GGUF");
        fake_gguf[4..8].copy_from_slice(&3u32.to_le_bytes());
        fs::write(models_dir.join("Qwen3-4B-Q4_K_M.gguf"), &fake_gguf).unwrap();
        fs::write(models_dir.join("notes.txt"), b"ignored").unwrap();

        let extra = tmp.path().join("custom.gguf");
        fs::write(&extra, &fake_gguf).unwrap();

        let listed = list_installed_gguf_models(tmp.path(), Some(extra.to_str().unwrap()));
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "custom");
        assert_eq!(listed[1].name, "Qwen3-4B-Q4_K_M");

        let mgr = LlamaServerManager::new();
        mgr.stop();
        assert!(mgr.running_base_url_for(&extra).is_none());
        let st = mgr.status(tmp.path(), None, None, "en");
        assert!(!st.running);
        assert_eq!(st.installed_models.len(), 1);
        assert!(st.catalog.iter().all(|m| m.summary.is_ascii()));

        mgr.shutdown();
        let err = mgr
            .start_with_data_root(tmp.path(), &extra, &extra, BackendMode::Cpu)
            .unwrap_err();
        assert!(err.contains("shutting down"));

        let big_log = tmp.path().join("big.log");
        let mut content = "x".repeat(32 * 1024);
        content.push_str("\nline-a\nline-b\nfinal-error-line\n");
        fs::write(&big_log, content).unwrap();
        let tail = read_log_tail(&big_log);
        assert!(tail.contains("final-error-line"));
        assert!(tail.len() <= 220);
    }
}

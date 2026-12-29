use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::Value;

use crate::ai_types::{
    resolve_ai_runtime, AiConnectionCheck, AiProvider, AiSettings, CancelSignal, LocalAiProbe,
};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(8);
pub(super) const INFERENCE_TIMEOUT: Duration = Duration::from_secs(180);
const AI_LOG_MAX_BYTES: u64 = 256 * 1024;

pub fn is_apple_intelligence_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        voxi_capture_macos::apple_intelligence_available()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub(super) fn call_apple_intelligence(
    system_prompt: &str,
    messages: &[Value],
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let mut user_parts = Vec::new();
        for msg in messages {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
            if let Some(content) = msg.get("content").and_then(Value::as_str) {
                if role == "user" {
                    user_parts.push(content.to_owned());
                } else {
                    user_parts.push(format!("[{role}]\n{content}"));
                }
            }
        }
        let prompt = user_parts.join("\n\n");
        voxi_capture_macos::apple_intelligence_generate(system_prompt, &prompt)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (system_prompt, messages);
        Err("Apple Intelligence is only available on Apple Silicon macOS 26+".to_owned())
    }
}

pub(crate) fn append_ai_log(log_path: Option<&Path>, entry: &str) {
    static LOG_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let Some(path) = log_path else {
        return;
    };
    let _guard = LOG_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= AI_LOG_MAX_BYTES {
            if let Ok(existing) = fs::read_to_string(path) {
                let tail: Vec<&str> = existing.lines().rev().take(120).collect();
                let kept: String = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
                let _ = crate::storage_io::write_file_atomic(path, format!("{kept}\n").as_bytes());
            }
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut open_opts = OpenOptions::new();
    open_opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(0o600);
    }
    if let Ok(mut file) = open_opts.open(path) {
        crate::storage_io::set_private_file_permissions(path);
        let sanitized = entry.replace(['\r', '\n'], " ");
        let _ = writeln!(file, "[{secs}] {sanitized}");
    }
}

pub fn probe_local_servers() -> Vec<LocalAiProbe> {
    const TARGETS: &[(&str, &str)] = &[
        ("ollama", "http://127.0.0.1:11434/v1"),
        ("lm_studio", "http://127.0.0.1:1234/v1"),
        ("llama_server", "http://127.0.0.1:8080/v1"),
        ("vllm", "http://127.0.0.1:8000/v1"),
    ];

    thread::scope(|scope| {
        let handles: Vec<_> = TARGETS
            .iter()
            .map(|(id, base_url)| {
                scope.spawn(move || {
                    let client = Client::builder()
                        .connect_timeout(Duration::from_millis(450))
                        .timeout(Duration::from_millis(900))
                        .build()
                        .ok();
                    let Some(client) = client else {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    };
                    let url = format!("{base_url}/models");
                    let Ok(resp) = client.get(&url).header("connection", "close").send() else {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    };
                    if !resp.status().is_success() {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    }
                    let body = resp.text().unwrap_or_default();
                    let mut models: Vec<String> = serde_json::from_str::<ModelsListResponse>(&body)
                        .ok()
                        .and_then(|parsed| parsed.data)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|m| m.id)
                        .filter_map(|model_id| normalize_listed_model_id(&model_id))
                        .collect();
                    models.sort();
                    models.dedup();
                    models.truncate(50);
                    LocalAiProbe {
                        id: (*id).to_owned(),
                        base_url: (*base_url).to_owned(),
                        available: true,
                        models,
                    }
                })
            })
            .collect();

        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

#[derive(Deserialize)]
struct ModelsListResponse {
    data: Option<Vec<ModelEntry>>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: Option<String>,
}

/// Shared HTTPS-or-localhost URL validator for webhooks, remote ICS feeds, and endpoints.
pub(crate) fn validate_https_or_local_url(
    raw: &str,
    label: &str,
    allow_credentials: bool,
) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} URL is empty"));
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid {label} URL: {e}"))?;
    if !allow_credentials && (!parsed.username().is_empty() || parsed.password().is_some()) {
        return Err(format!("{label} URL must not embed credentials"));
    }
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if crate::ai_types::is_local_url(trimmed) => Ok(parsed),
        "http" => Err(format!(
            "{label} URLs must use https:// (http:// is allowed only for localhost)"
        )),
        other => Err(format!("Unsupported {label} URL scheme: {other}")),
    }
}

/// Shared redirect policy enforcing HTTPS and a host allowlist across up to `max_hops` redirects.
pub(crate) fn https_host_allowlist_redirect_policy(
    max_hops: usize,
    label: &'static str,
    is_allowed_host: fn(&str) -> bool,
) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_hops {
            return attempt.error(format!("Too many redirects while downloading {label}"));
        }
        let url = attempt.url();
        let host_ok = url.host_str().is_some_and(is_allowed_host);
        if url.scheme() == "https" && host_ok {
            attempt.follow()
        } else {
            attempt.error(format!("Blocked redirect to untrusted {label} host"))
        }
    })
}

pub(super) fn is_safe_ai_redirect(origin: &reqwest::Url, target: &reqwest::Url) -> bool {
    if origin.scheme() == "https" && target.scheme() != "https" {
        return false;
    }
    let same_host = origin
        .host_str()
        .zip(target.host_str())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    let same_port = origin.port_or_known_default() == target.port_or_known_default();
    same_host && same_port
}

pub(crate) fn ai_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects from AI endpoint");
        }
        let Some(origin) = attempt.previous().first() else {
            return attempt.stop();
        };
        if is_safe_ai_redirect(origin, attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("Blocked cross-origin or protocol-downgrade redirect from AI endpoint")
        }
    })
}

pub(crate) fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(ai_redirect_policy())
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
}

pub(crate) fn build_async_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(ai_redirect_policy())
        .build()
        .map_err(|e| format!("Failed to initialize async HTTP client: {e}"))
}

pub(super) fn run_async_with_cancel<T, F>(
    cancel: Option<&CancelSignal>,
    fut: F,
) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    if cancel.is_some_and(CancelSignal::is_canceled) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }
    let wrapped = async move {
        if let Some(sig) = cancel {
            tokio::select! {
                biased;
                _ = sig.cancelled() => Err("AI_ANALYSIS_CANCELED".to_owned()),
                res = fut => res,
            }
        } else {
            fut.await
        }
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.block_on(wrapped)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to build async runtime: {e}"))?;
        rt.block_on(wrapped)
    }
}

pub(super) fn is_openai_reasoning_model(base_url: &str, model: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    let is_openai_host = parsed.host_str().is_some_and(|h| {
        let hl = h.to_ascii_lowercase();
        hl == "api.openai.com" || hl.ends_with(".openai.com") || hl.ends_with(".openai.azure.com")
    });
    if !is_openai_host {
        return false;
    }
    let m = model.trim().to_ascii_lowercase();
    let short = m.rsplit('/').next().unwrap_or(&m);
    short == "o1"
        || short.starts_with("o1-")
        || short == "o3"
        || short.starts_with("o3-")
        || short == "o4"
        || short.starts_with("o4-")
        || short == "gpt-5"
        || short.starts_with("gpt-5-")
        || short.starts_with("gpt-5.")
}

pub fn is_anthropic_url(base_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    parsed.host_str().is_some_and(|h| {
        let hl = h.to_ascii_lowercase();
        hl == "api.anthropic.com" || hl.ends_with(".anthropic.com")
    })
}

pub(super) fn normalize_listed_model_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

pub fn test_connection(settings: &AiSettings) -> AiConnectionCheck {
    if settings.provider == AiProvider::AppleIntelligence {
        return if is_apple_intelligence_available() {
            AiConnectionCheck {
                ok: true,
                message: "Apple Intelligence (on-device Foundation Models) is ready.".to_owned(),
                models: vec!["apple-intelligence".to_owned()],
            }
        } else {
            AiConnectionCheck {
                ok: false,
                message: "Apple Intelligence requires Apple Silicon macOS 26+ with Apple Intelligence enabled in System Settings.".to_owned(),
                models: Vec::new(),
            }
        };
    }

    let runtime = match resolve_ai_runtime(settings, false, false) {
        Ok(r) => r,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            };
        }
    };
    let base_url = runtime.base_url;
    let api_key = runtime.api_key;

    let client = match build_client(CONNECTION_TIMEOUT) {
        Ok(c) => c,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            }
        }
    };

    let url = format!("{base_url}/models");
    let mut req = client.get(&url).header("connection", "close");
    let key = api_key.as_str();
    if is_anthropic_url(&base_url) {
        req = req.header("anthropic-version", "2023-06-01");
        if !key.is_empty() {
            req = req.header("x-api-key", key);
        }
    } else if !key.is_empty() {
        req = req.bearer_auth(key);
    }

    let resp = match req.send() {
        Ok(r) => r,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: format!("Connection failed: {err}"),
                models: Vec::new(),
            }
        }
    };

    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let preview: String = body.chars().take(180).collect();
        return AiConnectionCheck {
            ok: false,
            message: if preview.trim().is_empty() {
                format!("Server returned HTTP {status}")
            } else {
                format!("HTTP {status}: {}", preview.trim())
            },
            models: Vec::new(),
        };
    }

    let mut models: Vec<String> = serde_json::from_str::<ModelsListResponse>(&body)
        .ok()
        .and_then(|parsed| parsed.data)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| m.id)
        .filter_map(|id| normalize_listed_model_id(&id))
        .collect();
    models.sort();
    models.dedup();
    models.truncate(200);

    let msg = if models.is_empty() {
        "Connected (no models listed)".to_owned()
    } else {
        format!("Connected ({} models available)", models.len())
    };
    AiConnectionCheck {
        ok: true,
        message: msg,
        models,
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(super) async fn send_post_with_transient_retries(
    client: &reqwest::Client,
    url: &str,
    body: &Value,
    headers: &[(&str, &str)],
    bearer_token: Option<&str>,
    cancel: Option<&CancelSignal>,
) -> Result<(reqwest::StatusCode, String), String> {
    let delays_ms = [1_000_u64, 2_500_u64];
    for retry_idx in 0..=delays_ms.len() {
        if cancel.is_some_and(CancelSignal::is_canceled) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        let mut req = client.post(url);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(token) = bearer_token.filter(|s| !s.is_empty()) {
            req = req.bearer_auth(token);
        }
        let send_res = req.json(body).send().await;
        match send_res {
            Ok(resp) => {
                let status = resp.status();
                let text = resp
                    .text()
                    .await
                    .map_err(|e| format!("Failed to read AI response: {e}"))?;
                let code = status.as_u16();
                let transient = matches!(code, 429 | 500 | 502 | 503 | 504);
                if transient && retry_idx < delays_ms.len() {
                    tokio::time::sleep(Duration::from_millis(delays_ms[retry_idx])).await;
                    continue;
                }
                return Ok((status, text));
            }
            Err(err) => {
                if retry_idx < delays_ms.len() {
                    tokio::time::sleep(Duration::from_millis(delays_ms[retry_idx])).await;
                    continue;
                }
                return Err(format!("AI request failed: {err}"));
            }
        }
    }
    Err("AI request failed after retries".to_owned())
}

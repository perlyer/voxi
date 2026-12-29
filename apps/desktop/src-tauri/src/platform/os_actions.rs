#[cfg(target_os = "macos")]
use std::process::Child;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn reveal_folder(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err("Target path is not a directory".to_owned());
    }

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg(path)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("file manager exited with status {status}"))
        }
    }

    #[cfg(windows)]
    {
        // explorer.exe frequently exits with status 1 even on success.
        Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let status = Command::new("xdg-open")
            .arg(path)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("file manager exited with status {status}"))
        }
    }
}

/// Prevents idle OS sleep while held (best-effort; automatically released on drop).
pub struct KeepAwakeGuard {
    #[cfg(target_os = "macos")]
    child: Option<Child>,
}

impl KeepAwakeGuard {
    pub fn acquire() -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            let pid = std::process::id().to_string();
            let child = Command::new("caffeinate")
                .args(["-i", "-w", &pid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            Some(Self { child: Some(child) })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Some(Self {})
        }
    }
}

impl Drop for KeepAwakeGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) fn macos_notification_args<'a>(title: &'a str, body: &'a str) -> [&'a str; 9] {
    [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 1 of argv) with title (item 2 of argv)",
        "-e",
        "end run",
        "--",
        body,
        title,
    ]
}

pub(super) fn linux_notification_args<'a>(title: &'a str, body: &'a str) -> [&'a str; 3] {
    ["--", title, body]
}

/// Fires a non-blocking native OS notification (best-effort) and reaps the child.
pub fn send_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        if voxi_capture_macos::send_native_notification(title, body) {
            return;
        }
        if let Ok(mut child) = Command::new("osascript")
            .args(macos_notification_args(title, body))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(mut child) = Command::new("notify-send")
            .args(linux_notification_args(title, body))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
    #[cfg(windows)]
    {
        let _ = (title, body);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = macos_notification_args;
    #[cfg(not(target_os = "linux"))]
    let _ = linux_notification_args;
}

pub fn open_permission_settings(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let uri = match kind {
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            "calendar" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        };
        let status = Command::new("open")
            .arg(uri)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("could not open System Settings".to_owned())
        }
    }
    #[cfg(windows)]
    {
        let uri = match kind {
            "microphone" => "ms-settings:privacy-microphone",
            _ => "ms-settings:sound",
        };
        let status = Command::new("cmd")
            .args(["/C", "start", "", uri])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("could not open Windows Settings".to_owned())
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = kind;
        Ok(())
    }
}

/// Scrubs user home directory prefixes from diagnostic strings.
pub fn redact_home_paths(input: &str) -> String {
    let mut out = input.to_owned();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var) {
            if !home.is_empty() {
                out = out.replace(&home, "~");
            }
        }
    }
    out
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Only http:// or https:// URLs can be opened".to_owned());
    }
    if trimmed.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '&' | '|' | '^' | '<' | '>' | '"' | '\'' | '`')
    }) {
        return Err("URL contains unsupported characters".to_owned());
    }

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(trimmed).status();

    #[cfg(windows)]
    let status = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", trimmed])
        .status();

    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(trimmed).status();

    let status = status.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("browser opener exited with status {status}"))
    }
}

/// Runs an optional user-provided executable script after transcription completes.
/// Writes JSON payload to stdin and enforces a 30-second timeout so it never hangs the app.
pub fn run_post_transcription_hook(
    data_root: &Path,
    custom_path: Option<&str>,
    payload_json: &str,
) -> Result<(), String> {
    let hook_path = match custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => data_root.join("hooks").join("transcription"),
    };
    if !hook_path.is_file() {
        return Err(format!("Hook script not found at {}", hook_path.display()));
    }

    let mut child = Command::new(&hook_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to spawn hook {}: {e}", hook_path.display()))?;

    if let Some(mut stdin) = child.stdin.take() {
        let payload = payload_json.as_bytes().to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&payload);
        });
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                return Err(format!("Hook exited with status {status}"));
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Hook timed out after 30s".to_owned());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Failed waiting for hook: {err}"));
            }
        }
    }
}

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|e| e.to_string())
}

pub fn copy_image_to_clipboard(width: usize, height: usize, rgba: Vec<u8>) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set_image(arboard::ImageData {
            width,
            height,
            bytes: std::borrow::Cow::Owned(rgba),
        })
        .map_err(|e| e.to_string())
}

/// Copies dictated text to the clipboard and optionally synthesizes Cmd+V / Ctrl+V.
/// Returns `Ok(true)` if synthetic paste succeeded, `Ok(false)` if left in clipboard as fallback.
pub fn paste_text_into_active_app(text: &str, auto_paste: bool) -> Result<bool, String> {
    let prev_text = arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok());
    copy_to_clipboard(text)?;
    if !auto_paste {
        return Ok(false);
    }

    let pasted = {
        #[cfg(target_os = "macos")]
        {
            Command::new("osascript")
                .args([
                    "-e",
                    "tell application \"System Events\" to keystroke \"v\" using command down",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
        #[cfg(target_os = "linux")]
        {
            Command::new("wtype")
                .args(["-M", "ctrl", "-k", "v", "-m", "ctrl"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
                || Command::new("xdotool")
                    .args(["key", "--clearmodifiers", "ctrl+v"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
        }
        #[cfg(windows)]
        {
            Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('^v')",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
    };

    if pasted {
        if let Some(prev) = prev_text {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(180));
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(prev);
                }
            });
        }
    }
    Ok(pasted)
}

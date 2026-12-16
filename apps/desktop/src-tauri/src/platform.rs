#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::process::CommandExt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Child;
use std::{
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

const GITHUB_LATEST_RELEASE_API: &str = "https://api.github.com/repos/perlyer/Voxi/releases/latest";
const GITHUB_RELEASES_PAGE: &str = "https://github.com/perlyer/Voxi/releases";
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub notes: Option<String>,
    pub error: Option<String>,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub sha256_url: Option<String>,
    pub can_auto_install: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct GithubLatestRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
    body: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
    #[serde(default)]
    assets: Vec<GithubReleaseAsset>,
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

/// Fires a non-blocking native OS notification (best-effort).
pub fn send_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 1 of argv) with title (item 2 of argv)",
                "-e",
                "end run",
                body,
                title,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send")
            .args([title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(windows)]
    {
        let _ = (title, body);
    }
}

pub fn open_permission_settings(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let uri = match kind {
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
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
            || matches!(c, '&' | '|' | '^' | '%' | '<' | '>' | '"' | '\'' | '`')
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

fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?.trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_triplet(current), parse_semver_triplet(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

fn empty_update_result(
    current_version: &str,
    latest_version: Option<String>,
    error: Option<String>,
) -> UpdateCheckResult {
    UpdateCheckResult {
        current_version: current_version.to_owned(),
        latest_version,
        update_available: false,
        release_url: GITHUB_RELEASES_PAGE.to_owned(),
        notes: None,
        error,
        download_url: None,
        asset_name: None,
        asset_size: None,
        sha256_url: None,
        can_auto_install: false,
    }
}

pub fn is_allowed_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://github.com/perlyer/voxi/")
        || lower.starts_with("https://objects.githubusercontent.com/")
}

pub fn parse_sha256_text(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?.trim().to_ascii_lowercase();
    if first.len() == 64 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(first)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn current_macos_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    for ancestor in exe.ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") && ancestor.is_dir() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

pub fn can_self_update_current_install() -> bool {
    #[cfg(target_os = "macos")]
    {
        current_macos_app_bundle().is_some()
    }
    #[cfg(windows)]
    {
        true
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("APPIMAGE").is_some()
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        false
    }
}

fn select_release_asset(
    assets: &[GithubReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<(String, String, Option<u64>, Option<String>)> {
    let valid: Vec<&GithubReleaseAsset> = assets
        .iter()
        .filter(|a| is_allowed_release_url(&a.browser_download_url))
        .collect();

    let pick_by = |pred: &dyn Fn(&str) -> bool| -> Option<&GithubReleaseAsset> {
        valid
            .iter()
            .copied()
            .find(|a| pred(&a.name.to_ascii_lowercase()))
    };

    let selected = match os {
        "macos" => {
            let arch_matches = |lower: &str| match arch {
                "aarch64" => lower.contains("aarch64") || lower.contains("arm64"),
                "x86_64" => lower.contains("x64") || lower.contains("x86_64"),
                _ => false,
            };
            pick_by(&|n| n.ends_with(".dmg") && arch_matches(n))
                .or_else(|| pick_by(&|n| n.ends_with(".dmg") && n.contains("universal")))
                .or_else(|| pick_by(&|n| n.ends_with(".dmg")))
        }
        "windows" => pick_by(&|n| n.ends_with("-setup.exe"))
            .or_else(|| pick_by(&|n| n.ends_with(".exe")))
            .or_else(|| pick_by(&|n| n.ends_with(".msi"))),
        "linux" => {
            let arch_matches = |lower: &str| match arch {
                "x86_64" => lower.contains("amd64") || lower.contains("x86_64"),
                "aarch64" => lower.contains("aarch64") || lower.contains("arm64"),
                _ => false,
            };
            pick_by(&|n| n.ends_with(".appimage") && arch_matches(n))
                .or_else(|| pick_by(&|n| n.ends_with(".appimage")))
        }
        _ => None,
    }?;

    let sha_name = format!("{}.sha256", selected.name);
    let sha256_url = valid
        .iter()
        .find(|a| a.name == sha_name)
        .map(|a| a.browser_download_url.clone());

    Some((
        selected.browser_download_url.clone(),
        selected.name.clone(),
        selected.size,
        sha256_url,
    ))
}

pub fn check_github_updates(current_version: &str) -> UpdateCheckResult {
    let user_agent = format!("voxi-desktop/{current_version}");
    let client = match Client::builder()
        .timeout(UPDATE_CHECK_TIMEOUT)
        .user_agent(user_agent)
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return empty_update_result(
                current_version,
                None,
                Some(format!("HTTP client init failed: {err}")),
            );
        }
    };

    let resp = match client
        .get(GITHUB_LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .header("connection", "close")
        .send()
    {
        Ok(r) => r,
        Err(err) => {
            return empty_update_result(
                current_version,
                None,
                Some(format!("Update check failed: {err}")),
            );
        }
    };

    let status = resp.status();
    if status.as_u16() == 404 {
        return empty_update_result(current_version, Some(current_version.to_owned()), None);
    }

    let body_text = resp.text().unwrap_or_default();
    if !status.is_success() {
        return empty_update_result(
            current_version,
            None,
            Some(format!("GitHub API returned HTTP {status}")),
        );
    }

    let parsed: GithubLatestRelease = match serde_json::from_str(&body_text) {
        Ok(r) => r,
        Err(err) => {
            return empty_update_result(
                current_version,
                None,
                Some(format!("Invalid release payload: {err}")),
            );
        }
    };

    if parsed.draft.unwrap_or(false) || parsed.prerelease.unwrap_or(false) {
        return empty_update_result(current_version, Some(current_version.to_owned()), None);
    }

    let raw_tag = parsed.tag_name.unwrap_or_default();
    let normalized_tag = raw_tag.trim().trim_start_matches(['v', 'V']).to_owned();
    let latest_version = if normalized_tag.is_empty() {
        None
    } else {
        Some(normalized_tag.clone())
    };
    let update_available = latest_version
        .as_deref()
        .is_some_and(|lat| is_newer_version(current_version, lat));
    let release_url = parsed
        .html_url
        .filter(|u| u.starts_with("https://"))
        .unwrap_or_else(|| GITHUB_RELEASES_PAGE.to_owned());
    let notes = parsed
        .body
        .map(|b| b.trim().chars().take(600).collect::<String>())
        .filter(|b| !b.is_empty());

    let (download_url, asset_name, asset_size, sha256_url) = if update_available {
        match select_release_asset(&parsed.assets, std::env::consts::OS, std::env::consts::ARCH) {
            Some((url, name, size, sha)) => (Some(url), Some(name), size, sha),
            None => (None, None, None, None),
        }
    } else {
        (None, None, None, None)
    };
    let can_auto_install =
        update_available && download_url.is_some() && can_self_update_current_install();

    UpdateCheckResult {
        current_version: current_version.to_owned(),
        latest_version,
        update_available,
        release_url,
        notes,
        error: None,
        download_url,
        asset_name,
        asset_size,
        sha256_url,
        can_auto_install,
    }
}

pub fn launch_staged_update(staged_file: &Path) -> Result<(), String> {
    if !staged_file.is_file() {
        return Err("Staged update file does not exist".to_owned());
    }

    #[cfg(target_os = "macos")]
    {
        let target_app = current_macos_app_bundle()
            .ok_or_else(|| "Self-update is only supported from a bundled Voxi.app".to_owned())?;
        let parent_dir = staged_file
            .parent()
            .ok_or_else(|| "Invalid staged update path".to_owned())?;
        let pid = std::process::id();
        let mount_dir = parent_dir.join(format!("mnt-{pid}"));
        let staged_dir = parent_dir.join(format!("staged-{pid}"));
        let _ = std::fs::remove_dir_all(&mount_dir);
        let _ = std::fs::remove_dir_all(&staged_dir);
        std::fs::create_dir_all(&mount_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&staged_dir).map_err(|e| e.to_string())?;

        let attach = Command::new("hdiutil")
            .arg("attach")
            .arg(staged_file)
            .args(["-nobrowse", "-readonly", "-mountpoint"])
            .arg(&mount_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed to launch hdiutil attach: {e}"))?;
        if !attach.status.success() {
            let _ = std::fs::remove_dir_all(&mount_dir);
            let _ = std::fs::remove_dir_all(&staged_dir);
            let stderr = String::from_utf8_lossy(&attach.stderr).trim().to_owned();
            return Err(format!("Failed to mount update DMG: {stderr}"));
        }

        let copy_res: Result<PathBuf, String> = (|| {
            let preferred = mount_dir.join("Voxi.app");
            let source_app = if preferred.is_dir() {
                preferred
            } else {
                std::fs::read_dir(&mount_dir)
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app") && p.is_dir())
                    .ok_or_else(|| "Mounted DMG does not contain an .app bundle".to_owned())?
            };
            let staged_app = staged_dir.join("Voxi.app");
            let ditto = Command::new("ditto")
                .arg(&source_app)
                .arg(&staged_app)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("Failed to run ditto: {e}"))?;
            if !ditto.status.success() {
                let stderr = String::from_utf8_lossy(&ditto.stderr).trim().to_owned();
                return Err(format!("Failed to extract Voxi.app from DMG: {stderr}"));
            }
            Ok(staged_app)
        })();

        let _ = Command::new("hdiutil")
            .arg("detach")
            .arg(&mount_dir)
            .arg("-force")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_dir_all(&mount_dir);

        let staged_app = match copy_res {
            Ok(path) => path,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&staged_dir);
                return Err(err);
            }
        };

        let _ = Command::new("xattr")
            .arg("-cr")
            .arg(&staged_app)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let script = concat!(
            "i=0; ",
            "while kill -0 \"$1\" 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done; ",
            "BACKUP=\"$2.voxi-backup\"; ",
            "rm -rf \"$BACKUP\"; ",
            "if mv \"$2\" \"$BACKUP\"; then ",
            "  if mv \"$3\" \"$2\"; then ",
            "    rm -rf \"$BACKUP\"; ",
            "  else ",
            "    mv \"$BACKUP\" \"$2\"; exit 1; ",
            "  fi; ",
            "else exit 1; fi; ",
            "xattr -cr \"$2\" 2>/dev/null || true; ",
            "open -n \"$2\"; ",
            "rm -rf \"$4\" \"$5\""
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(script)
            .arg("voxi-updater")
            .arg(pid.to_string())
            .arg(&target_app)
            .arg(&staged_app)
            .arg(staged_file)
            .arg(&staged_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.process_group(0);
        cmd.spawn()
            .map_err(|e| format!("Failed to spawn macOS updater helper: {e}"))?;
        Ok(())
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let ext = staged_file
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate current executable: {e}"))?;
        let file_str = staged_file.display().to_string();
        let exe_str = current_exe.display().to_string();
        let install_step = match ext.as_str() {
            "exe" => format!("\"{file_str}\" /S"),
            "msi" => format!("msiexec /i \"{file_str}\" /passive"),
            _ => return Err(format!("Unsupported Windows installer extension: .{ext}")),
        };
        let command =
            format!("ping -n 3 127.0.0.1 >nul & {install_step} & start \"\" \"{exe_str}\"");
        Command::new("cmd")
            .args(["/C", &command])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch Windows installer: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let appimage = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .ok_or_else(|| "Self-update on Linux is only supported from an AppImage".to_owned())?;
        let mut perms = std::fs::metadata(staged_file)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(staged_file, perms).map_err(|e| e.to_string())?;

        let pid = std::process::id();
        let script = concat!(
            "i=0; ",
            "while kill -0 \"$1\" 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done; ",
            "mv -f \"$2\" \"$3\" && exec \"$3\""
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(script)
            .arg("voxi-updater")
            .arg(pid.to_string())
            .arg(staged_file)
            .arg(&appimage)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.process_group(0);
        cmd.spawn()
            .map_err(|e| format!("Failed to spawn Linux AppImage updater: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = staged_file;
        Err("Self-update is not supported on this platform".to_owned())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_bluetooth: bool,
}

fn looks_like_bluetooth_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("airpods")
        || lower.contains("bluetooth")
        || lower.contains("hands-free")
        || lower.contains("headset")
        || lower.contains("buds")
        || lower.contains("wh-1000")
        || lower.contains("wf-1000")
        || lower.contains("bose")
        || lower.contains("jabra")
}

/// Returns true when running on a macOS laptop with the lid closed (clamshell mode).
pub fn is_clamshell_closed() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(out) = Command::new("ioreg")
            .args(["-r", "-k", "AppleClamshellState", "-d", "4"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().any(|line| {
            line.contains("AppleClamshellState") && line.to_lowercase().contains("= yes")
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Lists available OS audio input devices (microphones), flagging the system default and Bluetooth headsets.
pub fn list_audio_inputs() -> Vec<AudioInputDevice> {
    #[cfg(target_os = "macos")]
    {
        list_macos_audio_inputs()
    }
    #[cfg(target_os = "linux")]
    {
        let default_name = detect_default_microphone_name();
        let Ok(output) = Command::new("pactl")
            .args(["list", "short", "sources"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut cols = line.split('\t');
                let _idx = cols.next()?;
                let name = cols.next()?.trim();
                if name.is_empty() || name.ends_with(".monitor") {
                    return None;
                }
                Some(AudioInputDevice {
                    id: name.to_owned(),
                    name: name.to_owned(),
                    is_default: default_name.as_deref() == Some(name),
                    is_bluetooth: name.contains("bluez") || looks_like_bluetooth_name(name),
                })
            })
            .collect()
    }
    #[cfg(windows)]
    {
        // Lightweight PowerShell WMI query for active audio capture endpoints without extra crates.
        let Ok(output) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance Win32_SoundDevice | Where-Object { $_.Status -eq 'OK' } | Select-Object -ExpandProperty Name",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let mut devices = Vec::new();
        for (idx, line) in String::from_utf8_lossy(&output.stdout).lines().enumerate() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            devices.push(AudioInputDevice {
                id: name.to_owned(),
                name: name.to_owned(),
                is_default: idx == 0,
                is_bluetooth: looks_like_bluetooth_name(name),
            });
        }
        devices
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Vec::new()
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
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn hook {}: {e}", hook_path.display()))?;

    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(payload_json.as_bytes());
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
            Err(err) => return Err(format!("Failed waiting for hook: {err}")),
        }
    }
}

#[cfg(target_os = "macos")]
fn list_macos_audio_inputs() -> Vec<AudioInputDevice> {
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        m_selector: u32,
        m_scope: u32,
        m_element: u32,
    }

    #[repr(C)]
    struct AudioBufferListHeader {
        m_number_buffers: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyDataSize(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            out_data_size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }

    const K_SYS: u32 = 1;
    const K_DEVICES: u32 = 0x6465_7623; // 'dev#'
    const K_DEFAULT_IN: u32 = 0x6449_6e20; // 'dIn '
    const K_NAME: u32 = 0x6c6e_616d; // 'lnam'
    const K_UID: u32 = 0x7569_6420; // 'uid '
    const K_STREAM_CFG: u32 = 0x736c_6179; // 'slay'
    const K_TRANSPORT: u32 = 0x7472_616e; // 'tran'
    const K_SCOPE_GLOBAL: u32 = 0x676c_6f62; // 'glob'
    const K_SCOPE_INPUT: u32 = 0x696e_7074; // 'inpt'
    const K_TRANSPORT_BT: u32 = 0x626c_7565; // 'blue'
    const K_TRANSPORT_BTLE: u32 = 0x626c_6561; // 'blea'
    const K_UTF8: u32 = 0x0800_0100;

    let read_cf_string = |device_id: u32, selector: u32| -> Option<String> {
        let mut cf_str: *const c_void = std::ptr::null();
        let mut size = std::mem::size_of::<*const c_void>() as u32;
        let addr = AudioObjectPropertyAddress {
            m_selector: selector,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                (&mut cf_str as *mut *const c_void).cast(),
            )
        };
        if status != 0 || cf_str.is_null() {
            return None;
        }
        let mut buf = vec![0_u8; 512];
        let ok = unsafe {
            let converted =
                CFStringGetCString(cf_str, buf.as_mut_ptr().cast(), buf.len() as isize, K_UTF8);
            CFRelease(cf_str);
            converted != 0
        };
        if !ok {
            return None;
        }
        let s = unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
            .to_string_lossy()
            .trim()
            .to_owned();
        (!s.is_empty()).then_some(s)
    };

    let mut default_id: u32 = 0;
    let mut def_size = std::mem::size_of::<u32>() as u32;
    let def_addr = AudioObjectPropertyAddress {
        m_selector: K_DEFAULT_IN,
        m_scope: K_SCOPE_GLOBAL,
        m_element: 0,
    };
    unsafe {
        let _ = AudioObjectGetPropertyData(
            K_SYS,
            &def_addr,
            0,
            std::ptr::null(),
            &mut def_size,
            (&mut default_id as *mut u32).cast(),
        );
    }

    let dev_addr = AudioObjectPropertyAddress {
        m_selector: K_DEVICES,
        m_scope: K_SCOPE_GLOBAL,
        m_element: 0,
    };
    let mut data_size: u32 = 0;
    let size_status = unsafe {
        AudioObjectGetPropertyDataSize(K_SYS, &dev_addr, 0, std::ptr::null(), &mut data_size)
    };
    if size_status != 0 || data_size == 0 {
        return Vec::new();
    }
    let count = (data_size as usize) / std::mem::size_of::<u32>();
    let mut ids = vec![0_u32; count];
    let list_status = unsafe {
        AudioObjectGetPropertyData(
            K_SYS,
            &dev_addr,
            0,
            std::ptr::null(),
            &mut data_size,
            ids.as_mut_ptr().cast(),
        )
    };
    if list_status != 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    for id in ids {
        let cfg_addr = AudioObjectPropertyAddress {
            m_selector: K_STREAM_CFG,
            m_scope: K_SCOPE_INPUT,
            m_element: 0,
        };
        let mut cfg_size: u32 = 0;
        let ok_size = unsafe {
            AudioObjectGetPropertyDataSize(id, &cfg_addr, 0, std::ptr::null(), &mut cfg_size)
        };
        if ok_size != 0 || (cfg_size as usize) < std::mem::size_of::<AudioBufferListHeader>() {
            continue;
        }
        let mut cfg_buf = vec![0_u8; cfg_size as usize];
        let ok_cfg = unsafe {
            AudioObjectGetPropertyData(
                id,
                &cfg_addr,
                0,
                std::ptr::null(),
                &mut cfg_size,
                cfg_buf.as_mut_ptr().cast(),
            )
        };
        if ok_cfg != 0 {
            continue;
        }
        let num_buffers = u32::from_ne_bytes([cfg_buf[0], cfg_buf[1], cfg_buf[2], cfg_buf[3]]);
        if num_buffers == 0 {
            continue;
        }

        let Some(name) = read_cf_string(id, K_NAME) else {
            continue;
        };
        let uid = read_cf_string(id, K_UID).unwrap_or_else(|| name.clone());

        let mut transport: u32 = 0;
        let mut t_size = std::mem::size_of::<u32>() as u32;
        let t_addr = AudioObjectPropertyAddress {
            m_selector: K_TRANSPORT,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        unsafe {
            let _ = AudioObjectGetPropertyData(
                id,
                &t_addr,
                0,
                std::ptr::null(),
                &mut t_size,
                (&mut transport as *mut u32).cast(),
            );
        }
        let is_bluetooth = transport == K_TRANSPORT_BT
            || transport == K_TRANSPORT_BTLE
            || looks_like_bluetooth_name(&name);

        out.push(AudioInputDevice {
            id: uid,
            name,
            is_default: id == default_id,
            is_bluetooth,
        });
    }
    out
}

/// Returns the current OS default input microphone device name, if available.
pub fn detect_default_microphone_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        detect_macos_default_microphone_name()
    }
    #[cfg(target_os = "linux")]
    {
        let output = Command::new("pactl")
            .arg("get-default-source")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if name.is_empty() || name.ends_with(".monitor") {
            return None;
        }
        Some(name)
    }
    #[cfg(windows)]
    {
        None
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_default_microphone_name() -> Option<String> {
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        m_selector: u32,
        m_scope: u32,
        m_element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_INPUT_DEVICE: u32 = 0x6449_6e20; // 'dIn '
    const K_AUDIO_DEVICE_PROPERTY_DEVICE_NAME_CFSTRING: u32 = 0x6c6e_616d; // 'lnam'
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = 0x676c_6f62; // 'glob'
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
    const K_CFSTRING_ENCODING_UTF8: u32 = 0x0800_0100;

    let mut device_id: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let default_addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_INPUT_DEVICE,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };

    // SAFETY: Standard CoreAudio C API writing a 32-bit AudioObjectID into stack storage.
    let status = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &default_addr,
            0,
            std::ptr::null(),
            &mut size,
            (&mut device_id as *mut u32).cast(),
        )
    };
    if status != 0 || device_id == 0 {
        return None;
    }

    let mut cf_name: *const c_void = std::ptr::null();
    let mut name_size = std::mem::size_of::<*const c_void>() as u32;
    let name_addr = AudioObjectPropertyAddress {
        m_selector: K_AUDIO_DEVICE_PROPERTY_DEVICE_NAME_CFSTRING,
        m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };

    // SAFETY: CoreAudio retains and writes a CFStringRef pointer into `cf_name`, released below.
    let name_status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            &name_addr,
            0,
            std::ptr::null(),
            &mut name_size,
            (&mut cf_name as *mut *const c_void).cast(),
        )
    };
    if name_status != 0 || cf_name.is_null() {
        return None;
    }

    let mut buf = vec![0_u8; 512];
    // SAFETY: `cf_name` is a valid non-null CFStringRef and `buf` holds `buf.len()` writable bytes.
    let ok = unsafe {
        let converted = CFStringGetCString(
            cf_name,
            buf.as_mut_ptr().cast(),
            buf.len() as isize,
            K_CFSTRING_ENCODING_UTF8,
        );
        CFRelease(cf_name);
        converted != 0
    };
    if !ok {
        return None;
    }
    let name = unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
        .to_string_lossy()
        .trim()
        .to_owned();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_release_versions_cleanly() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.1.0", "invalid"));
    }

    #[test]
    fn rejects_non_http_external_urls() {
        assert!(open_external_url("javascript:alert(1)").is_err());
        assert!(open_external_url("file:///etc/passwd").is_err());
        assert!(open_external_url("https://example.com/?a=1&calc.exe").is_err());
        assert!(open_external_url("https://example.com/foo bar").is_err());
    }

    #[test]
    fn default_microphone_detection_never_panics() {
        let detected = detect_default_microphone_name();
        if let Some(name) = detected {
            assert!(!name.trim().is_empty());
        }
    }

    #[test]
    fn selects_platform_release_assets_and_validates_urls_and_hashes() {
        assert!(is_allowed_release_url(
            "https://github.com/perlyer/Voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg"
        ));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset-123/file"
        ));
        assert!(!is_allowed_release_url("https://evil.example.com/Voxi.dmg"));
        assert!(!is_allowed_release_url(
            "http://github.com/perlyer/Voxi/releases"
        ));

        assert_eq!(
            parse_sha256_text(
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF  Voxi.dmg\n"
            ),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned())
        );
        assert_eq!(parse_sha256_text("not-a-hash Voxi.dmg"), None);

        let assets = vec![
            GithubReleaseAsset {
                name: "Voxi_0.3.0_aarch64.dmg".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg"
                        .to_owned(),
                size: Some(25_000_000),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_aarch64.dmg.sha256".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg.sha256"
                        .to_owned(),
                size: Some(90),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_x64-setup.exe".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_x64-setup.exe"
                        .to_owned(),
                size: Some(30_000_000),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_amd64.AppImage".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_amd64.AppImage"
                        .to_owned(),
                size: Some(40_000_000),
            },
        ];

        let mac = select_release_asset(&assets, "macos", "aarch64").unwrap();
        assert_eq!(mac.1, "Voxi_0.3.0_aarch64.dmg");
        assert!(mac.3.unwrap().ends_with(".dmg.sha256"));

        let win = select_release_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(win.1, "Voxi_0.3.0_x64-setup.exe");

        let lin = select_release_asset(&assets, "linux", "x86_64").unwrap();
        assert_eq!(lin.1, "Voxi_0.3.0_amd64.AppImage");
    }
}

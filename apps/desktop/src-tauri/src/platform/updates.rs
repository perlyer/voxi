#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::{
    path::{Path, PathBuf},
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
pub(super) struct GithubReleaseAsset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
    pub(super) size: Option<u64>,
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
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "github.com" {
        let path_lower = parsed.path().to_ascii_lowercase();
        path_lower.starts_with("/perlyer/voxi/releases/")
    } else {
        false
    }
}

pub fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn release_download_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects while downloading update");
        }
        let url = attempt.url();
        let allowed_host = url.host_str().is_some_and(|h| {
            matches!(
                h.to_ascii_lowercase().as_str(),
                "github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        });
        if url.scheme() == "https" && allowed_host {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to untrusted update host")
        }
    })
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

pub(super) fn select_release_asset(
    assets: &[GithubReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<(String, String, Option<u64>, Option<String>)> {
    let valid: Vec<&GithubReleaseAsset> = assets
        .iter()
        .filter(|a| is_safe_asset_name(&a.name) && is_allowed_release_url(&a.browser_download_url))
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
    let can_auto_install = update_available
        && download_url.is_some()
        && sha256_url.is_some()
        && can_self_update_current_install();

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
        let target_parent = target_app
            .parent()
            .ok_or_else(|| "Invalid Voxi.app parent directory".to_owned())?;
        let pid = std::process::id();
        let probe_path = target_parent.join(format!(".voxi-update-probe-{pid}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe_path)
        {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe_path);
            }
            Err(err) => {
                return Err(format!(
                    "Cannot self-update because {} is not writable ({err}); move Voxi.app to a writable folder or install manually",
                    target_parent.display()
                ));
            }
        }
        let parent_dir = staged_file
            .parent()
            .ok_or_else(|| "Invalid staged update path".to_owned())?;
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
        let updater_log = parent_dir.join("updater.log");
        let stderr_cfg = std::fs::File::create(&updater_log)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());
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
            .stderr(stderr_cfg);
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
        let pid = std::process::id().to_string();
        let wait_parent = "$p = Get-Process -Id ([int]$env:VOXI_UPDATE_PID) -ErrorAction SilentlyContinue; if ($p) { $p.WaitForExit(30000) | Out-Null }; Start-Sleep -Milliseconds 300; ";
        let ps_script = match ext.as_str() {
            "exe" => format!(
                "{wait_parent}Start-Process -FilePath $env:VOXI_UPDATE_SRC -ArgumentList '/S' -Wait; Start-Process -FilePath $env:VOXI_UPDATE_DST"
            ),
            "msi" => format!(
                "{wait_parent}Start-Process -FilePath 'msiexec.exe' -ArgumentList @('/i', $env:VOXI_UPDATE_SRC, '/passive') -Wait; Start-Process -FilePath $env:VOXI_UPDATE_DST"
            ),
            _ => return Err(format!("Unsupported Windows installer extension: .{ext}")),
        };
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                ps_script.as_str(),
            ])
            .env("VOXI_UPDATE_PID", &pid)
            .env("VOXI_UPDATE_SRC", staged_file)
            .env("VOXI_UPDATE_DST", &current_exe)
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

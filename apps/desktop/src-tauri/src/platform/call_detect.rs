use std::process::{Command, Stdio};

use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DetectedCallSession {
    pub app_name: String,
    pub session_key: String,
}

const KNOWN_CALL_APPS: &[(&str, &str)] = &[
    ("zoom.us", "Zoom"),
    ("cpthost", "Zoom"),
    ("msteams", "Microsoft Teams"),
    ("microsoft teams", "Microsoft Teams"),
    ("discord", "Discord"),
    ("telegram", "Telegram"),
    ("slack", "Slack"),
    ("facetime", "FaceTime"),
    ("webex", "Webex"),
    ("yandex telemost", "Yandex Telemost"),
    ("telemost", "Telemost"),
    ("skype", "Skype"),
    ("google chrome", "Google Chrome"),
    ("arc", "Arc"),
    ("brave browser", "Brave"),
    ("safari", "Safari"),
    ("firefox", "Firefox"),
];

pub fn match_known_call_app(process_line: &str) -> Option<&'static str> {
    let lower = process_line.trim().to_lowercase();
    if lower.is_empty() || lower.contains("voxi") {
        return None;
    }
    for &(needle, label) in KNOWN_CALL_APPS {
        if lower.contains(needle) {
            return Some(label);
        }
    }
    None
}

pub fn is_app_ignored(app_name: &str, ignored_apps: &[String]) -> bool {
    let target = app_name.trim().to_lowercase();
    ignored_apps
        .iter()
        .any(|entry| !entry.trim().is_empty() && entry.trim().to_lowercase() == target)
}

/// Detects whether another application is actively capturing microphone audio right now.
/// Reads OS metadata only — never opens or records audio in the background.
pub fn detect_external_mic_session() -> Option<DetectedCallSession> {
    #[cfg(target_os = "macos")]
    {
        if !super::audio_devices::macos_core_audio::any_input_device_running() {
            return None;
        }
        let app_name = detect_macos_call_app().unwrap_or_else(|| "Active call".to_owned());
        let key = format!("macos:{}", app_name.to_lowercase());
        Some(DetectedCallSession {
            app_name,
            session_key: key,
        })
    }
    #[cfg(target_os = "linux")]
    {
        let output = Command::new("pactl")
            .args(["list", "source-outputs"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("application.name = ") {
                let name = rest.trim().trim_matches('"').trim();
                if name.is_empty() || name.to_lowercase().contains("voxi") {
                    continue;
                }
                return Some(DetectedCallSession {
                    app_name: name.to_owned(),
                    session_key: format!("linux:{}", name.to_lowercase()),
                });
            }
        }
        None
    }
    #[cfg(windows)]
    {
        detect_windows_mic_session()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_call_app() -> Option<String> {
    let out = Command::new("ps")
        .args(["-eo", "comm="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Prefer dedicated meeting apps over generic browsers when both are running.
    let mut browser_fallback: Option<String> = None;
    for line in text.lines() {
        if let Some(label) = match_known_call_app(line) {
            if matches!(
                label,
                "Google Chrome" | "Arc" | "Brave" | "Safari" | "Firefox"
            ) {
                if browser_fallback.is_none() {
                    browser_fallback = Some(label.to_owned());
                }
            } else {
                return Some(label.to_owned());
            }
        }
    }
    browser_fallback
}

#[cfg(windows)]
fn detect_windows_mic_session() -> Option<DetectedCallSession> {
    let out = Command::new("reg")
        .args([
            "query",
            r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone",
            "/s",
            "/v",
            "LastUsedTimeStop",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut current_key = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("HKEY_") {
            current_key = trimmed.to_owned();
        } else if trimmed.starts_with("LastUsedTimeStop") && trimmed.ends_with("0x0") {
            let segment = current_key
                .rsplit('\\')
                .next()
                .unwrap_or("Active call")
                .replace('#', "\\");
            let lower = segment.to_lowercase();
            if lower.contains("voxi") {
                continue;
            }
            let app_name = match_known_call_app(&segment)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    segment
                        .rsplit('\\')
                        .next()
                        .unwrap_or("Active call")
                        .trim_end_matches(".exe")
                        .to_owned()
                });
            return Some(DetectedCallSession {
                session_key: format!("win:{}", app_name.to_lowercase()),
                app_name,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_known_call_apps_and_ignores_voxi() {
        assert_eq!(
            match_known_call_app("/Applications/zoom.us.app/Contents/MacOS/zoom.us"),
            Some("Zoom")
        );
        assert_eq!(
            match_known_call_app("/Applications/Voxi.app/Contents/MacOS/Voxi"),
            None
        );
        assert_eq!(match_known_call_app("Discord Helper"), Some("Discord"));
        assert!(is_app_ignored("zoom", &["Zoom".to_owned()]));
        assert!(!is_app_ignored("Slack", &["Zoom".to_owned()]));
    }
}

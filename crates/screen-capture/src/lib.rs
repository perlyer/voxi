pub mod align;
pub mod backend;
pub mod diff;
pub mod ocr;
pub mod render;
pub mod session;

use serde::{Deserialize, Serialize};
use voxi_domain::TrackRole;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenCaptureMode {
    #[default]
    Off,
    Manual,
    Auto,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureScope {
    #[default]
    ActiveWindow,
    Display,
}

pub fn default_excluded_apps() -> Vec<String> {
    vec![
        "1Password",
        "Bitwarden",
        "KeePassXC",
        "Passwords",
        "Keychain Access",
        "Telegram",
        "Signal",
        "WhatsApp",
        "Messages",
        "Mail",
        "Voxi",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn default_max_dimension() -> u32 {
    2560
}

fn default_disk_budget_mb() -> u32 {
    500
}

fn default_filmstrip_retention_days() -> u16 {
    14
}

fn default_ocr_enabled() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenCaptureSettings {
    pub mode: ScreenCaptureMode,
    pub scope: CaptureScope,
    #[serde(default = "default_max_dimension")]
    pub max_dimension: u32,
    #[serde(default = "default_excluded_apps")]
    pub excluded_apps: Vec<String>,
    #[serde(default = "default_disk_budget_mb")]
    pub disk_budget_mb: u32,
    #[serde(default = "default_filmstrip_retention_days")]
    pub filmstrip_retention_days: u16,
    #[serde(default = "default_ocr_enabled")]
    pub ocr_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_link_ai: bool,
}

impl Default for ScreenCaptureSettings {
    fn default() -> Self {
        Self {
            mode: ScreenCaptureMode::Off,
            scope: CaptureScope::ActiveWindow,
            max_dimension: default_max_dimension(),
            excluded_apps: default_excluded_apps(),
            disk_budget_mb: default_disk_budget_mb(),
            filmstrip_retention_days: default_filmstrip_retention_days(),
            ocr_enabled: default_ocr_enabled(),
            auto_link_ai: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecordingScreenStatus {
    pub mode: ScreenCaptureMode,
    pub paused: bool,
    pub captured_count: u32,
    pub excluded_app_active: bool,
    pub last_capture_ms: Option<u64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VadSpeechMarker {
    pub role: TrackRole,
    pub timestamp_ms: u64,
}

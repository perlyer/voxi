use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::atomic::Ordering};

use serde::{Deserialize, Serialize};
use voxi_screen_capture::ScreenCaptureSettings;
use voxi_whisper::{AsrEngine, BackendMode, DiarizationProvider, DiarizationScope, ModelId};

use crate::{
    ai_types::AiSettings,
    storage_io::{default_true, ATOMIC_TEMP_SEQ, SETTINGS_FILE},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Live,
    PostCall,
}

fn default_unload_timeout_secs() -> u64 {
    300
}

fn default_shortcut_record() -> String {
    "CmdOrCtrl+Shift+0".to_owned()
}

fn default_shortcut_snap() -> String {
    "CmdOrCtrl+Shift+9".to_owned()
}

fn default_shortcut_annotate() -> String {
    "CmdOrCtrl+Shift+8".to_owned()
}

fn default_shortcut_pause_screen() -> String {
    "CmdOrCtrl+Shift+7".to_owned()
}

fn default_shortcut_dictation() -> String {
    "CmdOrCtrl+Shift+6".to_owned()
}

fn default_auto_brief_minutes() -> u32 {
    30
}

fn default_diarization_max_speakers() -> usize {
    4
}

fn default_dictation_hud_position() -> String {
    "bottom".to_owned()
}

fn default_diarization_threshold_pct() -> u8 {
    50
}

fn default_diarization_min_segment_ms() -> u64 {
    600
}

fn default_diarization_seg_model() -> String {
    "pyannote_seg_3_0_int8".to_owned()
}

fn default_diarization_emb_model() -> String {
    "3dspeaker_eres2net".to_owned()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiarizationSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub provider: DiarizationProvider,
    #[serde(default)]
    pub scope: DiarizationScope,
    #[serde(default)]
    pub min_speakers: usize,
    #[serde(default = "default_diarization_max_speakers")]
    pub max_speakers: usize,
    #[serde(default = "default_diarization_threshold_pct")]
    pub threshold_percent: u8,
    #[serde(default = "default_diarization_min_segment_ms")]
    pub min_segment_ms: u64,
    #[serde(default = "default_diarization_seg_model")]
    pub segmentation_model_id: String,
    #[serde(default = "default_diarization_emb_model")]
    pub embedding_model_id: String,
    #[serde(default)]
    pub custom_dir: Option<String>,
    #[serde(default)]
    pub custom_segmentation_path: Option<String>,
    #[serde(default)]
    pub custom_embedding_path: Option<String>,
    #[serde(default)]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub use_calendar_names: bool,
}

impl Default for DiarizationSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: DiarizationProvider::Builtin,
            scope: DiarizationScope::OtherOnly,
            min_speakers: 0,
            max_speakers: default_diarization_max_speakers(),
            threshold_percent: default_diarization_threshold_pct(),
            min_segment_ms: default_diarization_min_segment_ms(),
            segmentation_model_id: default_diarization_seg_model(),
            embedding_model_id: default_diarization_emb_model(),
            custom_dir: None,
            custom_segmentation_path: None,
            custom_embedding_path: None,
            endpoint_url: None,
            api_key: None,
            use_calendar_names: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarIcsSource {
    pub id: String,
    pub name: String,
    pub url_or_path: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for CalendarIcsSource {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url_or_path: String::new(),
            enabled: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub use_macos_eventkit: bool,
    #[serde(default)]
    pub selected_calendars: Vec<String>,
    #[serde(default)]
    pub ics_sources: Vec<CalendarIcsSource>,
    #[serde(default)]
    pub auto_brief_enabled: bool,
    #[serde(default = "default_auto_brief_minutes")]
    pub auto_brief_minutes_before: u32,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            use_macos_eventkit: true,
            selected_calendars: Vec::new(),
            ics_sources: Vec::new(),
            auto_brief_enabled: false,
            auto_brief_minutes_before: default_auto_brief_minutes(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookTrigger {
    Transcription,
    Analysis,
    #[default]
    Both,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebhookConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub trigger: WebhookTrigger,
    #[serde(default)]
    pub project_filter: Option<String>,
    #[serde(default)]
    pub auth_header: Option<String>,
}

impl Default for WebhookConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url: String::new(),
            enabled: true,
            trigger: WebhookTrigger::Both,
            project_filter: None,
            auth_header: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsSettings {
    #[serde(default = "default_shortcut_record")]
    pub toggle_recording: String,
    #[serde(default = "default_shortcut_snap")]
    pub quick_screenshot: String,
    #[serde(default = "default_shortcut_annotate")]
    pub quick_annotate: String,
    #[serde(default = "default_shortcut_pause_screen")]
    pub toggle_screen_pause: String,
    #[serde(default = "default_shortcut_dictation")]
    pub toggle_dictation: String,
}

impl Default for ShortcutsSettings {
    fn default() -> Self {
        Self {
            toggle_recording: default_shortcut_record(),
            quick_screenshot: default_shortcut_snap(),
            quick_annotate: default_shortcut_annotate(),
            toggle_screen_pause: default_shortcut_pause_screen(),
            toggle_dictation: default_shortcut_dictation(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub asr_engine: AsrEngine,
    pub model_id: ModelId,
    pub backend: BackendMode,
    pub language: String,
    pub transcription_mode: TranscriptionMode,
    pub custom_vocabulary: Vec<String>,
    pub custom_binary_path: Option<String>,
    pub custom_sherpa_path: Option<String>,
    #[serde(default)]
    pub custom_gguf_model_path: Option<String>,
    #[serde(default = "default_unload_timeout_secs")]
    pub model_unload_timeout_secs: u64,
    #[serde(default)]
    pub remove_filler_words: bool,
    #[serde(default = "default_true")]
    pub deduplicate_echo: bool,
    #[serde(default)]
    pub echo_cancellation_dsp: bool,
    #[serde(default = "default_true")]
    pub call_detection_enabled: bool,
    #[serde(default)]
    pub call_detection_auto_start: bool,
    #[serde(default)]
    pub call_detection_ignored_apps: Vec<String>,
    #[serde(default)]
    pub silence_auto_stop_minutes: u32,
    #[serde(default)]
    pub tray_memory_saver: bool,
    #[serde(default = "default_true")]
    pub dictation_enabled: bool,
    #[serde(default)]
    pub dictation_ai_polish: bool,
    #[serde(default = "default_true")]
    pub dictation_auto_paste: bool,
    #[serde(default = "default_dictation_hud_position")]
    pub dictation_hud_position: String,
    #[serde(default)]
    pub diarize_other_track: bool,
    #[serde(default = "default_diarization_max_speakers")]
    pub diarization_max_speakers: usize,
    #[serde(default)]
    pub custom_diarization_dir: Option<String>,
    #[serde(default)]
    pub diarization: DiarizationSettings,
    #[serde(default)]
    pub calendar: CalendarSettings,
    #[serde(default)]
    pub webhooks: Vec<WebhookConfig>,
    #[serde(default)]
    pub preferred_microphone: Option<String>,
    #[serde(default)]
    pub clamshell_microphone: Option<String>,
    pub ui_language: String,
    #[serde(default = "default_true")]
    pub global_shortcut_enabled: bool,
    #[serde(default)]
    pub shortcuts: ShortcutsSettings,
    #[serde(default)]
    pub autostart_enabled: bool,
    #[serde(default)]
    pub start_hidden: bool,
    #[serde(default = "default_true")]
    pub audio_feedback_enabled: bool,
    #[serde(default)]
    pub retention_days: Option<u32>,
    #[serde(default = "default_true")]
    pub show_whats_new_on_update: bool,
    #[serde(default)]
    pub last_seen_version: Option<String>,
    #[serde(default)]
    pub post_transcription_hook_enabled: bool,
    #[serde(default)]
    pub post_transcription_hook_path: Option<String>,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_install_updates: bool,
    #[serde(default)]
    pub engine_models: BTreeMap<String, ModelId>,
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default)]
    pub screen_capture: ScreenCaptureSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            asr_engine: AsrEngine::Universal,
            model_id: ModelId::ParakeetTdtV3,
            backend: BackendMode::Auto,
            language: "auto".to_owned(),
            transcription_mode: TranscriptionMode::Live,
            custom_vocabulary: Vec::new(),
            custom_binary_path: None,
            custom_sherpa_path: None,
            custom_gguf_model_path: None,
            model_unload_timeout_secs: default_unload_timeout_secs(),
            remove_filler_words: false,
            deduplicate_echo: true,
            echo_cancellation_dsp: false,
            call_detection_enabled: true,
            call_detection_auto_start: false,
            call_detection_ignored_apps: Vec::new(),
            silence_auto_stop_minutes: 0,
            tray_memory_saver: false,
            dictation_enabled: true,
            dictation_ai_polish: false,
            dictation_auto_paste: true,
            dictation_hud_position: default_dictation_hud_position(),
            diarize_other_track: false,
            diarization_max_speakers: default_diarization_max_speakers(),
            custom_diarization_dir: None,
            diarization: DiarizationSettings::default(),
            calendar: CalendarSettings::default(),
            webhooks: Vec::new(),
            preferred_microphone: None,
            clamshell_microphone: None,
            ui_language: "ru".to_owned(),
            global_shortcut_enabled: true,
            shortcuts: ShortcutsSettings::default(),
            autostart_enabled: false,
            start_hidden: false,
            audio_feedback_enabled: true,
            retention_days: None,
            show_whats_new_on_update: true,
            last_seen_version: None,
            post_transcription_hook_enabled: false,
            post_transcription_hook_path: None,
            auto_check_updates: true,
            auto_install_updates: false,
            engine_models: BTreeMap::new(),
            ai: AiSettings::default(),
            screen_capture: ScreenCaptureSettings::default(),
        }
    }
}

pub(crate) fn save_settings_atomic(data_root: &Path, settings: &AppSettings) -> Result<(), String> {
    fs::create_dir_all(data_root).map_err(|e| format!("Create data_root: {e}"))?;
    let path = data_root.join(SETTINGS_FILE);
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = data_root.join(format!("{SETTINGS_FILE}.{}.{seq}.part", std::process::id()));
    let serialized = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Save settings.json: {err}"));
    }
    Ok(())
}

pub(crate) fn load_settings(path: &Path) -> AppSettings {
    let raw_bytes = fs::read(path).ok();
    let raw_value = raw_bytes
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok());
    let has_diarization_obj = raw_value
        .as_ref()
        .and_then(|v| v.as_object())
        .is_some_and(|obj| obj.contains_key("diarization"));

    let mut settings = raw_value
        .and_then(|val| serde_json::from_value::<AppSettings>(val).ok())
        .unwrap_or_default();

    // Migrate legacy top-level diarization fields ONLY when the modern
    // `diarization` object was absent from settings.json so a disabled or
    // cleared `diarization.*` field can never be resurrected by stale mirrors.
    if !has_diarization_obj {
        if settings.diarize_other_track {
            settings.diarization.enabled = true;
        }
        if settings.diarization_max_speakers >= 2 {
            settings.diarization.max_speakers = settings.diarization_max_speakers;
        }
        if settings.custom_diarization_dir.is_some() {
            settings.diarization.custom_dir = settings.custom_diarization_dir.clone();
        }
    }

    if settings.ai.templates.is_empty() {
        settings.ai.templates =
            crate::ai_types::default_ai_templates_for_lang(&settings.ui_language);
    }
    sync_diarization_legacy_fields(&mut settings);
    settings
}

pub(crate) fn sync_diarization_legacy_fields(settings: &mut AppSettings) {
    if settings.diarization.max_speakers < 2 {
        settings.diarization.max_speakers = default_diarization_max_speakers();
    }
    if settings.diarization.min_speakers > settings.diarization.max_speakers {
        settings.diarization.min_speakers = settings.diarization.max_speakers;
    }
    settings.diarization.threshold_percent = settings.diarization.threshold_percent.clamp(5, 95);
    // Keep legacy mirror fields synchronized strictly one-way from `settings.diarization`.
    settings.diarize_other_track = settings.diarization.enabled;
    settings.diarization_max_speakers = settings.diarization.max_speakers;
    settings.custom_diarization_dir = settings.diarization.custom_dir.clone();
    if settings.dictation_hud_position != "top" {
        settings.dictation_hud_position = default_dictation_hud_position();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_settings_does_not_resurrect_disabled_diarization_from_legacy_mirror() {
        let dir =
            std::env::temp_dir().join(format!("voxi-settings-diar-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("settings.json");

        // Modern config explicitly disables diarization and clears custom_dir even if legacy mirrors are stale.
        let modern_json = serde_json::json!({
            "diarize_other_track": true,
            "custom_diarization_dir": "/stale/dir",
            "diarization": {
                "enabled": false,
                "max_speakers": 3,
                "custom_dir": null
            }
        });
        fs::write(&path, serde_json::to_vec(&modern_json).unwrap()).unwrap();
        let loaded = load_settings(&path);
        assert!(!loaded.diarization.enabled);
        assert!(!loaded.diarize_other_track);
        assert_eq!(loaded.diarization.custom_dir, None);
        assert_eq!(loaded.custom_diarization_dir, None);

        // Legacy config without `diarization` object migrates legacy fields once.
        let legacy_json = serde_json::json!({
            "diarize_other_track": true,
            "diarization_max_speakers": 6,
            "custom_diarization_dir": "/legacy/dir"
        });
        fs::write(&path, serde_json::to_vec(&legacy_json).unwrap()).unwrap();
        let migrated = load_settings(&path);
        assert!(migrated.diarization.enabled);
        assert!(migrated.diarize_other_track);
        assert_eq!(migrated.diarization.max_speakers, 6);
        assert_eq!(
            migrated.diarization.custom_dir.as_deref(),
            Some("/legacy/dir")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

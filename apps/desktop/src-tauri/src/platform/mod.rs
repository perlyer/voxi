mod audio_devices;
mod call_detect;
mod os_actions;
#[cfg(test)]
mod tests;
mod updates;

pub use audio_devices::{
    detect_default_microphone_name, is_clamshell_closed, list_audio_inputs, AudioInputDevice,
};
pub use call_detect::{
    detect_external_mic_session, is_app_ignored, match_known_call_app, DetectedCallSession,
};
pub use os_actions::{
    copy_image_to_clipboard, copy_to_clipboard, open_external_url, open_permission_settings,
    paste_text_into_active_app, redact_home_paths, reveal_folder, run_post_transcription_hook,
    send_os_notification, KeepAwakeGuard,
};
pub use updates::{
    can_self_update_current_install, check_github_updates, is_allowed_release_url,
    is_newer_version, is_safe_asset_name, launch_staged_update, parse_sha256_text,
    release_download_redirect_policy, UpdateCheckResult,
};

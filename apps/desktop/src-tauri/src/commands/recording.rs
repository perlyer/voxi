use std::sync::Arc;

use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

use super::Backend;
use crate::state::DesktopViewState;

#[tauri::command]
pub async fn get_state(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.snapshot())
}

#[tauri::command]
pub async fn start_recording(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.start_recording().await
}

#[tauri::command]
pub async fn stop_recording(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.stop_recording().await
}

#[tauri::command]
pub async fn re_transcribe(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.re_transcribe(conversation_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_audio_files(
    backend: Backend<'_>,
    paths: Vec<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.import_audio_files(paths))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn pick_and_import_audio_files(
    app: AppHandle,
    backend: Backend<'_>,
) -> Result<Option<DesktopViewState>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(
            "Audio & Video",
            &[
                "mp3", "m4a", "mp4", "wav", "flac", "ogg", "aiff", "aif", "aac", "mov", "webm",
                "opus",
            ],
        )
        .pick_files(move |files| {
            let paths: Vec<String> = files
                .unwrap_or_default()
                .into_iter()
                .filter_map(|fp| fp.into_path().ok().map(|p| p.display().to_string()))
                .collect();
            let _ = tx.send(paths);
        });

    let paths = rx.await.map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Ok(None);
    }
    let backend = Arc::clone(backend.inner());
    let view = tokio::task::spawn_blocking(move || backend.import_audio_files(paths))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some(view))
}

#[tauri::command]
pub async fn pick_custom_gguf_model(app: AppHandle) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("GGUF Model", &["gguf", "bin"])
        .pick_file(move |file| {
            let path = file.and_then(|fp| fp.into_path().ok());
            let _ = tx.send(path);
        });

    let Some(path) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    if !voxi_whisper::is_valid_gguf_file(&path) {
        return Err("Selected file is not a valid GGUF model (missing GGUF header)".to_owned());
    }
    Ok(Some(path.display().to_string()))
}

#[tauri::command]
pub async fn unload_asr_model(backend: Backend<'_>) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.unload_asr_model())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_live_memo(backend: Backend<'_>, markdown: String) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.save_live_memo(markdown))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn add_live_bookmark(
    backend: Backend<'_>,
    label: Option<String>,
) -> Result<crate::state::LiveBookmarkResult, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.add_live_bookmark(label))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_upcoming_meetings(
    backend: Backend<'_>,
    request_access: Option<bool>,
) -> Result<Vec<crate::calendar::CalendarMeeting>, String> {
    let backend = Arc::clone(backend.inner());
    let req = request_access.unwrap_or(false);
    tokio::task::spawn_blocking(move || backend.get_upcoming_meetings(req))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
pub struct MeetingBriefResponse {
    pub brief_markdown: String,
    pub related_ids: Vec<String>,
}

#[tauri::command]
pub async fn generate_meeting_brief(
    backend: Backend<'_>,
    meeting: crate::calendar::CalendarMeeting,
) -> Result<MeetingBriefResponse, String> {
    let backend = Arc::clone(backend.inner());
    let (brief_markdown, related_ids) =
        tokio::task::spawn_blocking(move || backend.generate_meeting_brief(meeting))
            .await
            .map_err(|e| e.to_string())??;
    Ok(MeetingBriefResponse {
        brief_markdown,
        related_ids,
    })
}

#[tauri::command]
pub async fn start_recording_for_meeting(
    backend: Backend<'_>,
    meeting: crate::calendar::CalendarMeeting,
) -> Result<DesktopViewState, String> {
    backend.start_recording_with_meeting(Some(meeting)).await
}

#[tauri::command]
pub async fn toggle_dictation(
    app: AppHandle,
    backend: Backend<'_>,
) -> Result<crate::state::DictationStatusView, String> {
    let hud_pos = backend.snapshot().settings.dictation_hud_position;
    match backend.toggle_dictation().await {
        Ok(st) => {
            if st.phase == crate::state::DictationPhase::Idle {
                crate::window::hide_dictation_hud_window(&app);
                return Ok(st);
            }
            let _ = crate::window::spawn_dictation_hud_window(&app, &hud_pos);
            let delay_ms = match st.phase {
                crate::state::DictationPhase::Done => Some(1_100_u64),
                crate::state::DictationPhase::Error => Some(2_500_u64),
                _ => None,
            };
            if let Some(ms) = delay_ms {
                let h = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                    crate::window::hide_dictation_hud_window(&h);
                });
            }
            Ok(st)
        }
        Err(err) => {
            backend.emit_dictation_error(err.clone());
            let _ = crate::window::spawn_dictation_hud_window(&app, &hud_pos);
            let h = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
                crate::window::hide_dictation_hud_window(&h);
            });
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn cancel_dictation(
    app: AppHandle,
    backend: Backend<'_>,
) -> Result<crate::state::DictationStatusView, String> {
    let st = backend.cancel_dictation().await;
    crate::window::hide_dictation_hud_window(&app);
    Ok(st)
}

#[tauri::command]
pub async fn get_dictation_status(
    backend: Backend<'_>,
) -> Result<crate::state::DictationStatusView, String> {
    Ok(backend.dictation_status())
}

#[tauri::command]
pub async fn get_dictation_history(
    backend: Backend<'_>,
) -> Result<Vec<crate::state::DictationHistoryItem>, String> {
    Ok(backend.dictation_history())
}

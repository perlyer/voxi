use std::sync::Arc;

use tauri::AppHandle;

use super::{copy_on_main_if_macos, Backend};
use crate::{
    platform::{self},
    state::DesktopViewState,
};

#[tauri::command]
pub async fn select_recording(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.select_recording(conversation_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rename_recording(
    backend: Backend<'_>,
    conversation_id: String,
    title: Option<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.rename_recording(conversation_id, title))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_recording(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_recording(conversation_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_recording_project(
    backend: Backend<'_>,
    conversation_id: String,
    project_id: Option<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.set_recording_project(conversation_id, project_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_user_notes(
    backend: Backend<'_>,
    conversation_id: String,
    markdown: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.update_user_notes(conversation_id, markdown))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn search_recordings(
    backend: Backend<'_>,
    query: String,
    project_filter: Option<String>,
    date_from_ms: Option<i64>,
    date_to_ms: Option<i64>,
    only_unanalyzed: Option<bool>,
    include_ocr: Option<bool>,
) -> Result<Vec<crate::graph::SearchRecordingHit>, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.search_recordings(
            query,
            project_filter,
            date_from_ms,
            date_to_ms,
            only_unanalyzed.unwrap_or(false),
            include_ocr.unwrap_or(true),
        )
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rename_speaker(
    backend: Backend<'_>,
    conversation_id: String,
    old_speaker: String,
    new_speaker: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.rename_speaker(conversation_id, old_speaker, new_speaker)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn copy_transcript(
    app: AppHandle,
    backend: Backend<'_>,
    conversation_id: Option<String>,
) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let text = tokio::task::spawn_blocking(move || {
        backend.transcript_markdown_for(conversation_id.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    copy_on_main_if_macos(&app, text).await
}

#[tauri::command]
pub async fn copy_analysis(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let text = tokio::task::spawn_blocking(move || backend.selected_analysis_markdown())
        .await
        .map_err(|e| e.to_string())??;
    copy_on_main_if_macos(&app, text).await
}

#[tauri::command]
pub async fn copy_full_note(
    app: AppHandle,
    backend: Backend<'_>,
    note_id: Option<String>,
) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let text = tokio::task::spawn_blocking(move || {
        backend.selected_full_note_markdown_for(note_id.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    copy_on_main_if_macos(&app, text).await
}

#[tauri::command]
pub async fn copy_result_path(
    app: AppHandle,
    backend: Backend<'_>,
    kind: String,
) -> Result<(), String> {
    let path = backend.selected_result_path(&kind)?;
    copy_on_main_if_macos(&app, path.display().to_string()).await
}

#[tauri::command]
pub async fn open_result_folder(
    backend: Backend<'_>,
    conversation_id: Option<String>,
) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let dir =
        tokio::task::spawn_blocking(move || backend.result_folder_for(conversation_id.as_deref()))
            .await
            .map_err(|e| e.to_string())??;
    tokio::task::spawn_blocking(move || platform::reveal_folder(&dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_people(
    backend: Backend<'_>,
) -> Result<Vec<crate::calendar::CalendarAttendee>, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.list_people())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_person(backend: Backend<'_>, name: String) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_person(&name))
        .await
        .map_err(|e| e.to_string())?
}

use std::sync::Arc;

use tauri::AppHandle;
use voxi_domain::{AnnotationsV1, ScreenshotEntry, ScreenshotStatus};

use super::Backend;
use crate::{
    platform::{self},
    state::DesktopViewState,
};

#[tauri::command]
pub async fn capture_screenshot_now(backend: Backend<'_>) -> Result<ScreenshotEntry, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.capture_screenshot_now().map(|(_, e)| e))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn toggle_screen_capture_pause(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.toggle_screen_capture_pause())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_screenshot_annotations(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
    annotations: AnnotationsV1,
    caption: Option<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.update_screenshot_annotations(conversation_id, screenshot_id, annotations, caption)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_screenshot_status(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
    status: ScreenshotStatus,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.set_screenshot_status(conversation_id, screenshot_id, status)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_screenshot(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_screenshot(conversation_id, screenshot_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn copy_screenshot_image(
    app: AppHandle,
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let (w, h, rgba) = tokio::task::spawn_blocking(move || {
        backend.flattened_screenshot_rgba(&conversation_id, &screenshot_id)
    })
    .await
    .map_err(|e| e.to_string())??;

    if cfg!(target_os = "macos") {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(platform::copy_image_to_clipboard(
                w as usize, h as usize, rgba,
            ));
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())?
    } else {
        tokio::task::spawn_blocking(move || {
            platform::copy_image_to_clipboard(w as usize, h as usize, rgba)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

#[derive(serde::Serialize)]
pub struct LiveScreenshotContext {
    pub screenshot: ScreenshotEntry,
    pub audio_base_url: Option<String>,
    pub ui_language: String,
}

#[tauri::command]
pub async fn open_quick_annotate_hud(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let (conv_id, entry) = tokio::task::spawn_blocking(move || backend.capture_screenshot_now())
        .await
        .map_err(|e| e.to_string())??;
    crate::spawn_quick_annotate_window(&app, &conv_id, &entry.id)
}

#[tauri::command]
pub async fn get_live_screenshot_context(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
) -> Result<LiveScreenshotContext, String> {
    let (screenshot, audio_base_url, ui_language) =
        backend.live_screenshot_context(&conversation_id, &screenshot_id)?;
    Ok(LiveScreenshotContext {
        screenshot,
        audio_base_url,
        ui_language,
    })
}

#[tauri::command]
pub async fn save_live_screenshot_annotations(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
    annotations: AnnotationsV1,
    caption: Option<String>,
) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.save_live_screenshot_annotations(
            &conversation_id,
            &screenshot_id,
            annotations,
            caption,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn analyze_screenshot_visual(
    backend: Backend<'_>,
    conversation_id: String,
    screenshot_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.analyze_screenshot_visual(conversation_id, screenshot_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

use std::sync::Arc;

use tauri::AppHandle;
use voxi_screen_capture::ScreenCaptureMode;
use voxi_whisper::{ModelId, WindowsEngineKind};

use super::{copy_on_main_if_macos, Backend};
use crate::{
    platform::{self, AudioInputDevice, UpdateCheckResult},
    state::{AppSettings, DesktopViewState, StorageItem},
};

#[tauri::command]
pub async fn get_default_microphone() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(platform::detect_default_microphone_name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_audio_inputs() -> Result<Vec<AudioInputDevice>, String> {
    tokio::task::spawn_blocking(platform::list_audio_inputs)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    backend: Backend<'_>,
    settings: AppSettings,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    let view = tokio::task::spawn_blocking(move || backend.update_settings(settings))
        .await
        .map_err(|e| e.to_string())??;
    crate::sync_global_shortcut(
        &app,
        view.settings.global_shortcut_enabled,
        view.settings.screen_capture.mode != ScreenCaptureMode::Off,
        view.settings.dictation_enabled,
        &view.settings.shortcuts,
    );
    crate::sync_autostart(&app, view.settings.autostart_enabled);
    Ok(view)
}

#[tauri::command]
pub async fn download_model(
    backend: Backend<'_>,
    model_id: ModelId,
) -> Result<DesktopViewState, String> {
    backend.download_model(model_id).await
}

#[tauri::command]
pub async fn download_engine(
    backend: Backend<'_>,
    kind: WindowsEngineKind,
) -> Result<DesktopViewState, String> {
    backend.download_engine(kind).await
}

#[tauri::command]
pub async fn download_sherpa_engine(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.download_sherpa_engine().await
}

#[tauri::command]
pub async fn download_diarization_model(
    backend: Backend<'_>,
    model_id: String,
) -> Result<DesktopViewState, String> {
    backend.download_diarization_model(model_id).await
}

#[tauri::command]
pub async fn pick_diarization_file(app: AppHandle, kind: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    if kind == "dir" {
        app.dialog().file().pick_folder(move |res| {
            let _ = tx.send(res.and_then(|p| p.into_path().ok()));
        });
    } else {
        app.dialog()
            .file()
            .add_filter("ONNX model", &["onnx"])
            .pick_file(move |res| {
                let _ = tx.send(res.and_then(|p| p.into_path().ok()));
            });
    }
    let path = rx.await.map_err(|e| e.to_string())?;
    Ok(path.map(|p| p.to_string_lossy().into_owned()))
}

#[derive(serde::Serialize)]
pub struct DiarizationEndpointTestResult {
    pub ok: bool,
    pub message: String,
}

#[tauri::command]
pub async fn test_diarization_endpoint(
    url: String,
    api_key: Option<String>,
) -> Result<DiarizationEndpointTestResult, String> {
    let trimmed = url.trim().to_owned();
    if !voxi_whisper::is_allowed_diarization_url(&trimmed, true) {
        return Ok(DiarizationEndpointTestResult {
            ok: false,
            message: "Only HTTPS URLs or http://127.0.0.1 / localhost are allowed".to_owned(),
        });
    }
    tokio::task::spawn_blocking(move || {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none());
        if crate::ai_types::is_local_url(&trimmed) {
            builder = builder.no_proxy();
        }
        let client = builder.build().map_err(|e| e.to_string())?;
        let mut req = client.get(&trimmed);
        if let Some(key) = api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            req = req.bearer_auth(key);
        }
        match req.send() {
            Ok(resp) => {
                let code = resp.status().as_u16();
                let ok = code < 500 && code != 401 && code != 403;
                Ok(DiarizationEndpointTestResult {
                    ok,
                    message: format!("HTTP {code}"),
                })
            }
            Err(err) => Ok(DiarizationEndpointTestResult {
                ok: false,
                message: err.to_string(),
            }),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_storage_usage(backend: Backend<'_>) -> Result<Vec<StorageItem>, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.list_storage_items())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_storage_items(
    backend: Backend<'_>,
    item_ids: Vec<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_storage_items(item_ids))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cancel_download(backend: Backend<'_>) -> Result<(), String> {
    backend.cancel_download();
    Ok(())
}

#[tauri::command]
pub async fn check_preflight(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.refresh_preflight())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn copy_diagnostics(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    let report = tokio::task::spawn_blocking(move || backend.diagnostics_report())
        .await
        .map_err(|e| e.to_string())?;
    copy_on_main_if_macos(&app, report).await
}

#[tauri::command]
pub async fn open_permission_settings(kind: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_permission_settings(&kind))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn check_updates() -> Result<UpdateCheckResult, String> {
    tokio::task::spawn_blocking(|| platform::check_github_updates(env!("CARGO_PKG_VERSION")))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    backend: Backend<'_>,
    download_url: String,
    asset_name: String,
    sha256_url: Option<String>,
) -> Result<(), String> {
    let downloader = Arc::clone(backend.inner());
    let staged_path = tokio::task::spawn_blocking(move || {
        downloader.download_and_stage_update(download_url, asset_name, sha256_url)
    })
    .await
    .map_err(|e| e.to_string())??;

    let launcher_path = staged_path.clone();
    tokio::task::spawn_blocking(move || platform::launch_staged_update(&launcher_path))
        .await
        .map_err(|e| e.to_string())??;

    let shutdown_backend = Arc::clone(backend.inner());
    shutdown_backend.shutdown();

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        crate::request_app_exit(&app_handle, 0);
    });
    Ok(())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_external_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn dismiss_detected_call(
    backend: Backend<'_>,
    session_key: String,
) -> Result<(), String> {
    backend.dismiss_detected_call(session_key);
    Ok(())
}

#[tauri::command]
pub async fn ignore_call_detection_app(
    backend: Backend<'_>,
    app_name: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.ignore_call_detection_app(app_name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn test_webhook(
    hook: crate::settings_store::WebhookConfig,
) -> Result<crate::webhooks::WebhookTestResult, String> {
    let now_ms = crate::storage_io::now_unix_ms();
    let payload = crate::webhooks::WebhookPayload {
        event: "test".to_owned(),
        conversation_id: "00000000-0000-0000-0000-000000000000".to_owned(),
        title: "Voxi Webhook Test".to_owned(),
        created_at: crate::storage_io::format_date_iso(now_ms),
        created_at_ms: now_ms,
        duration_ms: 42_000,
        project: Some("demo".to_owned()),
        summary: Some("Test payload sent from Voxi Settings.".to_owned()),
        action_items: Vec::new(),
        user_notes: Some("Sample memo note".to_owned()),
        notes_markdown: None,
        transcript_excerpt: Some("You: Hello from Voxi webhook test.".to_owned()),
    };
    tokio::task::spawn_blocking(move || crate::webhooks::send_webhook_sync(&hook, payload))
        .await
        .map_err(|e| e.to_string())
}

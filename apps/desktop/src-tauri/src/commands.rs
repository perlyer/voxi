use std::sync::Arc;

use tauri::{AppHandle, State};
use voxi_domain::{AnnotationsV1, ScreenshotEntry, ScreenshotStatus};
use voxi_screen_capture::ScreenCaptureMode;
use voxi_whisper::{ModelId, WindowsEngineKind};

use crate::{
    ai::{
        probe_local_servers, test_connection as run_ai_connection_test, AiConfigProposal,
        AiConnectionCheck, AiSettings, AnalysisPreset, AskAnswer, AskHistoryTurn, LocalAiProbe,
    },
    graph::ObsidianExportResult,
    platform::{self, AudioInputDevice, UpdateCheckResult},
    state::{AppBackend, AppSettings, DesktopViewState, StorageItem},
};

type Backend<'a> = State<'a, Arc<AppBackend>>;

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
pub async fn analyze_recording(
    backend: Backend<'_>,
    conversation_id: String,
    preset: Option<AnalysisPreset>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.analyze_recording(conversation_id, preset))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn run_ai_templates(
    backend: Backend<'_>,
    conversation_id: String,
    template_ids: Vec<String>,
    custom_prompt: Option<String>,
    custom_title: Option<String>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.run_ai_templates(conversation_id, template_ids, custom_prompt, custom_title)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_ai_note(
    backend: Backend<'_>,
    conversation_id: String,
    note_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_ai_note(conversation_id, note_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_ai_note(
    backend: Backend<'_>,
    conversation_id: String,
    note_id: String,
    markdown: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.update_ai_note(conversation_id, note_id, markdown))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_ai_notes(
    backend: Backend<'_>,
    conversation_id: String,
    target_dir: Option<String>,
) -> Result<String, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.export_ai_notes(conversation_id, target_dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn propose_ai_config(
    backend: Backend<'_>,
    instruction: String,
    ai_override: Option<AiSettings>,
) -> Result<AiConfigProposal, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.propose_ai_config(instruction, ai_override))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_ai_config_prompt(
    backend: Backend<'_>,
    ui_language: Option<String>,
) -> Result<String, String> {
    Ok(backend.build_ai_config_prompt(ui_language))
}

#[tauri::command]
pub async fn get_mcp_config_snippet() -> Result<String, String> {
    Ok(crate::mcp::build_mcp_client_config_json())
}

#[tauri::command]
pub async fn pick_export_folder(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let path = folder
            .and_then(|f| f.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned());
        let _ = tx.send(path);
    });
    rx.await.map_err(|_| "Folder picker canceled".to_owned())
}

#[derive(serde::Serialize)]
pub struct ImportedTemplateFile {
    pub name: String,
    pub filename: String,
    pub content: String,
}

#[tauri::command]
pub async fn pick_template_markdown(
    app: AppHandle,
) -> Result<Option<ImportedTemplateFile>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Markdown / Text", &["md", "txt"])
        .pick_file(move |file| {
            let path = file.and_then(|f| f.into_path().ok());
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.map_err(|_| "File picker canceled".to_owned())? else {
        return Ok(None);
    };
    const MAX_TEMPLATE_BYTES: u64 = 512 * 1024;
    let imported = tokio::task::spawn_blocking(move || -> Result<ImportedTemplateFile, String> {
        let meta = std::fs::metadata(&path).map_err(|e| format!("Stat template file: {e}"))?;
        if meta.len() > MAX_TEMPLATE_BYTES {
            return Err("Template file exceeds maximum size (512 KB)".to_owned());
        }
        let content =
            std::fs::read_to_string(&path).map_err(|e| format!("Read template file: {e}"))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("template")
            .to_owned();
        let filename = crate::ai::sanitize_template_filename(&stem, "template");
        Ok(ImportedTemplateFile {
            name: stem,
            filename,
            content,
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Some(imported))
}

#[tauri::command]
pub async fn cancel_analysis(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.cancel_analysis())
}

#[tauri::command]
pub async fn batch_analyze_unanalyzed(
    backend: Backend<'_>,
    preset: Option<AnalysisPreset>,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.batch_analyze_unanalyzed(preset))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cancel_batch(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.cancel_batch())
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
pub async fn start_llama_server(
    backend: Backend<'_>,
    model_path: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.start_llama_server(model_path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn stop_llama_server(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.stop_llama_server())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_llama_model(
    backend: Backend<'_>,
    model_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    let cloned = Arc::clone(&backend);
    tokio::task::spawn_blocking(move || cloned.download_llama_model(model_id))
        .await
        .map_err(|e| e.to_string())??;
    Ok(backend.emit_current())
}

#[tauri::command]
pub async fn test_ai_connection(ai: AiSettings) -> Result<AiConnectionCheck, String> {
    tokio::task::spawn_blocking(move || run_ai_connection_test(&ai))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn probe_local_ai_servers() -> Result<Vec<LocalAiProbe>, String> {
    tokio::task::spawn_blocking(probe_local_servers)
        .await
        .map_err(|e| e.to_string())
}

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
    use tauri_plugin_dialog::DialogExt;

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
    use tauri_plugin_dialog::DialogExt;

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
        &view.settings.shortcuts,
    );
    crate::sync_autostart(&app, view.settings.autostart_enabled);
    Ok(view)
}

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
pub async fn ask_voxi(
    backend: Backend<'_>,
    question: String,
    scope_conversation_id: Option<String>,
    history: Vec<AskHistoryTurn>,
) -> Result<AskAnswer, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.ask_voxi(question, scope_conversation_id, history))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_obsidian(
    backend: Backend<'_>,
    target_dir: Option<String>,
    conversation_id: Option<String>,
) -> Result<ObsidianExportResult, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.export_obsidian(target_dir, conversation_id))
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
        app_handle.exit(0);
    });
    Ok(())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_external_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

async fn copy_on_main_if_macos(app: &AppHandle, text: String) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(platform::copy_to_clipboard(&text));
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())?
    } else {
        tokio::task::spawn_blocking(move || platform::copy_to_clipboard(&text))
            .await
            .map_err(|e| e.to_string())?
    }
}

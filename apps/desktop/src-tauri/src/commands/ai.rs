use std::sync::Arc;

use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

use super::Backend;
use crate::{
    ai::{
        probe_local_servers, test_connection as run_ai_connection_test, AiConfigProposal,
        AiConnectionCheck, AiSettings, AnalysisPreset, AskAnswer, AskHistoryTurn, AskScope,
        AskSessionDetail, AskSessionSummary, LocalAiProbe,
    },
    graph::ObsidianExportResult,
    state::DesktopViewState,
};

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
pub async fn enhance_user_notes(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.enhance_user_notes(conversation_id))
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
pub async fn ask_voxi(
    backend: Backend<'_>,
    question: String,
    scope_conversation_id: Option<String>,
    scope: Option<AskScope>,
    session_id: Option<String>,
    request_id: Option<String>,
    history: Vec<AskHistoryTurn>,
) -> Result<AskAnswer, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || {
        backend.ask_voxi(
            question,
            scope_conversation_id,
            scope,
            session_id,
            request_id,
            history,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cancel_ask(backend: Backend<'_>) -> Result<(), String> {
    backend.cancel_ask();
    Ok(())
}

#[tauri::command]
pub async fn list_ask_sessions(backend: Backend<'_>) -> Result<Vec<AskSessionSummary>, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.list_ask_sessions())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_ask_session(
    backend: Backend<'_>,
    session_id: String,
) -> Result<AskSessionDetail, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.get_ask_session(&session_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_ask_session(backend: Backend<'_>, session_id: String) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.delete_ask_session(&session_id))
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

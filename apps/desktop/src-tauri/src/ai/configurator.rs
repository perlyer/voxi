use std::{path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    completion::chat_completion_messages_with_budget,
    configurator_actions::apply_config_actions,
    http::build_async_client,
    json_repair::{extract_and_parse_json_object, strip_think_and_fences},
};
use crate::{
    ai_types::{
        is_local_url, resolve_ai_runtime, AiProvider, ConfigAction, APPLE_INTELLIGENCE_SENTINEL,
    },
    settings_store::AppSettings,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfigProposal {
    pub summary: String,
    pub changes: Vec<String>,
    pub actions: Vec<ConfigAction>,
    pub next_settings: AppSettings,
}

fn build_config_state_summary(current: &AppSettings) -> Value {
    json!({
        "ui_language": current.ui_language,
        "remove_filler_words": current.remove_filler_words,
        "audio_feedback_enabled": current.audio_feedback_enabled,
        "autostart_enabled": current.autostart_enabled,
        "start_hidden": current.start_hidden,
        "retention_days": current.retention_days,
        "model_unload_timeout_secs": current.model_unload_timeout_secs,
        "custom_vocabulary": current.custom_vocabulary,
        "screen_capture": {
            "mode": current.screen_capture.mode,
            "scope": current.screen_capture.scope,
            "max_dimension": current.screen_capture.max_dimension,
            "ocr_enabled": current.screen_capture.ocr_enabled,
            "auto_link_ai": current.screen_capture.auto_link_ai,
            "excluded_apps": current.screen_capture.excluded_apps,
        },
        "ai": {
            "auto_analyze": current.ai.auto_analyze,
            "auto_title": current.ai.auto_title,
            "export_folder": current.ai.export_folder,
            "auto_export_notes": current.ai.auto_export_notes,
            "templates": current.ai.templates.iter().map(|t| json!({
                "id": t.id,
                "name": t.name,
                "filename": t.filename,
                "run_by_default": t.run_by_default,
            })).collect::<Vec<_>>(),
            "project_rules": current.ai.project_rules,
        }
    })
}

fn build_config_schema_instructions(ui_language: &str) -> String {
    let lang_note = if ui_language == "en" {
        "Write summary in English."
    } else {
        "Пиши summary на русском языке."
    };
    format!(
        "You are Voxi's configuration assistant. Convert the user's request into a strict JSON object with keys:\n\
        {{\"summary\": \"...\", \"actions\": [ ... ]}}\n\
        Allowed action objects (use \"action\" tag):\n\
        - {{\"action\":\"upsert_template\",\"id\":\"optional_slug\",\"name\":\"...\",\"filename\":\"file.md\",\"prompt\":\"full markdown instructions\",\"run_by_default\":true}}\n\
        - {{\"action\":\"delete_template\",\"id\":\"...\"}}\n\
        - {{\"action\":\"upsert_project_rule\",\"id\":\"optional_slug\",\"name\":\"Acme\",\"enabled\":true,\"match_keywords\":[\"acme\",\"sprint\"],\"template_ids\":[\"summary\",\"tasks\",\"roadmap\"],\"export_folder\":\"/path/to/dir\",\"auto_export\":true}}\n\
        - {{\"action\":\"delete_project_rule\",\"id\":\"...\"}}\n\
        - {{\"action\":\"set_general\",\"audio_feedback_enabled\":bool,\"autostart_enabled\":bool,\"start_hidden\":bool,\"retention_days\":number,\"clear_retention\":bool,\"ui_language\":\"ru\"|\"en\"}}\n\
        - {{\"action\":\"set_speech\",\"remove_filler_words\":bool,\"model_unload_timeout_secs\":number,\"language\":\"auto\"|\"ru\"|\"en\",\"add_vocabulary\":[\"...\"],\"remove_vocabulary\":[\"...\"]}}\n\
        - {{\"action\":\"set_screen\",\"mode\":\"off\"|\"manual\"|\"auto\",\"scope\":\"active_window\"|\"display\",\"max_dimension\":1920|2560|3840,\"ocr_enabled\":bool,\"auto_link_ai\":bool,\"add_excluded_apps\":[\"...\"],\"remove_excluded_apps\":[\"...\"]}}\n\
        - {{\"action\":\"set_ai\",\"auto_analyze\":bool,\"auto_title\":bool,\"export_folder\":\"/path\",\"auto_export_notes\":bool}}\n\
        Rules:\n\
        1) Return ONLY valid JSON (no extra prose outside the JSON block).\n\
        2) Reuse existing template IDs (e.g. \"summary\", \"tasks\", \"roadmap\") when user refers to them; create a new template via upsert_template if user requests a custom document format.\n\
        3) Omit fields you don't want to change.\n\
        4) {lang_note}"
    )
}

/// Builds a localized handoff prompt for external local coding agents
/// (Codex, Claude Code, Cursor, Antigravity) so they configure Voxi directly
/// via `Voxi --mcp` instead of using computer use / GUI clicking.
pub fn build_external_config_prompt(ui_language: &str) -> String {
    let exe = crate::mcp_config::voxi_executable_path();
    let mcp_config = crate::mcp_config::build_mcp_client_config_json();

    if ui_language.eq_ignore_ascii_case("en") {
        format!(
            "You can configure and inspect the local **Voxi** desktop call recorder directly via its built-in stdio MCP server (`Voxi --mcp`).\n\
Do NOT use computer use, screenshots, or GUI clicking to configure Voxi.\n\n\
## 1. MCP Server Config (for Codex, Claude Code, Cursor, Antigravity)\n\
```json\n{mcp_config}\n```\n\n\
## 2. Direct terminal call (if MCP is not registered yet)\n\
Voxi speaks newline-delimited JSON-RPC 2.0 on stdin/stdout, so any agent with shell access can call tools directly:\n\
```bash\n\
printf '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"voxi_get_settings\",\"arguments\":{{}}}}}}\\n' | \"{exe}\" --mcp\n\
```\n\n\
## 3. Available MCP Tools\n\
- `voxi_get_settings` — read current Voxi settings (templates, project rules, export folders, speech, screen capture, general flags; API keys are redacted).\n\
- `voxi_apply_config_actions` — atomically update `settings.json` (open Voxi windows pick up changes automatically; API keys are preserved).\n\
- `voxi_list_recordings` — list recent recordings (`query`, `project`, `date_from`, `date_to`, `limit`).\n\
- `voxi_search` — full-text search across transcripts, user notes, and screenshot OCR (`query`, `project`, `date_from`, `date_to`, `include_ocr`, `limit`).\n\
- `voxi_get_timeline` — inspect chronological call timeline and summaries (`project`, `date_from`, `date_to`, `limit`).\n\
- `voxi_list_action_items` — list extracted action items (`owner`, `done`, `date_from`, `date_to`, `limit`).\n\
- `voxi_list_projects` — list configured project rules and call counts.\n\
- `voxi_get_screenshots` — inspect captured screenshots, timestamps, OCR, and captions for a call (`conversation_id`).\n\
- `voxi_get_recording` — read a call's transcript and Markdown AI notes (`conversation_id`, `include_transcript`).\n\
- `voxi_export_notes` — export a call's AI notes to Markdown files (`conversation_id`, optional `target_dir`).\n\n\
## 4. Supported `actions` for `voxi_apply_config_actions`\n\
- `{{\"action\":\"upsert_template\",\"id\":\"optional_slug\",\"name\":\"...\",\"filename\":\"file.md\",\"prompt\":\"...\",\"run_by_default\":true}}`\n\
- `{{\"action\":\"delete_template\",\"id\":\"...\"}}`\n\
- `{{\"action\":\"upsert_project_rule\",\"id\":\"optional_slug\",\"name\":\"Acme\",\"enabled\":true,\"match_keywords\":[\"acme\",\"sprint\"],\"template_ids\":[\"summary\",\"tasks\",\"roadmap\"],\"export_folder\":\"/path/to/meetings\",\"auto_export\":true}}`\n\
- `{{\"action\":\"delete_project_rule\",\"id\":\"...\"}}`\n\
- `{{\"action\":\"set_general\",\"audio_feedback_enabled\":bool,\"autostart_enabled\":bool,\"start_hidden\":bool,\"retention_days\":number,\"clear_retention\":bool,\"ui_language\":\"ru\"|\"en\"}}`\n\
- `{{\"action\":\"set_speech\",\"remove_filler_words\":bool,\"model_unload_timeout_secs\":number,\"language\":\"auto\"|\"ru\"|\"en\",\"add_vocabulary\":[\"...\"],\"remove_vocabulary\":[\"...\"]}}`\n\
- `{{\"action\":\"set_screen\",\"mode\":\"off\"|\"manual\"|\"auto\",\"scope\":\"active_window\"|\"display\",\"max_dimension\":1920|2560|3840,\"ocr_enabled\":bool,\"auto_link_ai\":bool,\"add_excluded_apps\":[\"...\"],\"remove_excluded_apps\":[\"...\"]}}`\n\
- `{{\"action\":\"set_ai\",\"auto_analyze\":bool,\"auto_title\":bool,\"export_folder\":\"/path\",\"auto_export_notes\":bool}}`\n\n\
First call `voxi_get_settings` to see my current setup, then apply the requested changes via `voxi_apply_config_actions` and confirm what was updated.\n\n\
My request:\n<describe what you want to configure in Voxi>"
        )
    } else {
        format!(
            "Ты можешь напрямую настраивать локальное приложение **Voxi** (рекордер созвонов и ИИ-разбор) через его встроенный stdio MCP-сервер (`Voxi --mcp`).\n\
НЕ используй computer use, скриншоты или клики по интерфейсу — взаимодействуй с Voxi напрямую через MCP.\n\n\
## 1. Конфиг MCP-сервера (для Codex, Claude Code, Cursor, Antigravity)\n\
```json\n{mcp_config}\n```\n\n\
## 2. Прямой вызов из терминала (если MCP ещё не добавлен в конфиг)\n\
`Voxi --mcp` принимает JSON-RPC 2.0 построчно по stdin/stdout, поэтому агент с доступом к shell может вызвать любой инструмент сразу:\n\
```bash\n\
printf '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"voxi_get_settings\",\"arguments\":{{}}}}}}\\n' | \"{exe}\" --mcp\n\
```\n\n\
## 3. Доступные MCP-инструменты\n\
- `voxi_get_settings` — прочитать текущие настройки Voxi (шаблоны, правила проектов, папки экспорта, распознавание, экран, общие флаги; API-ключи скрыты).\n\
- `voxi_apply_config_actions` — атомарно обновить `settings.json` (открытое окно Voxi подхватывает изменения автоматически, API-ключи сохраняются).\n\
- `voxi_list_recordings` — список последних созвонов (`query`, `project`, `date_from`, `date_to`, `limit`).\n\
- `voxi_search` — полнотекстовый поиск по транскриптам, заметкам и OCR экранов (`query`, `project`, `date_from`, `date_to`, `include_ocr`, `limit`).\n\
- `voxi_get_timeline` — хронология созвонов и саммари (`project`, `date_from`, `date_to`, `limit`).\n\
- `voxi_list_action_items` — список задач из созвонов (`owner`, `done`, `date_from`, `date_to`, `limit`).\n\
- `voxi_list_projects` — список правил проектов и количества созвонов.\n\
- `voxi_get_screenshots` — список скриншотов созвона с таймкодами, OCR и подписями (`conversation_id`).\n\
- `voxi_get_recording` — прочитать транскрипт и Markdown-заметки созвона (`conversation_id`, `include_transcript`).\n\
- `voxi_export_notes` — экспортировать заметки созвона в `.md` (`conversation_id`, опционально `target_dir`).\n\n\
## 4. Допустимые `actions` для `voxi_apply_config_actions`\n\
- `{{\"action\":\"upsert_template\",\"id\":\"optional_slug\",\"name\":\"...\",\"filename\":\"file.md\",\"prompt\":\"...\",\"run_by_default\":true}}`\n\
- `{{\"action\":\"delete_template\",\"id\":\"...\"}}`\n\
- `{{\"action\":\"upsert_project_rule\",\"id\":\"optional_slug\",\"name\":\"Acme\",\"enabled\":true,\"match_keywords\":[\"acme\",\"спринт\"],\"template_ids\":[\"summary\",\"tasks\",\"roadmap\"],\"export_folder\":\"/path/to/meetings\",\"auto_export\":true}}`\n\
- `{{\"action\":\"delete_project_rule\",\"id\":\"...\"}}`\n\
- `{{\"action\":\"set_general\",\"audio_feedback_enabled\":bool,\"autostart_enabled\":bool,\"start_hidden\":bool,\"retention_days\":number,\"clear_retention\":bool,\"ui_language\":\"ru\"|\"en\"}}`\n\
- `{{\"action\":\"set_speech\",\"remove_filler_words\":bool,\"model_unload_timeout_secs\":number,\"language\":\"auto\"|\"ru\"|\"en\",\"add_vocabulary\":[\"...\"],\"remove_vocabulary\":[\"...\"]}}`\n\
- `{{\"action\":\"set_screen\",\"mode\":\"off\"|\"manual\"|\"auto\",\"scope\":\"active_window\"|\"display\",\"max_dimension\":1920|2560|3840,\"ocr_enabled\":bool,\"auto_link_ai\":bool,\"add_excluded_apps\":[\"...\"],\"remove_excluded_apps\":[\"...\"]}}`\n\
- `{{\"action\":\"set_ai\",\"auto_analyze\":bool,\"auto_title\":bool,\"export_folder\":\"/path\",\"auto_export_notes\":bool}}`\n\n\
Сначала вызови `voxi_get_settings`, чтобы увидеть текущие настройки, затем примени нужные изменения через `voxi_apply_config_actions` и кратко отчитайся, что настроено.\n\n\
Моя задача:\n<опиши здесь, что нужно настроить в Voxi>"
        )
    }
}

/// Parses a JSON patch response (from built-in LLM or pasted from ChatGPT/Claude)
/// and previews the resulting `AppSettings` without persisting anything yet.
pub fn parse_config_patch_response(
    current: &AppSettings,
    raw: &str,
    ui_language: &str,
) -> Result<AiConfigProposal, String> {
    let stripped = strip_think_and_fences(raw);
    let parsed: Value = extract_and_parse_json_object(&stripped).ok_or_else(|| {
        if ui_language == "en" {
            "No valid JSON configuration patch found in the response.".to_owned()
        } else {
            "Не удалось найти корректный JSON-патч настроек в ответе.".to_owned()
        }
    })?;
    let summary = parsed
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let actions: Vec<ConfigAction> = parsed
        .get("actions")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| format!("Invalid config actions: {e}"))?
        .unwrap_or_default();

    if actions.is_empty() {
        return Err(if ui_language == "en" {
            "AI proposed no configuration changes for this request.".to_owned()
        } else {
            "ИИ не предложил изменений настроек по этому запросу.".to_owned()
        });
    }

    let (next_settings, changes) = apply_config_actions(current, &actions);
    Ok(AiConfigProposal {
        summary: if summary.is_empty() {
            changes.join("; ")
        } else {
            summary
        },
        changes,
        actions,
        next_settings,
    })
}

pub fn propose_settings_patch(
    current: &AppSettings,
    instruction: &str,
    ui_language: &str,
    log_path: Option<&Path>,
) -> Result<AiConfigProposal, String> {
    if current.ai.provider == AiProvider::Disabled {
        return Err("AI provider is disabled in Settings".to_owned());
    }
    let clean_inst = instruction.trim();
    if clean_inst.is_empty() {
        return Err("Instruction is empty".to_owned());
    }

    let runtime = resolve_ai_runtime(&current.ai, true, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model;
    let api_key = runtime.api_key;

    let is_local = base_url == APPLE_INTELLIGENCE_SENTINEL || is_local_url(&base_url);
    let client = build_async_client(Duration::from_secs(if is_local { 180 } else { 90 }))?;

    let state_summary = build_config_state_summary(current);
    let system_prompt = build_config_schema_instructions(ui_language);

    let user_msg = format!(
        "Current Voxi config:\n{}\n\nUser request:\n{clean_inst}",
        serde_json::to_string_pretty(&state_summary).unwrap_or_default()
    );
    let msgs = vec![json!({ "role": "user", "content": user_msg })];
    let raw = chat_completion_messages_with_budget(
        &client,
        &base_url,
        &api_key,
        &model,
        &system_prompt,
        &msgs,
        true,
        2048,
        None,
        log_path,
    )?;

    parse_config_patch_response(current, &raw, ui_language)
}

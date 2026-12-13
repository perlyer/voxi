use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use voxi_domain::{
    AnalysisActionItem, AnalysisEntity, AnalysisKeyPoint, AnalysisV1, ConversationId,
    TranscriptTurn,
};
use voxi_whisper::format_timestamp_mm_ss;

use crate::graph::AskCallContext;

const SINGLE_PASS_MAX_CHARS: usize = 12_000;
const CHUNK_MAX_CHARS: usize = 10_000;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(8);
const INFERENCE_TIMEOUT: Duration = Duration::from_secs(180);
const AI_LOG_MAX_BYTES: u64 = 256 * 1024;

pub(crate) fn append_ai_log(log_path: Option<&Path>, entry: &str) {
    let Some(path) = log_path else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= AI_LOG_MAX_BYTES {
            if let Ok(existing) = fs::read_to_string(path) {
                let tail: Vec<&str> = existing.lines().rev().take(120).collect();
                let kept: String = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
                let _ = fs::write(path, format!("{kept}\n"));
            }
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let sanitized = entry.replace(['\r', '\n'], " ");
        let _ = writeln!(file, "[{secs}] {sanitized}");
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    Disabled,
    Local,
    Cloud,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisPreset {
    #[default]
    Auto,
    Daily,
    OneOnOne,
    Client,
    Interview,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiProviderProfile {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub cached_models: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: AiProvider,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub auto_analyze: bool,
    #[serde(default)]
    pub auto_title: bool,
    #[serde(default)]
    pub analysis_preset: AnalysisPreset,
    #[serde(default)]
    pub managed_gguf_path: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, AiProviderProfile>,
    #[serde(default)]
    pub recent_models: Vec<String>,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: AiProvider::Disabled,
            base_url: "http://127.0.0.1:11434/v1".to_owned(),
            model: "qwen3:8b".to_owned(),
            api_key: String::new(),
            auto_analyze: false,
            auto_title: false,
            analysis_preset: AnalysisPreset::Auto,
            managed_gguf_path: None,
            profiles: BTreeMap::new(),
            recent_models: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LocalAiProbe {
    pub id: String,
    pub base_url: String,
    pub available: bool,
    pub models: Vec<String>,
}

pub fn probe_local_servers() -> Vec<LocalAiProbe> {
    const TARGETS: &[(&str, &str)] = &[
        ("ollama", "http://127.0.0.1:11434/v1"),
        ("lm_studio", "http://127.0.0.1:1234/v1"),
        ("llama_server", "http://127.0.0.1:8080/v1"),
        ("vllm", "http://127.0.0.1:8000/v1"),
    ];

    thread::scope(|scope| {
        let handles: Vec<_> = TARGETS
            .iter()
            .map(|(id, base_url)| {
                scope.spawn(move || {
                    let client = Client::builder()
                        .connect_timeout(Duration::from_millis(450))
                        .timeout(Duration::from_millis(900))
                        .build()
                        .ok();
                    let Some(client) = client else {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    };
                    let url = format!("{base_url}/models");
                    let Ok(resp) = client.get(&url).header("connection", "close").send() else {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    };
                    if !resp.status().is_success() {
                        return LocalAiProbe {
                            id: (*id).to_owned(),
                            base_url: (*base_url).to_owned(),
                            available: false,
                            models: Vec::new(),
                        };
                    }
                    let body = resp.text().unwrap_or_default();
                    let mut models: Vec<String> = serde_json::from_str::<ModelsListResponse>(&body)
                        .ok()
                        .and_then(|parsed| parsed.data)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|m| m.id)
                        .filter_map(|model_id| normalize_listed_model_id(&model_id))
                        .collect();
                    models.sort();
                    models.dedup();
                    models.truncate(50);
                    LocalAiProbe {
                        id: (*id).to_owned(),
                        base_url: (*base_url).to_owned(),
                        available: true,
                        models,
                    }
                })
            })
            .collect();

        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

pub fn preset_guidance(preset: AnalysisPreset, is_ru: bool) -> &'static str {
    match (preset, is_ru) {
        (AnalysisPreset::Auto, _) => "",
        (AnalysisPreset::Daily, true) => {
            "Фокус на формате дейли-синка: что сделано вчера, планы на сегодня, блокеры и кто за что отвечает."
        }
        (AnalysisPreset::Daily, false) => {
            "Focus on standup format: completed progress, today's plan, blockers, and explicit task owners."
        }
        (AnalysisPreset::OneOnOne, true) => {
            "Фокус на формате 1-on-1: обратная связь, настроение/риски выгорания, приоритеты роста и договорённости."
        }
        (AnalysisPreset::OneOnOne, false) => {
            "Focus on 1-on-1 format: feedback, morale/risks, growth goals, and follow-up commitments."
        }
        (AnalysisPreset::Client, true) => {
            "Фокус на клиентском звонке: требования клиента, согласованный скоуп, сроки, бюджет/условия и следующие шаги."
        }
        (AnalysisPreset::Client, false) => {
            "Focus on client call: client requirements, agreed scope, deadlines, pricing/constraints, and next steps."
        }
        (AnalysisPreset::Interview, true) => {
            "Фокус на техническом/наймовом интервью: сильные стороны кандидата, пробелы, ключевые ответы и итог."
        }
        (AnalysisPreset::Interview, false) => {
            "Focus on interview assessment: candidate strengths, gaps, key technical answers, and hiring signal."
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AiConnectionCheck {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RelatedCallContext {
    pub conversation_id: String,
    pub title: String,
    pub summary: String,
    pub entities: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AiMemoryContext {
    pub known_entities: Vec<(String, String)>,
    pub related_calls: Vec<RelatedCallContext>,
    pub visual_context: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SuggestedConversationLink {
    pub target_id: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalysisOutput {
    pub analysis: AnalysisV1,
    pub related_links: Vec<SuggestedConversationLink>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskHistoryTurn {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskCitation {
    pub conversation_id: String,
    pub title: String,
    pub timestamp_ms: u64,
    pub quote: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskAnswer {
    pub answer: String,
    pub citations: Vec<AskCitation>,
    pub model: String,
}

#[derive(Deserialize)]
struct ModelsListResponse {
    data: Option<Vec<ModelEntry>>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: Option<String>,
}

pub fn normalize_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("AI Base URL is empty".to_owned());
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("AI Base URL must start with http:// or https://".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
}

fn is_local_url(base_url: &str) -> bool {
    let lower = base_url.to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
}

fn is_openai_reasoning_model(base_url: &str, model: &str) -> bool {
    let lower_url = base_url.to_ascii_lowercase();
    if !lower_url.contains("openai.com") && !lower_url.contains("azure.com") {
        return false;
    }
    let m = model.trim().to_ascii_lowercase();
    let short = m.rsplit('/').next().unwrap_or(&m);
    short.starts_with("o1")
        || short.starts_with("o3")
        || short.starts_with("o4")
        || short.starts_with("gpt-5")
}

pub fn is_anthropic_url(base_url: &str) -> bool {
    base_url.to_ascii_lowercase().contains("anthropic.com")
}

fn normalize_listed_model_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

pub fn test_connection(settings: &AiSettings) -> AiConnectionCheck {
    let base_url = match normalize_base_url(&settings.base_url) {
        Ok(url) => url,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            }
        }
    };

    if settings.provider == AiProvider::Cloud && settings.api_key.trim().is_empty() {
        return AiConnectionCheck {
            ok: false,
            message: "API key is required for Cloud provider".to_owned(),
            models: Vec::new(),
        };
    }

    let client = match build_client(CONNECTION_TIMEOUT) {
        Ok(c) => c,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            }
        }
    };

    let url = format!("{base_url}/models");
    let mut req = client.get(&url).header("connection", "close");
    let key = settings.api_key.trim();
    if is_anthropic_url(&base_url) {
        req = req.header("anthropic-version", "2023-06-01");
        if !key.is_empty() {
            req = req.header("x-api-key", key);
        }
    } else if !key.is_empty() {
        req = req.bearer_auth(key);
    }

    let resp = match req.send() {
        Ok(r) => r,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: format!("Connection failed: {err}"),
                models: Vec::new(),
            }
        }
    };

    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let preview: String = body.chars().take(180).collect();
        return AiConnectionCheck {
            ok: false,
            message: if preview.trim().is_empty() {
                format!("Server returned HTTP {status}")
            } else {
                format!("HTTP {status}: {}", preview.trim())
            },
            models: Vec::new(),
        };
    }

    let mut models: Vec<String> = serde_json::from_str::<ModelsListResponse>(&body)
        .ok()
        .and_then(|parsed| parsed.data)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| m.id)
        .filter_map(|id| normalize_listed_model_id(&id))
        .collect();
    models.sort();
    models.dedup();
    models.truncate(200);

    let msg = if models.is_empty() {
        "Connected (no models listed)".to_owned()
    } else {
        format!("Connected ({} models available)", models.len())
    };
    AiConnectionCheck {
        ok: true,
        message: msg,
        models,
    }
}

pub fn format_transcript_lines(turns: &[TranscriptTurn]) -> Vec<String> {
    turns
        .iter()
        .filter_map(|turn| {
            let text = turn.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return None;
            }
            let ts = format_timestamp_mm_ss(turn.start_ms);
            Some(format!("[{ts}] {}: {text}", turn.speaker.trim()))
        })
        .collect()
}

pub fn chunk_transcript_lines(lines: &[String], max_chars: usize) -> Vec<String> {
    if lines.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(200);
    let mut chunks = Vec::new();
    let mut current = String::new();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > limit {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let chars: Vec<char> = trimmed.chars().collect();
            for part in chars.chunks(limit) {
                chunks.push(part.iter().collect());
            }
            continue;
        }

        let extra = if current.is_empty() { 0 } else { 1 };
        if current.chars().count() + extra + trimmed.chars().count() > limit {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(trimmed);
    }

    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub fn format_memory_context_block(memory: &AiMemoryContext) -> String {
    if memory.known_entities.is_empty()
        && memory.related_calls.is_empty()
        && memory.visual_context.is_empty()
    {
        return String::new();
    }
    let mut sections = Vec::new();
    if !memory.known_entities.is_empty() {
        let listed = memory
            .known_entities
            .iter()
            .take(24)
            .map(|(kind, name)| format!("{kind}:{name}"))
            .collect::<Vec<_>>()
            .join(", ");
        sections.push(format!(
            "Known canonical entities (reuse exact spelling ONLY if actually discussed in THIS call): {listed}"
        ));
    }
    if !memory.related_calls.is_empty() {
        let mut prior = vec!["Related previous calls (cite matching conversation_id in related_conversations ONLY if truly related):".to_owned()];
        for call in memory.related_calls.iter().take(3) {
            let ents = if call.entities.is_empty() {
                String::new()
            } else {
                format!(" [{}]", call.entities.join(", "))
            };
            prior.push(format!(
                "- id={} | title=\"{}\"{ents} | summary={}",
                call.conversation_id,
                cap_text(&call.title, 80),
                cap_text(&call.summary, 220),
            ));
        }
        sections.push(prior.join("\n"));
    }
    if !memory.visual_context.is_empty() {
        let mut vis = vec![
            "On-screen context from key call screenshots (use to enrich key points & entities):"
                .to_owned(),
        ];
        for line in memory.visual_context.iter().take(12) {
            vis.push(format!("- {line}"));
        }
        sections.push(vis.join("\n"));
    }
    let joined = sections.join("\n");
    joined.chars().take(2_000).collect()
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn analyze_screenshot_image(
    settings: &AiSettings,
    jpeg_bytes: &[u8],
    context_hint: &str,
    ui_language: &str,
) -> Result<String, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI provider is disabled in Settings".to_owned());
    }
    let base_url = normalize_base_url(&settings.base_url)?;
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model name is required".to_owned());
    }
    let api_key = settings.api_key.trim();
    if settings.provider == AiProvider::Cloud && api_key.is_empty() {
        return Err("API key is required for Cloud AI provider".to_owned());
    }

    let b64 = encode_base64(jpeg_bytes);
    let client = build_client(INFERENCE_TIMEOUT)?;
    let lang_hint = if ui_language.eq_ignore_ascii_case("en") {
        "Respond concisely in English (1-2 sentences)."
    } else {
        "Ответь кратко на русском языке (1-2 предложения)."
    };
    let system_prompt = format!(
        "You describe call screenshots concisely for meeting notes. {lang_hint} Focus on what is shown and any highlighted/annotated area."
    );
    let prompt_text = if context_hint.trim().is_empty() {
        "Summarize what is shown in this call screenshot.".to_owned()
    } else {
        format!(
            "Summarize what is shown in this call screenshot. Context: {}",
            cap_text(context_hint, 200)
        )
    };

    let messages = if is_anthropic_url(&base_url) {
        vec![json!({
            "role": "user",
            "content": [
                {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/jpeg",
                        "data": b64
                    }
                },
                { "type": "text", "text": prompt_text }
            ]
        })]
    } else {
        vec![json!({
            "role": "user",
            "content": [
                { "type": "text", "text": prompt_text },
                {
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:image/jpeg;base64,{b64}")
                    }
                }
            ]
        })]
    };

    let raw = chat_completion_messages_with_budget(
        &client,
        &base_url,
        api_key,
        model,
        &system_prompt,
        &messages,
        false,
        350,
        None,
        None,
    )?;
    let cleaned = raw.trim().trim_matches('"').to_owned();
    if cleaned.is_empty() {
        Err("AI response returned empty text".to_owned())
    } else {
        Ok(cleaned)
    }
}

pub fn analyze_transcript(
    conversation_id: ConversationId,
    generated_at_ms: i64,
    turns: &[TranscriptTurn],
    settings: &AiSettings,
    ui_language: &str,
    existing_title: Option<&str>,
    memory: &AiMemoryContext,
) -> Result<AnalysisOutput, String> {
    analyze_transcript_with_controls(
        conversation_id,
        generated_at_ms,
        turns,
        settings,
        ui_language,
        existing_title,
        memory,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_transcript_with_controls(
    conversation_id: ConversationId,
    generated_at_ms: i64,
    turns: &[TranscriptTurn],
    settings: &AiSettings,
    ui_language: &str,
    existing_title: Option<&str>,
    memory: &AiMemoryContext,
    cancel: Option<&AtomicBool>,
    on_stage: Option<&dyn Fn(String)>,
    log_path: Option<&Path>,
) -> Result<AnalysisOutput, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI analysis is disabled in Settings".to_owned());
    }
    let base_url = normalize_base_url(&settings.base_url)?;
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model name is required".to_owned());
    }
    let api_key = settings.api_key.trim();
    if settings.provider == AiProvider::Cloud && api_key.is_empty() {
        return Err("API key is required for Cloud AI provider".to_owned());
    }
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }

    let lines = format_transcript_lines(turns);
    if lines.is_empty() {
        return Err("Transcript has no speech turns to analyze".to_owned());
    }

    let client = build_client(INFERENCE_TIMEOUT)?;
    let full_text = lines.join("\n");
    let memory_block = format_memory_context_block(memory);
    let fallback_lang = if ui_language == "en" {
        "English"
    } else {
        "Russian"
    };
    let preset_hint = preset_guidance(settings.analysis_preset, ui_language != "en");
    let preset_section = if preset_hint.is_empty() {
        String::new()
    } else {
        format!("\nFocus: {preset_hint}")
    };

    let system_prompt = format!(
        "You analyze call transcripts. Reply in the transcript's language (if unclear, use {fallback_lang}). \
Return ONLY valid JSON matching this schema:\n\
{{\"title\":\"short call title (3-7 words)\",\"summary\":\"2-4 concise sentences\",\
\"key_points\":[{{\"timestamp\":\"MM:SS\",\"label\":\"short topic\",\"detail\":\"1 sentence\"}}],\
\"action_items\":[{{\"owner\":\"You or Other or null\",\"task\":\"clear next step\"}}],\
\"entities\":[{{\"kind\":\"project|person|company|topic\",\"name\":\"entity name\"}}],\
\"related_conversations\":[{{\"conversation_id\":\"id from prior context\",\"reason\":\"brief connection\"}}]}}\n\
Rules for entities: include ONLY projects/products, named people, companies, and topics that are ACTUALLY discussed in this call or named in Existing call title (do NOT copy unrelated names from Known canonical entities). \
NEVER include generic speaker labels (You, Other, Я, Собеседник, Собеседник 1, Speaker) or words like звонок/встреча/call.\n\
Rules for related_conversations: include an id from Related previous calls ONLY if that call is about the SAME project, feature, or direct follow-up; otherwise return [].{preset_section}"
    );

    let title_hint = existing_title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            format!(
                "Existing call title (extract main project/person if named here): \"{}\"",
                cap_text(t, 120)
            )
        })
        .unwrap_or_default();

    let context_suffix = match (title_hint.is_empty(), memory_block.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("\n\n{title_hint}"),
        (true, false) => format!("\n\n{memory_block}"),
        (false, false) => format!("\n\n{title_hint}\n{memory_block}"),
    };

    let raw_json = if full_text.chars().count() <= SINGLE_PASS_MAX_CHARS {
        if let Some(cb) = on_stage {
            cb("1/1".to_owned());
        }
        let user_prompt = format!("Analyze this call transcript:\n\n{full_text}{context_suffix}");
        let messages = [json!({ "role": "user", "content": user_prompt })];
        chat_completion_messages(
            &client,
            &base_url,
            api_key,
            model,
            &system_prompt,
            &messages,
            true,
            cancel,
            log_path,
        )?
    } else {
        let chunks = chunk_transcript_lines(&lines, CHUNK_MAX_CHARS);
        let total = chunks.len();
        let mut notes = Vec::with_capacity(total);
        let map_system = format!(
            "Summarize this transcript excerpt concisely in the transcript's language (fallback {fallback_lang}) using at most 6 brief bullet points. \
Preserve key [MM:SS] timestamps, decisions, tasks with owners, and exact names of projects/people/companies."
        );
        for (idx, chunk) in chunks.into_iter().enumerate() {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err("AI_ANALYSIS_CANCELED".to_owned());
            }
            if let Some(cb) = on_stage {
                cb(format!("{}/{total}", idx + 1));
            }
            let prompt = format!("Part {}/{total}:\n\n{chunk}", idx + 1);
            let messages = [json!({ "role": "user", "content": prompt })];
            let note = chat_completion_messages(
                &client,
                &base_url,
                api_key,
                model,
                &map_system,
                &messages,
                false,
                cancel,
                log_path,
            )?;
            let cleaned_note = strip_think_and_fences(&note);
            let source_note = if cleaned_note.is_empty() {
                note.trim()
            } else {
                cleaned_note.as_str()
            };
            let capped_note: String = source_note.chars().take(900).collect();
            notes.push(format!("### Part {}/{total}\n{capped_note}", idx + 1));
        }
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        if let Some(cb) = on_stage {
            cb("merge".to_owned());
        }
        let combined_notes: String = notes.join("\n\n").chars().take(13_500).collect();
        let reduce_prompt = format!(
            "Merge these call notes into one final JSON analysis:\n\n{combined_notes}{context_suffix}"
        );
        let messages = [json!({ "role": "user", "content": reduce_prompt })];
        chat_completion_messages(
            &client,
            &base_url,
            api_key,
            model,
            &system_prompt,
            &messages,
            true,
            cancel,
            log_path,
        )?
    };

    match parse_analysis_payload(&raw_json, conversation_id, generated_at_ms, model) {
        Ok(parsed) => Ok(parsed),
        Err(first_err) => {
            let preview: String = raw_json.chars().take(280).collect();
            append_ai_log(
                log_path,
                &format!(
                    "parse_error model={model} err={first_err} raw_len={} preview={preview:?}",
                    raw_json.chars().count()
                ),
            );
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err("AI_ANALYSIS_CANCELED".to_owned());
            }
            if let Some(cb) = on_stage {
                cb("merge".to_owned());
            }
            let reformat_system = format!(
                "Convert the meeting analysis below into a single valid JSON object matching this exact schema (no markdown fences, no commentary, start with {{ and end with }}):\n\
{{\"title\":\"short call title (3-7 words)\",\"summary\":\"2-4 concise sentences\",\
\"key_points\":[{{\"timestamp\":\"MM:SS\",\"label\":\"short topic\",\"detail\":\"1 sentence\"}}],\
\"action_items\":[{{\"owner\":\"You or Other or null\",\"task\":\"clear next step\"}}],\
\"entities\":[{{\"kind\":\"project|person|company|topic\",\"name\":\"entity name\"}}],\
\"related_conversations\":[]}}\nUse {fallback_lang} if the language is unclear."
            );
            let clipped: String = raw_json.chars().take(6_000).collect();
            let retry_messages = [json!({ "role": "user", "content": clipped })];
            if let Ok(reformatted) = chat_completion_messages(
                &client,
                &base_url,
                api_key,
                model,
                &reformat_system,
                &retry_messages,
                true,
                cancel,
                log_path,
            ) {
                if let Ok(parsed_retry) =
                    parse_analysis_payload(&reformatted, conversation_id, generated_at_ms, model)
                {
                    return Ok(parsed_retry);
                }
                let retry_preview: String = reformatted.chars().take(280).collect();
                append_ai_log(
                    log_path,
                    &format!("reformat_parse_error model={model} preview={retry_preview:?}"),
                );
            }

            if let Some(salvaged) = salvage_prose_analysis(
                &raw_json,
                conversation_id,
                generated_at_ms,
                model,
                existing_title,
            ) {
                append_ai_log(log_path, &format!("salvaged_prose model={model}"));
                return Ok(salvaged);
            }
            Err("AI_NO_JSON_OBJECT".to_owned())
        }
    }
}

pub fn generate_call_title(
    turns: &[TranscriptTurn],
    settings: &AiSettings,
    ui_language: &str,
    log_path: Option<&Path>,
) -> Result<String, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI analysis is disabled in Settings".to_owned());
    }
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model name is empty".to_owned());
    }
    let base_url = normalize_base_url(&settings.base_url)?;
    if settings.provider == AiProvider::Cloud
        && settings.api_key.trim().is_empty()
        && !is_local_url(&base_url)
    {
        return Err("API key is required for cloud AI provider".to_owned());
    }

    let full_text = format_transcript_lines(turns).join("\n");
    if full_text.trim().is_empty() {
        return Err("No transcript turns available for title generation".to_owned());
    }
    let excerpt = build_title_excerpt(&full_text);
    let fallback_lang = if ui_language == "en" {
        "English"
    } else {
        "Russian"
    };
    let system_prompt = format!(
        "Generate ONLY a concise, meaningful call title (3-7 words) based on the transcript.\n\
Match the transcript language (use {fallback_lang} if unclear).\n\
Output plain text only: no quotes, no markdown, no bullets, no prefixes like \"Title:\"."
    );
    let user_prompt = format!("Transcript:\n{excerpt}");
    let messages = [json!({ "role": "user", "content": user_prompt })];
    let client = build_client(INFERENCE_TIMEOUT)?;
    let raw = chat_completion_messages_with_budget(
        &client,
        &base_url,
        settings.api_key.trim(),
        model,
        &system_prompt,
        &messages,
        false,
        128,
        None,
        log_path,
    )?;
    clean_generated_title(&raw).ok_or_else(|| "AI title generation returned empty text".to_owned())
}

fn build_title_excerpt(full_text: &str) -> String {
    let total_chars = full_text.chars().count();
    if total_chars <= 5_000 {
        return full_text.to_owned();
    }
    let head: String = full_text.chars().take(3_500).collect();
    let mid_start = total_chars / 2;
    let mid: String = full_text.chars().skip(mid_start).take(1_500).collect();
    format!("{head}\n...\n{mid}")
}

fn clean_generated_title(raw: &str) -> Option<String> {
    let stripped = strip_think_and_fences(raw);
    let trimmed = stripped.trim();
    if let Some(Value::Object(map)) = extract_and_parse_json_object(trimmed) {
        if let Some(title) = map.get("title").and_then(Value::as_str) {
            return clean_generated_title(title);
        }
    }

    let first_line = trimmed
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut cleaned = first_line
        .trim_start_matches(['#', '*', '-', '•', ' '])
        .trim()
        .to_owned();
    for prefix in [
        "Title:",
        "title:",
        "Заголовок:",
        "заголовок:",
        "Название:",
        "название:",
    ] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            cleaned = rest.trim().to_owned();
            break;
        }
    }
    let unquoted = cleaned
        .trim_matches(|c: char| matches!(c, '*' | '_' | '"' | '\'' | '«' | '»' | '`' | '“' | '”'))
        .trim();
    let collapsed = unquoted.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = collapsed.chars().take(120).collect();
    let lower = capped.to_lowercase();
    if capped.chars().count() < 2
        || matches!(
            lower.as_str(),
            "запись" | "recording" | "без названия" | "untitled" | "call summary"
        )
    {
        return None;
    }
    Some(capped)
}

fn send_with_transient_retries<F>(
    mut attempt_fn: F,
    cancel: Option<&AtomicBool>,
) -> Result<(reqwest::StatusCode, String), String>
where
    F: FnMut() -> Result<(reqwest::StatusCode, String), String>,
{
    let delays_ms = [1_000_u64, 2_500_u64];
    for retry_idx in 0..=delays_ms.len() {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        match attempt_fn() {
            Ok((status, text)) => {
                let code = status.as_u16();
                let transient = matches!(code, 429 | 500 | 502 | 503 | 504);
                if transient && retry_idx < delays_ms.len() {
                    thread::sleep(Duration::from_millis(delays_ms[retry_idx]));
                    continue;
                }
                return Ok((status, text));
            }
            Err(err) => {
                if retry_idx < delays_ms.len() {
                    thread::sleep(Duration::from_millis(delays_ms[retry_idx]));
                    continue;
                }
                return Err(err);
            }
        }
    }
    Err("AI request failed after retries".to_owned())
}

#[allow(clippy::too_many_arguments)]
fn chat_completion_messages(
    client: &Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    json_mode: bool,
    cancel: Option<&AtomicBool>,
    log_path: Option<&Path>,
) -> Result<String, String> {
    let base_max_tokens = if json_mode { 4096_u32 } else { 1500_u32 };
    chat_completion_messages_with_budget(
        client,
        base_url,
        api_key,
        model,
        system_prompt,
        messages,
        json_mode,
        base_max_tokens,
        cancel,
        log_path,
    )
}

#[allow(clippy::too_many_arguments)]
fn chat_completion_messages_with_budget(
    client: &Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    json_mode: bool,
    base_max_tokens: u32,
    cancel: Option<&AtomicBool>,
    log_path: Option<&Path>,
) -> Result<String, String> {
    let local_endpoint = is_local_url(base_url);

    if is_anthropic_url(base_url) {
        let url = format!("{base_url}/messages");
        let body = json!({
            "model": model,
            "max_tokens": base_max_tokens,
            "temperature": 0.2,
            "system": system_prompt,
            "messages": messages,
        });
        let (status, body_text) = send_with_transient_retries(
            || {
                let mut req = client
                    .post(&url)
                    .header("anthropic-version", "2023-06-01")
                    .json(&body);
                if !api_key.is_empty() {
                    req = req.header("x-api-key", api_key);
                }
                let resp = req.send().map_err(|e| format!("AI request failed: {e}"))?;
                let status = resp.status();
                let text = resp
                    .text()
                    .map_err(|e| format!("Failed to read AI response: {e}"))?;
                Ok((status, text))
            },
            cancel,
        )?;
        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            append_ai_log(
                log_path,
                &format!("anthropic_http model={model} status={status} preview={preview:?}"),
            );
            return Err(format!(
                "AI server error (HTTP {status}): {}",
                preview.trim()
            ));
        }
        let parsed: Value = serde_json::from_str(&body_text)
            .map_err(|e| format!("Invalid AI JSON response: {e}"))?;
        if let Some(err_msg) = parsed
            .pointer("/error/message")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return Err(format!("AI server error: {}", err_msg.trim()));
        }
        let content = parsed
            .get("content")
            .ok_or_else(|| "Anthropic response missing content".to_owned())?;
        return extract_message_text(content).ok_or_else(|| {
            let stop_reason = parsed
                .get("stop_reason")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if stop_reason == "max_tokens" {
                "AI_EMPTY_REASONING_LIMIT".to_owned()
            } else {
                format!("AI response returned empty text (stop_reason={stop_reason})")
            }
        });
    }

    let url = format!("{base_url}/chat/completions");
    let reasoning_openai = is_openai_reasoning_model(base_url, model);
    let mut full_messages = Vec::with_capacity(messages.len() + 1);
    full_messages.push(json!({ "role": "system", "content": system_prompt }));
    full_messages.extend(messages.iter().cloned());

    let send_once = |with_json_format: bool,
                     with_freq_penalty: bool,
                     disable_thinking: bool,
                     token_budget: u32|
     -> Result<(reqwest::StatusCode, String), String> {
        let mut body = json!({
            "model": model,
            "messages": full_messages,
        });
        if reasoning_openai {
            body["max_completion_tokens"] = json!(token_budget);
        } else {
            body["temperature"] = json!(0.2);
            body["max_tokens"] = json!(token_budget);
        }
        if with_freq_penalty && !json_mode && !reasoning_openai {
            body["frequency_penalty"] = json!(0.25);
        }
        if with_json_format && json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }
        if disable_thinking {
            body["chat_template_kwargs"] = json!({ "enable_thinking": false });
        }

        send_with_transient_retries(
            || {
                let mut req = client.post(&url);
                if local_endpoint {
                    req = req.header("connection", "close");
                }
                req = req.json(&body);
                if !api_key.is_empty() {
                    req = req.bearer_auth(api_key);
                }

                let resp = req.send().map_err(|e| format!("AI request failed: {e}"))?;
                let status = resp.status();
                let text = resp
                    .text()
                    .map_err(|e| format!("Failed to read AI response: {e}"))?;
                Ok((status, text))
            },
            cancel,
        )
    };

    let execute_compatible = |disable_thinking: bool, token_budget: u32| -> Result<Value, String> {
        let (mut status, mut body_text) =
            send_once(json_mode, !json_mode, disable_thinking, token_budget)?;
        // If optional params (frequency_penalty / chat_template_kwargs) are rejected, keep response_format first.
        if (status.as_u16() == 400 || status.as_u16() == 422) && json_mode {
            (status, body_text) = send_once(true, false, false, token_budget)?;
        }
        if status.as_u16() == 400 || status.as_u16() == 422 {
            (status, body_text) = send_once(false, false, false, token_budget)?;
        }

        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            append_ai_log(
                log_path,
                &format!("openai_http model={model} json_mode={json_mode} status={status} preview={preview:?}"),
            );
            return Err(format!(
                "AI server error (HTTP {status}): {}",
                preview.trim()
            ));
        }
        let parsed: Value = serde_json::from_str(&body_text)
            .map_err(|e| format!("Invalid AI JSON response: {e}"))?;
        if let Some(err_obj) = parsed.get("error") {
            let msg = err_obj
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown provider error");
            return Err(format!("AI server error: {}", msg.trim()));
        }
        Ok(parsed)
    };

    // For local servers running Qwen3/thinking models, disable thinking upfront when safe, falling back on 400.
    let mut parsed = execute_compatible(local_endpoint, base_max_tokens)?;
    let extract_choice = |val: &Value| -> Result<Option<String>, String> {
        let choice = val
            .pointer("/choices/0")
            .ok_or_else(|| "AI response missing choices[0]".to_owned())?;
        let message = choice
            .get("message")
            .ok_or_else(|| "AI response missing choices[0].message".to_owned())?;
        if let Some(text) = message.get("content").and_then(extract_message_text) {
            return Ok(Some(text));
        }
        Ok(None)
    };

    let finish_reason = parsed
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
        .unwrap_or("");
    let has_reasoning = parsed
        .pointer("/choices/0/message/reasoning_content")
        .or_else(|| parsed.pointer("/choices/0/message/reasoning"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());

    let first_text = extract_choice(&parsed)?;
    let needs_length_retry = match (&first_text, json_mode, finish_reason) {
        (Some(text), true, "length") => {
            let cleaned = strip_think_and_fences(text);
            extract_and_parse_json_object(&cleaned).is_none()
        }
        (Some(_), _, _) => false,
        (None, _, _) => finish_reason == "length" || has_reasoning,
    };

    if let Some(text) = &first_text {
        if !needs_length_retry {
            return Ok(text.clone());
        }
    }

    // If reasoning/length exhausted the output budget or truncated JSON, retry once with a larger budget.
    if (needs_length_retry || finish_reason == "length" || has_reasoning)
        && !cancel.is_some_and(|c| c.load(Ordering::Acquire))
    {
        append_ai_log(
            log_path,
            &format!(
                "retry_budget model={model} json_mode={json_mode} finish_reason={finish_reason} has_reasoning={has_reasoning} first_len={}",
                first_text.as_deref().map_or(0, str::len)
            ),
        );
        let retry_budget = base_max_tokens.saturating_mul(2).min(8192);
        parsed = execute_compatible(true, retry_budget)?;
        if let Some(text) = extract_choice(&parsed)? {
            return Ok(text);
        }
    }

    if let Some(text) = first_text {
        return Ok(text);
    }

    let diag = diagnose_empty_openai_response(&parsed);
    append_ai_log(
        log_path,
        &format!("empty_choice model={model} json_mode={json_mode} diag={diag}"),
    );
    Err(diag)
}

fn diagnose_empty_openai_response(parsed: &Value) -> String {
    let finish_reason = parsed
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if let Some(refusal) = parsed
        .pointer("/choices/0/message/refusal")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("AI_REFUSAL: {refusal}");
    }
    if finish_reason == "content_filter" {
        return "AI_CONTENT_FILTERED".to_owned();
    }
    let has_reasoning = parsed
        .pointer("/choices/0/message/reasoning_content")
        .or_else(|| parsed.pointer("/choices/0/message/reasoning"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if finish_reason == "length" || has_reasoning {
        return "AI_EMPTY_REASONING_LIMIT".to_owned();
    }
    format!("AI response returned empty text (finish_reason={finish_reason})")
}

fn extract_message_text(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let joined = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = joined.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    None
}

pub fn parse_timestamp_ms(raw: &str) -> Option<u64> {
    let cleaned = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if cleaned.is_empty() {
        return None;
    }
    let first = cleaned.split(['-', '–', '—']).next()?.trim();
    let parts: Vec<&str> = first.split(':').collect();
    let parse_sec = |s: &str| -> Option<u64> {
        let whole = s.trim().split('.').next()?.trim();
        whole.parse::<u64>().ok()
    };
    match parts.as_slice() {
        [mm, ss] => {
            let m = mm.trim().parse::<u64>().ok()?;
            let s = parse_sec(ss)?;
            Some(m.saturating_mul(60).saturating_add(s).saturating_mul(1_000))
        }
        [hh, mm, ss] => {
            let h = hh.trim().parse::<u64>().ok()?;
            let m = mm.trim().parse::<u64>().ok()?;
            let s = parse_sec(ss)?;
            Some(
                h.saturating_mul(3_600)
                    .saturating_add(m.saturating_mul(60))
                    .saturating_add(s)
                    .saturating_mul(1_000),
            )
        }
        _ => None,
    }
}

fn strip_tag_block(text: &mut String, open_tag: &str, close_tag: &str) {
    loop {
        let lower = text.to_ascii_lowercase();
        let Some(start) = lower.find(open_tag) else {
            break;
        };
        if let Some(rel_end) = lower[start..].find(close_tag) {
            let end = start + rel_end + close_tag.len();
            text.replace_range(start..end, " ");
        } else {
            text.truncate(start);
            break;
        }
    }
}

fn strip_think_and_fences(raw: &str) -> String {
    let mut text = raw.to_owned();
    strip_tag_block(&mut text, "<think>", "</think>");
    strip_tag_block(&mut text, "<thought>", "</thought>");
    let trimmed = text.trim();

    let mut search_from = 0_usize;
    let mut first_block: Option<&str> = None;
    while let Some(rel_start) = trimmed[search_from..].find("```") {
        let after_fence = &trimmed[search_from + rel_start + 3..];
        let Some(nl) = after_fence.find('\n') else {
            break;
        };
        let lang = after_fence[..nl].trim().to_ascii_lowercase();
        let body_start = &after_fence[nl + 1..];
        let (body, next_offset) = if let Some(rel_end) = body_start.find("```") {
            let b = body_start[..rel_end].trim();
            let consumed = search_from + rel_start + 3 + nl + 1 + rel_end + 3;
            (b, consumed)
        } else {
            (body_start.trim(), trimmed.len())
        };
        if !body.is_empty() {
            if lang == "json" || body.contains('{') {
                return body.to_owned();
            }
            if first_block.is_none() {
                first_block = Some(body);
            }
        }
        if next_offset <= search_from || next_offset >= trimmed.len() {
            break;
        }
        search_from = next_offset;
    }

    if let Some(block) = first_block {
        return block.to_owned();
    }
    trimmed.to_owned()
}

fn repair_relaxed_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let mut in_string = false;
    let mut escaped = false;
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    for i in 0..len {
        let ch = chars[i];
        if in_string {
            if escaped {
                escaped = false;
                out.push(ch);
                continue;
            }
            match ch {
                '\\' => {
                    escaped = true;
                    out.push(ch);
                }
                '"' => {
                    in_string = false;
                    out.push(ch);
                }
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push(' '),
                c => out.push(c),
            }
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < len && chars[j].is_whitespace() {
                j += 1;
            }
            if j < len && matches!(chars[j], '}' | ']') {
                continue;
            }
        }
        if ch == '"' {
            in_string = true;
        }
        out.push(ch);
    }
    out
}

fn close_truncated_json(input: &str) -> String {
    let mut out = repair_relaxed_json(input);
    let mut stack: Vec<char> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for ch in out.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' if stack.last().copied() == Some(ch) => {
                stack.pop();
            }
            _ => {}
        }
    }
    if in_string {
        if escaped {
            out.push('\\');
        }
        out.push('"');
    }
    let trimmed = out.trim_end();
    if trimmed.ends_with(',') {
        out.truncate(trimmed.len() - 1);
    } else if trimmed.ends_with(':') {
        out.push_str("null");
    }
    while let Some(closing) = stack.pop() {
        out.push(closing);
    }
    out
}

fn extract_outer_json_object(text: &str) -> Option<&str> {
    let mut search_from = 0_usize;
    while let Some(rel_start) = text[search_from..].find('{') {
        let start = search_from + rel_start;
        let mut depth = 0_usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut found_end = None;

        for (idx, ch) in text[start..].char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        found_end = Some(start + idx + ch.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = found_end {
            let candidate = &text[start..end];
            if serde_json::from_str::<Value>(candidate).is_ok() {
                return Some(candidate);
            }
            let repaired = repair_relaxed_json(candidate);
            if serde_json::from_str::<Value>(&repaired).is_ok() {
                return Some(candidate);
            }
            search_from = start + 1;
        } else {
            break;
        }
    }
    None
}

fn extract_and_parse_json_object(text: &str) -> Option<Value> {
    if let Some(slice) = extract_outer_json_object(text) {
        if let Ok(v) = serde_json::from_str::<Value>(slice) {
            return Some(v);
        }
        let repaired = repair_relaxed_json(slice);
        if let Ok(v) = serde_json::from_str::<Value>(&repaired) {
            return Some(v);
        }
    }
    if let Some(start) = text.find('{') {
        let repaired = repair_relaxed_json(&text[start..]);
        if let Ok(v) = serde_json::from_str::<Value>(&repaired) {
            return Some(v);
        }
        let closed = close_truncated_json(&text[start..]);
        if let Ok(v) = serde_json::from_str::<Value>(&closed) {
            if v.is_object() {
                return Some(v);
            }
        }
    }
    None
}

fn salvage_prose_analysis(
    raw: &str,
    conversation_id: ConversationId,
    generated_at_ms: i64,
    model: &str,
    existing_title: Option<&str>,
) -> Option<AnalysisOutput> {
    let cleaned = strip_think_and_fences(raw);
    let trimmed = cleaned.trim();
    if trimmed.chars().count() < 40 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ai server error")
        || lower.starts_with("ai request failed")
        || lower.starts_with("invalid ai")
    {
        return None;
    }
    let first_heading = trimmed
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '*', '-', ' ']).trim())
        .find(|l| !l.is_empty() && l.chars().count() <= 80);
    let title = existing_title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .or(first_heading)
        .map(|s| cap_text(s, 140))
        .unwrap_or_else(|| "Voxi Call Summary".to_owned());
    let summary = cap_text(trimmed, 1_500);
    if summary.is_empty() {
        return None;
    }
    Some(AnalysisOutput {
        analysis: AnalysisV1 {
            schema_version: 1,
            conversation_id,
            generated_at_ms,
            model: model.to_owned(),
            title,
            summary,
            key_points: Vec::new(),
            action_items: Vec::new(),
            entities: Vec::new(),
        },
        related_links: Vec::new(),
    })
}

fn cap_text(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

pub fn is_placeholder_entity_name(raw: &str) -> bool {
    let lower = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if lower.is_empty() {
        return true;
    }
    if matches!(
        lower.as_str(),
        "you"
            | "other"
            | "я"
            | "вы"
            | "speaker"
            | "собеседник"
            | "участник"
            | "user"
            | "assistant"
            | "unknown"
            | "неизвестный"
            | "interviewer"
            | "интервьюер"
            | "встреча"
            | "звонок"
            | "созвон"
            | "call"
            | "meeting"
            | "проект"
            | "project"
    ) {
        return true;
    }
    for prefix in ["собеседник ", "speaker ", "participant ", "участник "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.trim().chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

pub fn parse_analysis_payload(
    raw: &str,
    conversation_id: ConversationId,
    generated_at_ms: i64,
    model: &str,
) -> Result<AnalysisOutput, String> {
    let cleaned = strip_think_and_fences(raw);
    let value = extract_and_parse_json_object(&cleaned)
        .ok_or_else(|| "AI response did not contain a JSON object".to_owned())?;

    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(|s| cap_text(s, 140))
        .unwrap_or_default();
    let summary = value
        .get("summary")
        .and_then(Value::as_str)
        .map(|s| cap_text(s, 1_500))
        .unwrap_or_default();

    if title.is_empty() && summary.is_empty() {
        return Err("AI returned empty title and summary".to_owned());
    }

    let key_points = value
        .get("key_points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let timestamp_ms = item
                .get("timestamp_ms")
                .and_then(Value::as_u64)
                .or_else(|| {
                    item.get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_timestamp_ms)
                })
                .unwrap_or(0);
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 120))
                .unwrap_or_default();
            let detail = item
                .get("detail")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 400))
                .unwrap_or_default();
            if label.is_empty() && detail.is_empty() {
                return None;
            }
            Some(AnalysisKeyPoint {
                timestamp_ms,
                label: if label.is_empty() {
                    detail.chars().take(48).collect()
                } else {
                    label
                },
                detail,
            })
        })
        .take(16)
        .collect::<Vec<_>>();

    let action_items = value
        .get("action_items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            if let Some(task) = item.as_str() {
                let task = cap_text(task, 400);
                return (!task.is_empty()).then_some(AnalysisActionItem { owner: None, task });
            }
            let task = item
                .get("task")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 400))?;
            if task.is_empty() {
                return None;
            }
            let owner = item
                .get("owner")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 64))
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"));
            Some(AnalysisActionItem { owner, task })
        })
        .take(24)
        .collect::<Vec<_>>();

    let mut seen_entities = HashSet::new();
    let entities = value
        .get("entities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let (raw_kind, raw_name) = if let Some(name) = item.as_str() {
                ("topic", name)
            } else {
                let name = item.get("name").and_then(Value::as_str)?;
                let kind = item.get("kind").and_then(Value::as_str).unwrap_or("topic");
                (kind, name)
            };
            let name = cap_text(raw_name, 80);
            if is_placeholder_entity_name(&name) {
                return None;
            }
            let normalized_kind = match raw_kind.trim().to_ascii_lowercase().as_str() {
                "project" | "person" | "company" | "topic" => raw_kind.trim().to_ascii_lowercase(),
                _ => "topic".to_owned(),
            };
            let dedup_key = (normalized_kind.clone(), name.to_lowercase());
            if !seen_entities.insert(dedup_key) {
                return None;
            }
            Some(AnalysisEntity {
                kind: normalized_kind,
                name,
            })
        })
        .take(24)
        .collect::<Vec<_>>();

    let mut seen_links = HashSet::new();
    let related_links = value
        .get("related_conversations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let target_id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 80))?;
            if target_id.is_empty() || !seen_links.insert(target_id.clone()) {
                return None;
            }
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 180))
                .unwrap_or_default();
            Some(SuggestedConversationLink {
                target_id,
                reason: if reason.is_empty() {
                    "Related topic".to_owned()
                } else {
                    reason
                },
            })
        })
        .take(6)
        .collect::<Vec<_>>();

    Ok(AnalysisOutput {
        analysis: AnalysisV1::new(
            conversation_id,
            generated_at_ms,
            model.to_owned(),
            title,
            summary,
            key_points,
            action_items,
            entities,
        ),
        related_links,
    })
}

pub fn render_analysis_markdown(analysis: &AnalysisV1, ui_language: &str) -> String {
    let is_en = ui_language.eq_ignore_ascii_case("en");
    let mut lines = Vec::new();
    let heading = if analysis.title.trim().is_empty() {
        if is_en {
            "Call Analysis"
        } else {
            "Разбор разговора"
        }
    } else {
        analysis.title.trim()
    };
    lines.push(format!("# {heading}"));
    lines.push(String::new());

    if !analysis.summary.trim().is_empty() {
        lines.push(analysis.summary.trim().to_owned());
        lines.push(String::new());
    }

    if !analysis.key_points.is_empty() {
        lines.push(if is_en {
            "## Key Points".to_owned()
        } else {
            "## Опорные точки".to_owned()
        });
        for kp in &analysis.key_points {
            let ts = format_timestamp_mm_ss(kp.timestamp_ms);
            if kp.detail.trim().is_empty() {
                lines.push(format!("- `[{ts}]` **{}**", kp.label));
            } else {
                lines.push(format!("- `[{ts}]` **{}** — {}", kp.label, kp.detail));
            }
        }
        lines.push(String::new());
    }

    if !analysis.action_items.is_empty() {
        lines.push(if is_en {
            "## Action Items".to_owned()
        } else {
            "## Договорённости".to_owned()
        });
        for item in &analysis.action_items {
            match &item.owner {
                Some(owner) if !owner.trim().is_empty() => {
                    lines.push(format!("- [ ] **{owner}:** {}", item.task));
                }
                _ => {
                    lines.push(format!("- [ ] {}", item.task));
                }
            }
        }
        lines.push(String::new());
    }

    if !analysis.entities.is_empty() {
        lines.push(if is_en {
            "## Topics & Entities".to_owned()
        } else {
            "## Темы и сущности".to_owned()
        });
        let tags = analysis
            .entities
            .iter()
            .map(|e| format!("`{}:{}`", e.kind, e.name))
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(tags);
        lines.push(String::new());
    }

    lines.join("\n")
}

pub fn answer_question(
    settings: &AiSettings,
    question: &str,
    history: &[AskHistoryTurn],
    contexts: &[AskCallContext],
    ui_language: &str,
) -> Result<AskAnswer, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI provider is disabled. Configure local or cloud AI in Settings.".to_owned());
    }
    let clean_question = question.trim();
    if clean_question.is_empty() {
        return Err("Question is empty.".to_owned());
    }
    if contexts.is_empty() {
        return Err("No recordings available to search yet.".to_owned());
    }

    let base_url = normalize_base_url(&settings.base_url)?;
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model is empty. Select a model in Settings.".to_owned());
    }
    let api_key = settings.api_key.trim();
    if settings.provider == AiProvider::Cloud && api_key.is_empty() {
        return Err("API key is required for cloud AI provider.".to_owned());
    }

    let lang_instruction = if ui_language.eq_ignore_ascii_case("en") {
        "Respond strictly in English."
    } else {
        "Отвечай строго на русском языке."
    };

    let system_prompt = format!(
        "You are Voxi, a private local meeting memory assistant. Answer the user's question ONLY from the provided call records and transcripts. {lang_instruction} Return valid JSON only (no markdown fences) with schema: {{\"answer\": string, \"citations\": [{{\"conversation_id\": string, \"timestamp\": \"MM:SS\", \"quote\": string}}]}}. Only cite exact conversation_id values and [MM:SS] timestamps present in the context. If the answer isn't in the transcripts, say so honestly."
    );

    let mut prompt = String::new();
    prompt.push_str("=== CALL CONTEXT ===\n");
    for ctx in contexts {
        if prompt.chars().count() >= 13_500 {
            break;
        }
        prompt.push_str(&format!(
            "\nCALL id=\"{}\" title=\"{}\"\n",
            ctx.conversation_id, ctx.title
        ));
        if !ctx.summary.trim().is_empty() {
            prompt.push_str(&format!("Summary: {}\n", cap_text(&ctx.summary, 600)));
        }
        if !ctx.entities.is_empty() {
            prompt.push_str(&format!("Entities: {}\n", ctx.entities.join(", ")));
        }
        if !ctx.action_items.is_empty() {
            prompt.push_str("Action items:\n");
            for item in ctx.action_items.iter().take(6) {
                prompt.push_str(&format!("- {}\n", cap_text(item, 220)));
            }
        }
        if !ctx.excerpts.is_empty() {
            prompt.push_str("Transcript excerpts:\n");
            for line in &ctx.excerpts {
                if prompt.chars().count() + line.chars().count() > 14_000 {
                    break;
                }
                prompt.push_str(line);
                prompt.push('\n');
            }
        }
    }

    let mut messages = Vec::new();
    if !history.is_empty() {
        let start = history.len().saturating_sub(4);
        for turn in &history[start..] {
            let role = if turn.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let content = cap_text(&turn.content, 500);
            if !content.is_empty() {
                messages.push(json!({ "role": role, "content": content }));
            }
        }
    }
    messages.push(json!({
        "role": "user",
        "content": format!("{prompt}\n=== QUESTION ===\n{clean_question}")
    }));

    let client = build_client(INFERENCE_TIMEOUT)?;
    let raw = chat_completion_messages(
        &client,
        &base_url,
        api_key,
        model,
        &system_prompt,
        &messages,
        true,
        None,
        None,
    )?;

    Ok(parse_ask_answer(&raw, contexts, model))
}

pub fn parse_ask_answer(raw: &str, contexts: &[AskCallContext], model: &str) -> AskAnswer {
    let cleaned = strip_think_and_fences(raw);
    let parsed_value = extract_and_parse_json_object(&cleaned);

    let Some(value) = parsed_value else {
        let fallback = if cleaned.is_empty() {
            raw.trim().to_owned()
        } else {
            cleaned
        };
        return AskAnswer {
            answer: fallback,
            citations: Vec::new(),
            model: model.to_owned(),
        };
    };

    let answer = value
        .get("answer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            value
                .get("response")
                .or_else(|| value.get("summary"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| "Не удалось сформировать текстовый ответ.".to_owned())
        });

    let titles_by_id: std::collections::HashMap<&str, &str> = contexts
        .iter()
        .map(|c| (c.conversation_id.as_str(), c.title.as_str()))
        .collect();
    let default_ctx = contexts.first();

    let mut seen_citations = HashSet::new();
    let citations = value
        .get("citations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let raw_id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let (conv_id, title) = if let Some(title) = titles_by_id.get(raw_id) {
                (raw_id.to_owned(), (*title).to_owned())
            } else if raw_id.is_empty() && contexts.len() == 1 {
                let single = default_ctx?;
                (single.conversation_id.clone(), single.title.clone())
            } else {
                return None;
            };

            let timestamp_ms = item
                .get("timestamp")
                .and_then(|v| {
                    v.as_str().and_then(parse_timestamp_ms).or_else(|| {
                        v.as_u64().map(|n| {
                            if n >= 20_000 {
                                n
                            } else {
                                n.saturating_mul(1_000)
                            }
                        })
                    })
                })
                .or_else(|| item.get("timestamp_ms").and_then(Value::as_u64))
                .unwrap_or(0);

            let quote = item
                .get("quote")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 220))
                .unwrap_or_default();

            let dedup = (conv_id.clone(), timestamp_ms / 1_000);
            if !seen_citations.insert(dedup) {
                return None;
            }
            Some(AskCitation {
                conversation_id: conv_id,
                title,
                timestamp_ms,
                quote,
            })
        })
        .take(8)
        .collect();

    AskAnswer {
        answer,
        citations,
        model: model.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_transcript_without_splitting_lines() {
        let lines = (0..10)
            .map(|i| format!("[00:{i:02}] You: Message number {i} with enough words to fill space"))
            .collect::<Vec<_>>();
        let chunks = chunk_transcript_lines(&lines, 220);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 220);
        }
        let rejoined = chunks.join("\n");
        assert_eq!(rejoined, lines.join("\n"));
    }

    #[test]
    fn parses_timestamps_cleanly() {
        assert_eq!(parse_timestamp_ms("00:05"), Some(5_000));
        assert_eq!(parse_timestamp_ms("[12:34]"), Some((12 * 60 + 34) * 1_000));
        assert_eq!(parse_timestamp_ms("01:15.5"), Some(75_000));
        assert_eq!(parse_timestamp_ms("01:15-01:30"), Some(75_000));
        assert_eq!(
            parse_timestamp_ms("1:02:03"),
            Some((3_600 + 120 + 3) * 1_000)
        );
        assert_eq!(parse_timestamp_ms("invalid"), None);
    }

    #[test]
    fn diagnoses_empty_reasoning_responses_and_strips_thought_tags() {
        let reasoning_exhausted = json!({
            "choices": [{
                "finish_reason": "length",
                "message": {
                    "content": "",
                    "reasoning_content": "long internal chain of thought"
                }
            }]
        });
        assert_eq!(
            diagnose_empty_openai_response(&reasoning_exhausted),
            "AI_EMPTY_REASONING_LIMIT"
        );

        let filtered = json!({
            "choices": [{
                "finish_reason": "content_filter",
                "message": { "content": null }
            }]
        });
        assert_eq!(
            diagnose_empty_openai_response(&filtered),
            "AI_CONTENT_FILTERED"
        );

        let cleaned = strip_think_and_fences(
            "<THOUGHT>internal</THOUGHT>Here is the result:\n```json\n{\"a\":1}\n```",
        );
        assert_eq!(cleaned, "{\"a\":1}");
        assert_eq!(
            extract_outer_json_object("Note {bad} then {\"ok\": true}"),
            Some("{\"ok\": true}")
        );
    }

    #[test]
    fn parses_analysis_json_with_fences_think_and_string_fallbacks() {
        let raw = r#"<think>thinking silently</think>
```json
{
  "title": "  Архитектура   Этапа 2 ",
  "summary": "Обсудили локальный ИИ-разбор и единый JSON.",
  "key_points": [
    { "timestamp": "01:15", "label": "Формат ответа", "detail": "Один JSON-запрос." }
  ],
  "action_items": [
    "Проверить Ollama",
    { "owner": "You", "task": "Добавить chunking" }
  ],
  "entities": [
    { "kind": "project", "name": "Voxi" },
    { "kind": "PROJECT", "name": "voxi" },
    { "kind": "person", "name": "Я" },
    { "kind": "person", "name": "Собеседник 1" },
    { "kind": "person", "name": "You" },
    { "kind": "unknown_kind", "name": "Map-Reduce" },
    "Ollama"
  ],
  "related_conversations": [
    { "conversation_id": "0194b1a0-1000-7000-8000-000000000002", "reason": "Обсуждали ту же схему памяти" }
  ]
}
```"#;

        let conv_id = ConversationId::new();
        let output = parse_analysis_payload(raw, conv_id, 1_700_000_000_000, "qwen2.5:3b").unwrap();
        let parsed = &output.analysis;
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.title, "Архитектура Этапа 2");
        assert_eq!(parsed.key_points.len(), 1);
        assert_eq!(parsed.key_points[0].timestamp_ms, 75_000);
        assert_eq!(parsed.action_items.len(), 2);
        assert_eq!(parsed.action_items[0].owner, None);
        assert_eq!(parsed.action_items[1].owner.as_deref(), Some("You"));
        assert_eq!(parsed.entities.len(), 3);
        assert_eq!(parsed.entities[0].kind, "project");
        assert_eq!(parsed.entities[1].kind, "topic");
        assert_eq!(parsed.entities[2].name, "Ollama");
        assert_eq!(output.related_links.len(), 1);
        assert_eq!(
            output.related_links[0].reason,
            "Обсуждали ту же схему памяти"
        );

        let md = render_analysis_markdown(parsed, "ru");
        assert!(md.contains("# Архитектура Этапа 2"));
        assert!(md.contains("`[01:15]`"));
        assert!(md.contains("- [ ] **You:** Добавить chunking"));

        let md_en = render_analysis_markdown(parsed, "en");
        assert!(md_en.contains("## Key Points"));
        assert!(md_en.contains("## Action Items"));
        assert!(md_en.contains("## Topics & Entities"));

        let mem_block = format_memory_context_block(&AiMemoryContext {
            known_entities: vec![("project".to_owned(), "Voxi".to_owned())],
            related_calls: vec![RelatedCallContext {
                conversation_id: "c-prev".to_owned(),
                title: "Stage 1 Review".to_owned(),
                summary: "Shipped onboarding".to_owned(),
                entities: vec!["Voxi".to_owned()],
            }],
            visual_context: vec!["[01:15] Figma — Architecture".to_owned()],
        });
        assert!(mem_block.contains("project:Voxi"));
        assert!(mem_block.contains("c-prev"));
        assert!(mem_block.contains("Figma"));
        assert_eq!(encode_base64(b"voxi"), "dm94aQ==");
    }

    #[test]
    fn detects_anthropic_urls_and_normalizes_listed_models() {
        assert!(is_anthropic_url("https://api.anthropic.com/v1"));
        assert!(!is_anthropic_url("https://openrouter.ai/api/v1"));
        assert_eq!(
            normalize_listed_model_id("models/gemini-2.5-flash"),
            Some("gemini-2.5-flash".to_owned())
        );
        assert_eq!(normalize_listed_model_id("   "), None);

        let content = json!([{"type": "text", "text": "{\"title\":\"Test\"}"}]);
        assert_eq!(
            extract_message_text(&content).as_deref(),
            Some("{\"title\":\"Test\"}")
        );
    }

    #[test]
    fn parses_ask_answer_and_rejects_unknown_conversation_ids() {
        let contexts = vec![AskCallContext {
            conversation_id: "c1".to_owned(),
            title: "Design Sync".to_owned(),
            created_at_ms: 1_000,
            summary: "Discussed WAV cache".to_owned(),
            entities: vec!["Voxi".to_owned()],
            action_items: vec![],
            excerpts: vec!["[02:15] You: Let's cache WAV in audio-cache".to_owned()],
        }];
        let raw = r#"<think>checking</think>```json
        {
          "answer": "Decided to cache decoded WAV files.",
          "citations": [
            {"conversation_id": "c1", "timestamp": "02:15", "quote": "Let's cache WAV in audio-cache"},
            {"conversation_id": "hallucinated-id", "timestamp": "09:00", "quote": "fake"}
          ]
        }```"#;
        let parsed = parse_ask_answer(raw, &contexts, "qwen3:8b");
        assert_eq!(parsed.answer, "Decided to cache decoded WAV files.");
        assert_eq!(parsed.citations.len(), 1);
        assert_eq!(parsed.citations[0].conversation_id, "c1");
        assert_eq!(parsed.citations[0].timestamp_ms, 135_000);
    }

    #[test]
    fn preset_guidance_produces_distinct_instructions_for_each_preset() {
        assert!(preset_guidance(AnalysisPreset::Auto, true).is_empty());
        let presets = [
            AnalysisPreset::Daily,
            AnalysisPreset::OneOnOne,
            AnalysisPreset::Client,
            AnalysisPreset::Interview,
        ];
        let mut seen = HashSet::new();
        for p in presets {
            let ru = preset_guidance(p, true);
            let en = preset_guidance(p, false);
            assert!(!ru.is_empty());
            assert!(!en.is_empty());
            assert!(seen.insert(ru));
            assert!(seen.insert(en));
        }
    }

    #[test]
    fn ai_settings_supports_legacy_and_profile_memory_serialization() {
        let legacy: AiSettings = serde_json::from_str(
            r#"{
              "provider": "local",
              "base_url": "http://127.0.0.1:11434/v1",
              "model": "qwen3:8b",
              "api_key": "",
              "auto_analyze": true
            }"#,
        )
        .unwrap();
        assert!(legacy.profiles.is_empty());
        assert!(legacy.recent_models.is_empty());

        let mut with_profiles = legacy.clone();
        with_profiles.recent_models = vec!["qwen3:14b".to_owned(), "gpt-4o-mini".to_owned()];
        with_profiles.profiles.insert(
            "cloud:openai".to_owned(),
            AiProviderProfile {
                base_url: "https://api.openai.com/v1".to_owned(),
                model: "gpt-4o-mini".to_owned(),
                api_key: "sk-test".to_owned(),
                cached_models: vec!["gpt-4o-mini".to_owned(), "gpt-4.1".to_owned()],
            },
        );
        let roundtrip: AiSettings =
            serde_json::from_str(&serde_json::to_string(&with_profiles).unwrap()).unwrap();
        assert_eq!(roundtrip, with_profiles);

        let probes = probe_local_servers();
        assert_eq!(probes.len(), 4);
    }

    #[test]
    fn repairs_relaxed_truncated_and_multi_fence_json_payloads() {
        let conv_id = ConversationId::new();

        // 1. Multiple code fences where first fence is plain text and second is JSON with raw newlines & trailing comma.
        let multi_fence = r#"Вот разбор:
```text
черновик заметок
```
```json
{
  "title": "Архитектура QTrader",
  "summary": "Первая строка
вторая строка ответа.",
  "key_points": [{"timestamp": "01:20", "label": "Деплой", "detail": "Обновили пайплайн",},],
  "action_items": [],
  "entities": [{"kind": "project", "name": "QTrader"},],
}
```"#;
        let parsed = parse_analysis_payload(multi_fence, conv_id, 123, "deepseek-flash").unwrap();
        assert_eq!(parsed.analysis.title, "Архитектура QTrader");
        assert!(parsed
            .analysis
            .summary
            .contains("Первая строка вторая строка"));
        assert_eq!(parsed.analysis.key_points.len(), 1);
        assert_eq!(parsed.analysis.entities[0].name, "QTrader");

        // 2. Truncated JSON missing closing braces due to length cap.
        let truncated = r#"{"title":"Синк","summary":"Обсудили стабильность релизов.","key_points":[{"timestamp":"00:30","label":"Трей","detail":"Починили таймер"#;
        let parsed_trunc =
            parse_analysis_payload(truncated, conv_id, 123, "deepseek-flash").unwrap();
        assert_eq!(parsed_trunc.analysis.title, "Синк");
        assert_eq!(parsed_trunc.analysis.key_points.len(), 1);

        // 3. Prose salvage fallback when model ignores JSON formatting entirely.
        let prose = "Созвон по выпуску Voxi 0.3.0. Обсудили автоподхват локальных моделей и стабилизацию длинных звонков.";
        let salvaged =
            salvage_prose_analysis(prose, conv_id, 123, "deepseek-flash", Some("Запись 14:16"))
                .unwrap();
        assert_eq!(salvaged.analysis.title, "Запись 14:16");
        assert!(salvaged
            .analysis
            .summary
            .contains("автоподхват локальных моделей"));
    }

    #[test]
    fn cleans_generated_call_titles_from_plain_json_and_think_outputs() {
        assert_eq!(
            clean_generated_title("<think>думаю...</think>\n«Релиз Voxi 0.3.1»"),
            Some("Релиз Voxi 0.3.1".to_owned())
        );
        assert_eq!(
            clean_generated_title(
                "Title: **Weekly Platform Architecture Sync**\nExtra explanation"
            ),
            Some("Weekly Platform Architecture Sync".to_owned())
        );
        assert_eq!(
            clean_generated_title(r#"```json {"title": "Синк по QTrader"} ```"#),
            Some("Синк по QTrader".to_owned())
        );
        assert_eq!(clean_generated_title("Запись"), None);
        assert_eq!(clean_generated_title("x"), None);
    }
}

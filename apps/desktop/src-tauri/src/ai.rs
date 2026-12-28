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
const APPLE_INTELLIGENCE_SENTINEL: &str = "apple-intelligence://local";
const MAX_MARKDOWN_CONTINUATIONS: usize = 2;

/// Cooperative + immediate async cancellation signal for in-flight AI HTTP requests.
#[derive(Debug, Default)]
pub struct CancelSignal {
    canceled: AtomicBool,
    notify: tokio::sync::Notify,
}

impl CancelSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&self) {
        self.canceled.store(false, Ordering::Release);
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    pub fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }

    pub async fn cancelled(&self) {
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if self.is_canceled() {
            return;
        }
        notified.await;
    }
}

pub fn is_apple_intelligence_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        voxi_capture_macos::apple_intelligence_available()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn call_apple_intelligence(system_prompt: &str, messages: &[Value]) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let mut user_parts = Vec::new();
        for msg in messages {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
            if let Some(content) = msg.get("content").and_then(Value::as_str) {
                if role == "user" {
                    user_parts.push(content.to_owned());
                } else {
                    user_parts.push(format!("[{role}]\n{content}"));
                }
            }
        }
        let prompt = user_parts.join("\n\n");
        voxi_capture_macos::apple_intelligence_generate(system_prompt, &prompt)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (system_prompt, messages);
        Err("Apple Intelligence is only available on Apple Silicon macOS 26+".to_owned())
    }
}

pub(crate) fn append_ai_log(log_path: Option<&Path>, entry: &str) {
    static LOG_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let Some(path) = log_path else {
        return;
    };
    let _guard = LOG_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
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

struct ResolvedAiRuntime {
    base_url: String,
    model: String,
    api_key: String,
}

fn resolve_ai_runtime(
    settings: &AiSettings,
    allow_apple_intelligence: bool,
    require_model: bool,
) -> Result<ResolvedAiRuntime, String> {
    match settings.provider {
        AiProvider::Disabled => Err("AI provider is disabled in Settings".to_owned()),
        AiProvider::AppleIntelligence => {
            if !allow_apple_intelligence {
                return Err("Apple Intelligence on-device model is text-only; use a vision-capable local or cloud model to describe screenshots.".to_owned());
            }
            if !is_apple_intelligence_available() {
                return Err("Apple Intelligence is not available on this device".to_owned());
            }
            Ok(ResolvedAiRuntime {
                base_url: APPLE_INTELLIGENCE_SENTINEL.to_owned(),
                model: "apple-intelligence".to_owned(),
                api_key: String::new(),
            })
        }
        AiProvider::Local | AiProvider::Cloud => {
            let base_url = normalize_base_url(&settings.base_url)?;
            let model = settings.model.trim().to_owned();
            if require_model && model.is_empty() {
                return Err("AI model name is required".to_owned());
            }
            let api_key = settings.api_key.trim().to_owned();
            if !is_local_url(&base_url)
                && !base_url.starts_with("https://")
                && (settings.provider == AiProvider::Cloud || !api_key.is_empty())
            {
                return Err(
                    "Cloud AI Base URL must use https:// (http:// is only allowed for localhost)"
                        .to_owned(),
                );
            }
            if settings.provider == AiProvider::Cloud
                && api_key.is_empty()
                && !is_local_url(&base_url)
            {
                return Err("API key is required for Cloud AI provider".to_owned());
            }
            Ok(ResolvedAiRuntime {
                base_url,
                model,
                api_key,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    Disabled,
    Local,
    Cloud,
    AppleIntelligence,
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
    #[serde(default)]
    pub verified: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiTemplate {
    pub id: String,
    pub name: String,
    pub filename: String,
    pub prompt: String,
    pub run_by_default: bool,
}

impl Default for AiTemplate {
    fn default() -> Self {
        Self {
            id: "custom".to_owned(),
            name: "Custom note".to_owned(),
            filename: "note.md".to_owned(),
            prompt: String::new(),
            run_by_default: false,
        }
    }
}

pub fn default_ai_templates() -> Vec<AiTemplate> {
    default_ai_templates_for_lang("ru")
}

pub fn default_ai_templates_for_lang(ui_language: &str) -> Vec<AiTemplate> {
    if ui_language.eq_ignore_ascii_case("en") {
        return vec![
            AiTemplate {
                id: "summary".to_owned(),
                name: "Meeting Summary".to_owned(),
                filename: "summary.md".to_owned(),
                prompt: "Write a structured Markdown meeting summary in the language of the conversation:\n\
## Overview\n\
2–4 sentences covering the core topic and outcome.\n\n\
## Key Decisions\n\
- Concise bullets with concrete agreements and [MM:SS] timestamps.\n\n\
## Important Details\n\
- Main topics, arguments, and constraints with [MM:SS] timestamps.\n\n\
## Open Questions\n\
- What remains unresolved or needs follow-up.\n\n\
Be concise and never invent facts absent from the transcript."
                    .to_owned(),
                run_by_default: true,
            },
            AiTemplate {
                id: "tasks".to_owned(),
                name: "Task List".to_owned(),
                filename: "tasks.md".to_owned(),
                prompt: "Extract all concrete tasks, edits, and action items from the conversation as a Markdown checklist in the language of the conversation.\n\
Group by sections:\n\
## Next Actions\n\
- [ ] **[Owner, if mentioned]** Concrete task — brief context [MM:SS]\n\n\
## Backlog / Later\n\
- [ ] ...\n\n\
## Waiting On / Dependencies\n\
- Who or what is blocking progress.\n\n\
Include only tasks actually discussed, with zero fluff."
                    .to_owned(),
                run_by_default: true,
            },
            AiTemplate {
                id: "roadmap".to_owned(),
                name: "Roadmap / Plan".to_owned(),
                filename: "roadmap.md".to_owned(),
                prompt: "Compile a product roadmap and execution plan from this meeting in Markdown in the language of the conversation:\n\
## Features & Improvements\n\
- Planned product or UI changes with [MM:SS] timestamps.\n\n\
## Bugs & Tech Debt\n\
- Broken areas or refactoring items mentioned.\n\n\
## Ideas & Hypotheses\n\
- Future explorations or experiments to validate.\n\n\
## Next Milestone\n\
- What we are aiming to reach by the next sync."
                    .to_owned(),
                run_by_default: false,
            },
        ];
    }
    vec![
        AiTemplate {
            id: "summary".to_owned(),
            name: "Саммари встречи".to_owned(),
            filename: "summary.md".to_owned(),
            prompt: "Сделай структурированное саммари созвона в Markdown на языке разговора:\n\
## Суть встречи\n\
2–4 предложения о главном.\n\n\
## Ключевые решения\n\
- Короткие пункты с конкретными договорённостями и таймкодами [MM:SS].\n\n\
## Важные темы и детали\n\
- Основные обсуждённые вопросы, аргументы и ограничения с таймкодами [MM:SS].\n\n\
## Открытые вопросы\n\
- Что осталось решить или уточнить на следующей встрече.\n\n\
Пиши без воды и не выдумывай факты, которых не было в транскрипте."
                .to_owned(),
            run_by_default: true,
        },
        AiTemplate {
            id: "tasks".to_owned(),
            name: "Таск-лист".to_owned(),
            filename: "tasks.md".to_owned(),
            prompt: "Извлеки все конкретные задачи, правки и action items из разговора в формате Markdown чек-листа на языке разговора.\n\
Сгруппируй по блокам:\n\
## Ближайшие задачи\n\
- [ ] **[Ответственный, если назван]** Конкретная задача — краткий контекст [MM:SS]\n\n\
## В бэклог / Позже\n\
- [ ] ...\n\n\
## Ожидания / Зависимости\n\
- Кого или чего ждём.\n\n\
Добавляй только реально прозвучавшие задачи, без общих фраз."
                .to_owned(),
            run_by_default: true,
        },
        AiTemplate {
            id: "roadmap".to_owned(),
            name: "Roadmap / План".to_owned(),
            filename: "roadmap.md".to_owned(),
            prompt: "Собери продуктовый roadmap и план доработок по итогам встречи в Markdown на языке разговора:\n\
## Фичи и улучшения\n\
- Что решили добавить или изменить в продукте/интерфейсе с таймкодами [MM:SS].\n\n\
## Баги и техдолг\n\
- Что сломано или требует рефакторинга.\n\n\
## Идеи и гипотезы\n\
- Что обсудили на будущее / требует проверки.\n\n\
## Следующий шаг / Веха\n\
- К чему идём к следующему созвону."
                .to_owned(),
            run_by_default: false,
        },
    ]
}

pub fn is_untouched_default_templates(templates: &[AiTemplate]) -> bool {
    templates.is_empty()
        || templates == default_ai_templates_for_lang("ru").as_slice()
        || templates == default_ai_templates_for_lang("en").as_slice()
}

pub fn sanitize_template_filename(raw: &str, fallback_id: &str) -> String {
    let trimmed = raw.trim();
    let stem = trimmed
        .strip_suffix(".md")
        .or_else(|| trimmed.strip_suffix(".MD"))
        .unwrap_or(trimmed);
    let mut clean = String::with_capacity(stem.len().min(64));
    for ch in stem.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else if ch.is_whitespace() && !clean.ends_with('-') && !clean.is_empty() {
            clean.push('-');
        }
        if clean.len() >= 60 {
            break;
        }
    }
    let clean = clean.trim_matches('-').to_owned();
    let base = if clean.is_empty() {
        let fb: String = fallback_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(40)
            .collect();
        if fb.is_empty() {
            "note".to_owned()
        } else {
            fb
        }
    } else {
        clean
    };
    format!("{base}.md")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiProjectRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub match_keywords: Vec<String>,
    pub template_ids: Vec<String>,
    pub export_folder: Option<String>,
    pub auto_export: bool,
}

impl Default for AiProjectRule {
    fn default() -> Self {
        Self {
            id: "project".to_owned(),
            name: "Project".to_owned(),
            enabled: true,
            match_keywords: Vec::new(),
            template_ids: Vec::new(),
            export_folder: None,
            auto_export: true,
        }
    }
}

pub fn match_project_rule<'a>(
    rules: &'a [AiProjectRule],
    title: &str,
    turns: &[TranscriptTurn],
) -> Option<&'a AiProjectRule> {
    let title_lower = title.to_lowercase();
    let transcript_lower = turns
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();

    let mut best: Option<(usize, &'a AiProjectRule)> = None;
    for rule in rules {
        if !rule.enabled || rule.match_keywords.is_empty() {
            continue;
        }
        let mut score = 0usize;
        for kw in &rule.match_keywords {
            let clean = kw.trim().to_lowercase();
            if clean.is_empty() {
                continue;
            }
            if title_lower.contains(&clean) {
                score += 3;
            }
            if transcript_lower.contains(&clean) {
                score += 1;
            }
        }
        if score > 0 && best.map_or(true, |(best_score, _)| score > best_score) {
            best = Some((score, rule));
        }
    }
    best.map(|(_, r)| r)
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
    #[serde(default = "default_ai_templates")]
    pub templates: Vec<AiTemplate>,
    #[serde(default)]
    pub project_rules: Vec<AiProjectRule>,
    #[serde(default)]
    pub export_folder: Option<String>,
    #[serde(default)]
    pub auto_export_notes: bool,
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
            templates: default_ai_templates(),
            project_rules: Vec::new(),
            export_folder: None,
            auto_export_notes: false,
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

fn is_safe_ai_redirect(origin: &reqwest::Url, target: &reqwest::Url) -> bool {
    if origin.scheme() == "https" && target.scheme() != "https" {
        return false;
    }
    let same_host = origin
        .host_str()
        .zip(target.host_str())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    let same_port = origin.port_or_known_default() == target.port_or_known_default();
    same_host && same_port
}

fn ai_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects from AI endpoint");
        }
        let Some(origin) = attempt.previous().first() else {
            return attempt.stop();
        };
        if is_safe_ai_redirect(origin, attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("Blocked cross-origin or protocol-downgrade redirect from AI endpoint")
        }
    })
}

fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(ai_redirect_policy())
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
}

fn build_async_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(ai_redirect_policy())
        .build()
        .map_err(|e| format!("Failed to initialize async HTTP client: {e}"))
}

fn run_async_with_cancel<T, F>(cancel: Option<&CancelSignal>, fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    if cancel.is_some_and(CancelSignal::is_canceled) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }
    let wrapped = async move {
        if let Some(sig) = cancel {
            tokio::select! {
                biased;
                _ = sig.cancelled() => Err("AI_ANALYSIS_CANCELED".to_owned()),
                res = fut => res,
            }
        } else {
            fut.await
        }
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.block_on(wrapped)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to build async runtime: {e}"))?;
        rt.block_on(wrapped)
    }
}

fn is_local_url(base_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    parsed.host_str().is_some_and(|h| {
        matches!(
            h.to_ascii_lowercase().as_str(),
            "127.0.0.1" | "localhost" | "::1" | "[::1]"
        )
    })
}

fn is_openai_reasoning_model(base_url: &str, model: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    let is_openai_host = parsed.host_str().is_some_and(|h| {
        let hl = h.to_ascii_lowercase();
        hl == "api.openai.com" || hl.ends_with(".openai.com") || hl.ends_with(".openai.azure.com")
    });
    if !is_openai_host {
        return false;
    }
    let m = model.trim().to_ascii_lowercase();
    let short = m.rsplit('/').next().unwrap_or(&m);
    short == "o1"
        || short.starts_with("o1-")
        || short == "o3"
        || short.starts_with("o3-")
        || short == "o4"
        || short.starts_with("o4-")
        || short == "gpt-5"
        || short.starts_with("gpt-5-")
        || short.starts_with("gpt-5.")
}

pub fn is_anthropic_url(base_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    parsed.host_str().is_some_and(|h| {
        let hl = h.to_ascii_lowercase();
        hl == "api.anthropic.com" || hl.ends_with(".anthropic.com")
    })
}

fn normalize_listed_model_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

pub fn test_connection(settings: &AiSettings) -> AiConnectionCheck {
    if settings.provider == AiProvider::AppleIntelligence {
        return if is_apple_intelligence_available() {
            AiConnectionCheck {
                ok: true,
                message: "Apple Intelligence (on-device Foundation Models) is ready.".to_owned(),
                models: vec!["apple-intelligence".to_owned()],
            }
        } else {
            AiConnectionCheck {
                ok: false,
                message: "Apple Intelligence requires Apple Silicon macOS 26+ with Apple Intelligence enabled in System Settings.".to_owned(),
                models: Vec::new(),
            }
        };
    }

    let runtime = match resolve_ai_runtime(settings, false, false) {
        Ok(r) => r,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            };
        }
    };
    let base_url = runtime.base_url;
    let api_key = runtime.api_key;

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
    let key = api_key.as_str();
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
    let runtime = resolve_ai_runtime(settings, false, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model.as_str();
    let api_key = runtime.api_key.as_str();

    let b64 = encode_base64(jpeg_bytes);
    let client = build_async_client(INFERENCE_TIMEOUT)?;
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

#[allow(clippy::too_many_arguments)]
pub fn analyze_transcript_with_controls(
    conversation_id: ConversationId,
    generated_at_ms: i64,
    turns: &[TranscriptTurn],
    settings: &AiSettings,
    ui_language: &str,
    existing_title: Option<&str>,
    memory: &AiMemoryContext,
    cancel: Option<&CancelSignal>,
    on_stage: Option<&dyn Fn(String)>,
    log_path: Option<&Path>,
) -> Result<AnalysisOutput, String> {
    let runtime = resolve_ai_runtime(settings, true, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model.as_str();
    let api_key = runtime.api_key.as_str();
    if cancel.is_some_and(CancelSignal::is_canceled) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }

    let lines = format_transcript_lines(turns);
    if lines.is_empty() {
        return Err("Transcript has no speech turns to analyze".to_owned());
    }

    let client = build_async_client(INFERENCE_TIMEOUT)?;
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
            if cancel.is_some_and(CancelSignal::is_canceled) {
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
        if cancel.is_some_and(CancelSignal::is_canceled) {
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
            append_ai_log(
                log_path,
                &format!(
                    "parse_error model={model} err={first_err} raw_len={}",
                    raw_json.chars().count()
                ),
            );
            if cancel.is_some_and(CancelSignal::is_canceled) {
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
                append_ai_log(
                    log_path,
                    &format!(
                        "reformat_parse_error model={model} raw_len={}",
                        reformatted.chars().count()
                    ),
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
    let runtime = resolve_ai_runtime(settings, true, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model.as_str();
    let api_key = runtime.api_key.as_str();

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
    let client = build_async_client(INFERENCE_TIMEOUT)?;
    let raw = chat_completion_messages_with_budget(
        &client,
        &base_url,
        api_key,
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

async fn send_post_with_transient_retries(
    client: &reqwest::Client,
    url: &str,
    body: &Value,
    headers: &[(&str, &str)],
    bearer_token: Option<&str>,
    cancel: Option<&CancelSignal>,
) -> Result<(reqwest::StatusCode, String), String> {
    let delays_ms = [1_000_u64, 2_500_u64];
    for retry_idx in 0..=delays_ms.len() {
        if cancel.is_some_and(CancelSignal::is_canceled) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        let mut req = client.post(url);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(token) = bearer_token.filter(|s| !s.is_empty()) {
            req = req.bearer_auth(token);
        }
        let send_res = req.json(body).send().await;
        match send_res {
            Ok(resp) => {
                let status = resp.status();
                let text = resp
                    .text()
                    .await
                    .map_err(|e| format!("Failed to read AI response: {e}"))?;
                let code = status.as_u16();
                let transient = matches!(code, 429 | 500 | 502 | 503 | 504);
                if transient && retry_idx < delays_ms.len() {
                    tokio::time::sleep(Duration::from_millis(delays_ms[retry_idx])).await;
                    continue;
                }
                return Ok((status, text));
            }
            Err(err) => {
                if retry_idx < delays_ms.len() {
                    tokio::time::sleep(Duration::from_millis(delays_ms[retry_idx])).await;
                    continue;
                }
                return Err(format!("AI request failed: {err}"));
            }
        }
    }
    Err("AI request failed after retries".to_owned())
}

struct CompletionChunk {
    text: Option<String>,
    raw_text: Option<String>,
    truncated: bool,
    has_reasoning: bool,
    parsed: Value,
}

fn strip_think_tags_preserving_edges(raw: &str) -> String {
    let mut text = raw.to_owned();
    let had_tag = {
        let lower = text.to_ascii_lowercase();
        lower.contains("<think>") || lower.contains("<thought>")
    };
    strip_tag_block_empty(&mut text, "<think>", "</think>");
    strip_tag_block_empty(&mut text, "<thought>", "</thought>");
    if had_tag {
        text.trim_start_matches(['\r', '\n']).to_owned()
    } else {
        text
    }
}

fn append_continuation(accumulated: &mut String, raw_chunk: &str) {
    let cleaned = strip_think_tags_preserving_edges(raw_chunk);
    let chunk = cleaned.trim_end();
    if chunk.is_empty() {
        return;
    }

    let acc_chars: Vec<char> = accumulated.chars().collect();
    let chunk_chars: Vec<char> = chunk.chars().collect();
    let max_overlap = acc_chars.len().min(chunk_chars.len()).min(120);
    let mut overlap = 0usize;
    for len in (6..=max_overlap).rev() {
        if acc_chars[acc_chars.len() - len..] == chunk_chars[..len] {
            overlap = len;
            break;
        }
    }

    let tail: String = chunk_chars[overlap..].iter().collect();
    if !tail.is_empty() {
        accumulated.push_str(&tail);
    }
}

#[allow(clippy::too_many_arguments)]
fn chat_completion_messages(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    json_mode: bool,
    cancel: Option<&CancelSignal>,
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
fn execute_single_completion(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    json_mode: bool,
    disable_thinking: bool,
    token_budget: u32,
    cancel: Option<&CancelSignal>,
    log_path: Option<&Path>,
) -> Result<CompletionChunk, String> {
    if is_anthropic_url(base_url) {
        let url = format!("{base_url}/messages");
        let send_anthropic = |budget: u32| -> Result<(reqwest::StatusCode, String), String> {
            let body = json!({
                "model": model,
                "max_tokens": budget,
                "temperature": 0.2,
                "system": system_prompt,
                "messages": messages,
            });
            let mut headers: Vec<(&str, &str)> = vec![("anthropic-version", "2023-06-01")];
            if !api_key.is_empty() {
                headers.push(("x-api-key", api_key));
            }
            run_async_with_cancel(
                cancel,
                send_post_with_transient_retries(client, &url, &body, &headers, None, cancel),
            )
        };

        let (mut status, mut body_text) = send_anthropic(token_budget)?;
        if (status.as_u16() == 400 || status.as_u16() == 422) && token_budget > 4096 {
            (status, body_text) = send_anthropic(4096)?;
        }
        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            append_ai_log(
                log_path,
                &format!(
                    "anthropic_http model={model} status={status} body_len={}",
                    body_text.len()
                ),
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
        let stop_reason = parsed
            .get("stop_reason")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return Ok(CompletionChunk {
            text: extract_message_text(content),
            raw_text: extract_message_text_raw(content),
            truncated: stop_reason == "max_tokens",
            has_reasoning: false,
            parsed,
        });
    }

    let local_endpoint = is_local_url(base_url);
    let url = format!("{base_url}/chat/completions");
    let reasoning_openai = is_openai_reasoning_model(base_url, model);
    let mut full_messages = Vec::with_capacity(messages.len() + 1);
    full_messages.push(json!({ "role": "system", "content": system_prompt }));
    full_messages.extend(messages.iter().cloned());

    let send_once = |with_json_format: bool,
                     with_freq_penalty: bool,
                     disable_think: bool,
                     budget: u32|
     -> Result<(reqwest::StatusCode, String), String> {
        let mut body = json!({
            "model": model,
            "messages": full_messages,
        });
        if reasoning_openai {
            body["max_completion_tokens"] = json!(budget);
        } else {
            body["temperature"] = json!(0.2);
            body["max_tokens"] = json!(budget);
        }
        if with_freq_penalty && !json_mode && !reasoning_openai {
            body["frequency_penalty"] = json!(0.25);
        }
        if with_json_format && json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }
        if disable_think {
            body["chat_template_kwargs"] = json!({ "enable_thinking": false });
        }

        let headers: Vec<(&str, &str)> = if local_endpoint {
            vec![("connection", "close")]
        } else {
            Vec::new()
        };
        run_async_with_cancel(
            cancel,
            send_post_with_transient_retries(client, &url, &body, &headers, Some(api_key), cancel),
        )
    };

    let (mut status, mut body_text) =
        send_once(json_mode, !json_mode, disable_thinking, token_budget)?;
    let had_optional_params = disable_thinking || !json_mode;
    // If optional params (frequency_penalty / chat_template_kwargs) are rejected, keep response_format first.
    if (status.as_u16() == 400 || status.as_u16() == 422) && json_mode && disable_thinking {
        (status, body_text) = send_once(true, false, false, token_budget)?;
    }
    if (status.as_u16() == 400 || status.as_u16() == 422) && (json_mode || had_optional_params) {
        (status, body_text) = send_once(false, false, false, token_budget)?;
    }
    if (status.as_u16() == 400 || status.as_u16() == 422) && token_budget > 4096 {
        let fallback_budget = if token_budget > 8192 { 8192 } else { 4096 };
        (status, body_text) = send_once(json_mode, false, false, fallback_budget)?;
        if (status.as_u16() == 400 || status.as_u16() == 422) && fallback_budget > 4096 {
            (status, body_text) = send_once(false, false, false, 4096)?;
        }
    }

    if !status.is_success() {
        let preview: String = body_text.chars().take(240).collect();
        append_ai_log(
            log_path,
            &format!(
                "openai_http model={model} json_mode={json_mode} status={status} body_len={}",
                body_text.len()
            ),
        );
        return Err(format!(
            "AI server error (HTTP {status}): {}",
            preview.trim()
        ));
    }
    let parsed: Value =
        serde_json::from_str(&body_text).map_err(|e| format!("Invalid AI JSON response: {e}"))?;
    if let Some(err_obj) = parsed.get("error") {
        let msg = err_obj
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Unknown provider error");
        return Err(format!("AI server error: {}", msg.trim()));
    }

    let choice = parsed
        .pointer("/choices/0")
        .ok_or_else(|| "AI response missing choices[0]".to_owned())?;
    let message = choice
        .get("message")
        .ok_or_else(|| "AI response missing choices[0].message".to_owned())?;
    let text = message.get("content").and_then(extract_message_text);
    let raw_text = message.get("content").and_then(extract_message_text_raw);
    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .unwrap_or("");
    let has_reasoning = message
        .get("reasoning_content")
        .or_else(|| message.get("reasoning"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());

    Ok(CompletionChunk {
        text,
        raw_text,
        truncated: finish_reason == "length",
        has_reasoning,
        parsed,
    })
}

#[allow(clippy::too_many_arguments)]
fn chat_completion_messages_with_budget(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    json_mode: bool,
    base_max_tokens: u32,
    cancel: Option<&CancelSignal>,
    log_path: Option<&Path>,
) -> Result<String, String> {
    if base_url == APPLE_INTELLIGENCE_SENTINEL {
        if cancel.is_some_and(CancelSignal::is_canceled) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        append_ai_log(log_path, "request provider=apple_intelligence");
        return call_apple_intelligence(system_prompt, messages);
    }

    let local_endpoint = is_local_url(base_url);
    let first = execute_single_completion(
        client,
        base_url,
        api_key,
        model,
        system_prompt,
        messages,
        json_mode,
        local_endpoint,
        base_max_tokens,
        cancel,
        log_path,
    )?;

    // For Markdown/text responses cut off by the token limit, seamlessly continue
    // so long documents (and reasoning models sharing max_tokens) never truncate mid-sentence.
    if !json_mode && first.truncated {
        if let Some(mut accumulated) = first.text.clone() {
            append_ai_log(
                log_path,
                &format!(
                    "truncated_continue model={model} first_len={} has_reasoning={}",
                    accumulated.len(),
                    first.has_reasoning
                ),
            );
            for step in 0..MAX_MARKDOWN_CONTINUATIONS {
                if cancel.is_some_and(CancelSignal::is_canceled) {
                    return Err("AI_ANALYSIS_CANCELED".to_owned());
                }
                let mut cont_messages = messages.to_vec();
                cont_messages.push(json!({ "role": "assistant", "content": accumulated }));
                cont_messages.push(json!({
                    "role": "user",
                    "content": "Your previous Markdown response was cut off by the output length limit. Continue seamlessly from the exact character where you stopped, preserving Markdown formatting (tables, lists, headings). Do not repeat any text already written."
                }));
                match execute_single_completion(
                    client,
                    base_url,
                    api_key,
                    model,
                    system_prompt,
                    &cont_messages,
                    false,
                    local_endpoint,
                    base_max_tokens,
                    cancel,
                    log_path,
                ) {
                    Ok(next) => {
                        let Some(piece) = next.raw_text.or(next.text) else {
                            break;
                        };
                        let before_len = accumulated.len();
                        append_continuation(&mut accumulated, &piece);
                        if accumulated.len() == before_len || !next.truncated {
                            break;
                        }
                        append_ai_log(
                            log_path,
                            &format!(
                                "truncated_continue_more model={model} step={} acc_len={}",
                                step + 1,
                                accumulated.len()
                            ),
                        );
                    }
                    Err(err) if err == "AI_ANALYSIS_CANCELED" => return Err(err),
                    Err(err) => {
                        append_ai_log(
                            log_path,
                            &format!("truncated_continue_err model={model} err={err}"),
                        );
                        break;
                    }
                }
            }
            return Ok(accumulated);
        }
    }

    let needs_json_length_retry = match (&first.text, json_mode, first.truncated) {
        (Some(text), true, true) => {
            let cleaned = strip_think_and_fences(text);
            extract_and_parse_json_object(&cleaned).is_none()
        }
        (Some(_), _, _) => false,
        (None, _, _) => first.truncated || first.has_reasoning,
    };

    if let Some(text) = &first.text {
        if !needs_json_length_retry {
            return Ok(text.clone());
        }
    }

    // If reasoning/length exhausted the output budget or truncated JSON, retry once with a larger budget.
    if (needs_json_length_retry || first.truncated || first.has_reasoning)
        && !cancel.is_some_and(CancelSignal::is_canceled)
    {
        append_ai_log(
            log_path,
            &format!(
                "retry_budget model={model} json_mode={json_mode} truncated={} has_reasoning={} first_len={}",
                first.truncated,
                first.has_reasoning,
                first.text.as_deref().map_or(0, str::len)
            ),
        );
        let retry_budget = base_max_tokens.saturating_mul(2).clamp(4096, 16384);
        let retry = execute_single_completion(
            client,
            base_url,
            api_key,
            model,
            system_prompt,
            messages,
            json_mode,
            !is_anthropic_url(base_url),
            retry_budget,
            cancel,
            log_path,
        )?;
        if let Some(text) = retry.text {
            return Ok(text);
        }
    }

    if let Some(text) = first.text {
        return Ok(text);
    }

    if is_anthropic_url(base_url) {
        let stop_reason = first
            .parsed
            .get("stop_reason")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return if stop_reason == "max_tokens" {
            Err("AI_EMPTY_REASONING_LIMIT".to_owned())
        } else {
            Err(format!(
                "AI response returned empty text (stop_reason={stop_reason})"
            ))
        };
    }

    let diag = diagnose_empty_openai_response(&first.parsed);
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
    extract_message_text_raw(value).and_then(|s| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn extract_message_text_raw(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return (!s.trim().is_empty()).then(|| s.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let joined = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        return (!joined.trim().is_empty()).then_some(joined);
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

fn strip_tag_block_empty(text: &mut String, open_tag: &str, close_tag: &str) {
    loop {
        let lower = text.to_ascii_lowercase();
        let Some(start) = lower.find(open_tag) else {
            break;
        };
        if let Some(rel_end) = lower[start..].find(close_tag) {
            let end = start + rel_end + close_tag.len();
            text.replace_range(start..end, "");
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

    let runtime = resolve_ai_runtime(settings, true, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model.as_str();
    let api_key = runtime.api_key.as_str();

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

    let mut normalized_history: Vec<(&'static str, String)> = Vec::new();
    if !history.is_empty() {
        let start = history.len().saturating_sub(4);
        for turn in &history[start..] {
            let role = if turn.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let content = cap_text(&turn.content, 500);
            if content.is_empty() {
                continue;
            }
            if normalized_history.is_empty() && role == "assistant" {
                continue;
            }
            if let Some(last) = normalized_history.last_mut() {
                if last.0 == role {
                    last.1.push_str("\n\n");
                    last.1.push_str(&content);
                    continue;
                }
            }
            normalized_history.push((role, content));
        }
    }
    let question_content = format!("{prompt}\n=== QUESTION ===\n{clean_question}");
    if let Some(last) = normalized_history.last_mut() {
        if last.0 == "user" {
            last.1.push_str("\n\n");
            last.1.push_str(&question_content);
        } else {
            normalized_history.push(("user", question_content));
        }
    } else {
        normalized_history.push(("user", question_content));
    }
    let messages: Vec<Value> = normalized_history
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();

    let client = build_async_client(INFERENCE_TIMEOUT)?;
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

    Ok(parse_ask_answer_for_lang(
        &raw,
        contexts,
        model,
        ui_language,
    ))
}

pub fn parse_ask_answer(raw: &str, contexts: &[AskCallContext], model: &str) -> AskAnswer {
    parse_ask_answer_for_lang(raw, contexts, model, "ru")
}

pub fn parse_ask_answer_for_lang(
    raw: &str,
    contexts: &[AskCallContext],
    model: &str,
    ui_language: &str,
) -> AskAnswer {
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
                .unwrap_or_else(|| {
                    if ui_language.eq_ignore_ascii_case("en") {
                        "Unable to generate a text answer.".to_owned()
                    } else {
                        "Не удалось сформировать текстовый ответ.".to_owned()
                    }
                })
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

fn strip_markdown_outer_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
        if let Some(inner) = after_lang.strip_suffix("```") {
            return inner.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

fn build_template_user_message(
    conversation_title: &str,
    visual_block: &str,
    combined_source: &str,
    template_name: &str,
    clean_prompt: &str,
) -> String {
    // Keep the transcript context as the leading prefix so multi-template runs get
    // automatic prompt-cache hits on DeepSeek / OpenAI / Anthropic / local KV cache.
    format!(
        "Call title: {conversation_title}{visual_block}\n\nTranscript:\n{combined_source}\n\n---\nDocument: {template_name}\n\nInstructions:\n{clean_prompt}"
    )
}

#[allow(clippy::too_many_arguments)]
pub fn generate_template_markdown(
    settings: &AiSettings,
    template_name: &str,
    template_prompt: &str,
    conversation_title: &str,
    turns: &[TranscriptTurn],
    visual_context: &[String],
    cancel: Option<&CancelSignal>,
    log_path: Option<&Path>,
) -> Result<(String, String), String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI provider is disabled in Settings".to_owned());
    }
    if cancel.is_some_and(CancelSignal::is_canceled) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }
    let clean_prompt = template_prompt.trim();
    if clean_prompt.is_empty() {
        return Err("Template prompt is empty".to_owned());
    }

    let lines = format_transcript_lines(turns);
    if lines.is_empty() {
        return Err("Transcript is empty — transcribe the recording first".to_owned());
    }

    let runtime = resolve_ai_runtime(settings, true, true)?;
    let base_url = runtime.base_url;
    let model = runtime.model;
    let api_key = runtime.api_key;

    let is_local = base_url == APPLE_INTELLIGENCE_SENTINEL || is_local_url(&base_url);
    let client = build_async_client(Duration::from_secs(if is_local { 300 } else { 150 }))?;
    let max_transcript_chars = if base_url == APPLE_INTELLIGENCE_SENTINEL {
        8_000
    } else if is_local {
        16_000
    } else {
        64_000
    };

    let mut visual_block = String::new();
    if !visual_context.is_empty() {
        visual_block.push_str("\n\nOn-screen context (key screenshots / OCR):\n");
        for item in visual_context.iter().take(12) {
            visual_block.push_str("- ");
            visual_block.push_str(item);
            visual_block.push('\n');
        }
    }

    let chunks = chunk_transcript_lines(&lines, max_transcript_chars);
    let system_prompt = "You are a precise meeting notes assistant. Follow the user's template instructions faithfully and output clean GitHub-flavored Markdown (including tables when requested). Preserve [MM:SS] timestamps when referencing moments in the call. Never invent facts, owners, or dates that are not present in the transcript.";

    let combined_source = if chunks.len() == 1 {
        chunks[0].clone()
    } else {
        let mut partials = Vec::with_capacity(chunks.len());
        let map_system = "Extract all facts, decisions, tasks, feature ideas, owners, and [MM:SS] timestamps relevant to the user's instructions from this transcript segment. Output concise Markdown bullet points without omitting concrete details.";
        for (idx, chunk) in chunks.iter().enumerate() {
            if cancel.is_some_and(CancelSignal::is_canceled) {
                return Err("AI_ANALYSIS_CANCELED".to_owned());
            }
            let user_msg = format!(
                "Call: {conversation_title}\nTemplate: {template_name}\nInstructions:\n{clean_prompt}\n\nTranscript part {}/{}:\n{chunk}",
                idx + 1,
                chunks.len()
            );
            let msgs = vec![json!({ "role": "user", "content": user_msg })];
            let part = chat_completion_messages_with_budget(
                &client, &base_url, &api_key, &model, map_system, &msgs, false, 2048, cancel,
                log_path,
            )?;
            partials.push(format!("### Part {}\n{}", idx + 1, part.trim()));
        }
        partials.join("\n\n")
    };

    if cancel.is_some_and(CancelSignal::is_canceled) {
        return Err("AI_ANALYSIS_CANCELED".to_owned());
    }

    let final_user_msg = build_template_user_message(
        conversation_title,
        &visual_block,
        &combined_source,
        template_name,
        clean_prompt,
    );
    let msgs = vec![json!({ "role": "user", "content": final_user_msg })];
    let raw = chat_completion_messages_with_budget(
        &client,
        &base_url,
        &api_key,
        &model,
        system_prompt,
        &msgs,
        false,
        8192,
        cancel,
        log_path,
    )?;

    let mut stripped = raw;
    strip_tag_block(&mut stripped, "<think>", "</think>");
    strip_tag_block(&mut stripped, "<thought>", "</thought>");
    let cleaned = strip_markdown_outer_fence(&stripped);
    if cleaned.is_empty() {
        return Err("AI returned an empty response".to_owned());
    }
    Ok((cleaned, model))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ConfigAction {
    UpsertTemplate {
        #[serde(default)]
        id: Option<String>,
        name: String,
        #[serde(default)]
        filename: Option<String>,
        prompt: String,
        #[serde(default)]
        run_by_default: Option<bool>,
    },
    DeleteTemplate {
        id: String,
    },
    UpsertProjectRule {
        #[serde(default)]
        id: Option<String>,
        name: String,
        #[serde(default)]
        enabled: Option<bool>,
        match_keywords: Vec<String>,
        template_ids: Vec<String>,
        #[serde(default)]
        export_folder: Option<String>,
        #[serde(default)]
        auto_export: Option<bool>,
    },
    DeleteProjectRule {
        id: String,
    },
    SetGeneral {
        #[serde(default)]
        audio_feedback_enabled: Option<bool>,
        #[serde(default)]
        autostart_enabled: Option<bool>,
        #[serde(default)]
        start_hidden: Option<bool>,
        #[serde(default)]
        retention_days: Option<u32>,
        #[serde(default)]
        clear_retention: Option<bool>,
        #[serde(default)]
        ui_language: Option<String>,
    },
    SetSpeech {
        #[serde(default)]
        remove_filler_words: Option<bool>,
        #[serde(default)]
        model_unload_timeout_secs: Option<u64>,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        add_vocabulary: Option<Vec<String>>,
        #[serde(default)]
        remove_vocabulary: Option<Vec<String>>,
    },
    SetScreen {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        scope: Option<String>,
        #[serde(default)]
        max_dimension: Option<u32>,
        #[serde(default)]
        ocr_enabled: Option<bool>,
        #[serde(default)]
        auto_link_ai: Option<bool>,
        #[serde(default)]
        add_excluded_apps: Option<Vec<String>>,
        #[serde(default)]
        remove_excluded_apps: Option<Vec<String>>,
    },
    SetAi {
        #[serde(default)]
        auto_analyze: Option<bool>,
        #[serde(default)]
        auto_title: Option<bool>,
        #[serde(default)]
        export_folder: Option<String>,
        #[serde(default)]
        auto_export_notes: Option<bool>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfigProposal {
    pub summary: String,
    pub changes: Vec<String>,
    pub actions: Vec<ConfigAction>,
    pub next_settings: crate::state::AppSettings,
}

fn slugify_id(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch == '-' || ch == '_' || ch.is_whitespace())
            && !out.ends_with('_')
            && !out.is_empty()
        {
            out.push('_');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed
    }
}

pub fn apply_config_actions(
    current: &crate::state::AppSettings,
    actions: &[ConfigAction],
) -> (crate::state::AppSettings, Vec<String>) {
    use voxi_screen_capture::{CaptureScope, ScreenCaptureMode};

    let mut next = current.clone();
    if next.ai.templates.is_empty() {
        next.ai.templates = default_ai_templates_for_lang(&next.ui_language);
    }
    let mut is_en = next.ui_language.eq_ignore_ascii_case("en");
    let mut changes = Vec::new();

    for action in actions {
        match action {
            ConfigAction::UpsertTemplate {
                id,
                name,
                filename,
                prompt,
                run_by_default,
            } => {
                let clean_name = name.trim();
                if clean_name.is_empty() {
                    continue;
                }
                let tpl_id = id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| slugify_id(clean_name, "template"));
                let fname =
                    sanitize_template_filename(filename.as_deref().unwrap_or(clean_name), &tpl_id);
                if let Some(existing) = next.ai.templates.iter_mut().find(|t| t.id == tpl_id) {
                    existing.name = clean_name.to_owned();
                    existing.filename = fname.clone();
                    if !prompt.trim().is_empty() {
                        existing.prompt = prompt.trim().to_owned();
                    }
                    if let Some(def) = run_by_default {
                        existing.run_by_default = *def;
                    }
                    changes.push(if is_en {
                        format!("Updated template \"{clean_name}\" ({fname})")
                    } else {
                        format!("Обновлён шаблон «{clean_name}» ({fname})")
                    });
                } else {
                    if prompt.trim().is_empty() {
                        continue;
                    }
                    next.ai.templates.push(AiTemplate {
                        id: tpl_id,
                        name: clean_name.to_owned(),
                        filename: fname.clone(),
                        prompt: prompt.trim().to_owned(),
                        run_by_default: run_by_default.unwrap_or(false),
                    });
                    changes.push(if is_en {
                        format!("Added template \"{clean_name}\" ({fname})")
                    } else {
                        format!("Добавлен шаблон «{clean_name}» ({fname})")
                    });
                }
            }
            ConfigAction::DeleteTemplate { id } => {
                if next.ai.templates.len() > 1 {
                    let before = next.ai.templates.len();
                    next.ai.templates.retain(|t| t.id != *id);
                    if next.ai.templates.len() < before {
                        changes.push(if is_en {
                            format!("Deleted template \"{id}\"")
                        } else {
                            format!("Удалён шаблон «{id}»")
                        });
                    }
                }
            }
            ConfigAction::UpsertProjectRule {
                id,
                name,
                enabled,
                match_keywords,
                template_ids,
                export_folder,
                auto_export,
            } => {
                let clean_name = name.trim();
                if clean_name.is_empty() {
                    continue;
                }
                let rule_id = id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| slugify_id(clean_name, "project"));
                let clean_keywords: Vec<String> = match_keywords
                    .iter()
                    .map(|k| k.trim().to_owned())
                    .filter(|k| !k.is_empty())
                    .collect();
                let valid_tpl_ids: Vec<String> = template_ids
                    .iter()
                    .filter(|tid| next.ai.templates.iter().any(|t| &t.id == *tid))
                    .cloned()
                    .collect();
                let resolved_tpls = if valid_tpl_ids.is_empty() {
                    next.ai
                        .templates
                        .iter()
                        .filter(|t| t.run_by_default)
                        .map(|t| t.id.clone())
                        .collect()
                } else {
                    valid_tpl_ids
                };
                let folder = export_folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let rule = AiProjectRule {
                    id: rule_id.clone(),
                    name: clean_name.to_owned(),
                    enabled: enabled.unwrap_or(true),
                    match_keywords: clean_keywords.clone(),
                    template_ids: resolved_tpls.clone(),
                    export_folder: folder.clone(),
                    auto_export: auto_export.unwrap_or(folder.is_some()),
                };
                let existed = next
                    .ai
                    .project_rules
                    .iter_mut()
                    .find(|r| r.id == rule_id)
                    .map(|existing| *existing = rule)
                    .is_some();
                if !existed {
                    next.ai.project_rules.push(AiProjectRule {
                        id: rule_id,
                        name: clean_name.to_owned(),
                        enabled: enabled.unwrap_or(true),
                        match_keywords: clean_keywords.clone(),
                        template_ids: resolved_tpls.clone(),
                        export_folder: folder.clone(),
                        auto_export: auto_export.unwrap_or(folder.is_some()),
                    });
                }
                let folder_part = folder
                    .as_deref()
                    .map(|f| format!(" → {f}"))
                    .unwrap_or_default();
                changes.push(if is_en {
                    format!(
                        "{} rule \"{clean_name}\" (keywords: {}; templates: {}){folder_part}",
                        if existed { "Updated" } else { "Created" },
                        clean_keywords.join(", "),
                        resolved_tpls.join(", ")
                    )
                } else {
                    format!(
                        "{} правило «{clean_name}» (ключи: {}; шаблоны: {}){folder_part}",
                        if existed {
                            "Обновлено"
                        } else {
                            "Создано"
                        },
                        clean_keywords.join(", "),
                        resolved_tpls.join(", ")
                    )
                });
            }
            ConfigAction::DeleteProjectRule { id } => {
                let before = next.ai.project_rules.len();
                next.ai.project_rules.retain(|r| r.id != *id);
                if next.ai.project_rules.len() < before {
                    changes.push(if is_en {
                        format!("Deleted project rule \"{id}\"")
                    } else {
                        format!("Удалено правило проекта «{id}»")
                    });
                }
            }
            ConfigAction::SetGeneral {
                audio_feedback_enabled,
                autostart_enabled,
                start_hidden,
                retention_days,
                clear_retention,
                ui_language,
            } => {
                if let Some(v) = audio_feedback_enabled {
                    next.audio_feedback_enabled = *v;
                    changes.push(if is_en {
                        format!("Recording sounds: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Звуки записи: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = autostart_enabled {
                    next.autostart_enabled = *v;
                    changes.push(if is_en {
                        format!("Autostart: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автозапуск: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = start_hidden {
                    next.start_hidden = *v;
                    changes.push(if is_en {
                        format!("Start hidden: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Запуск свёрнутым: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if *clear_retention == Some(true) {
                    next.retention_days = None;
                    changes.push(if is_en {
                        "Recording auto-cleanup disabled".to_owned()
                    } else {
                        "Автоочистка записей отключена".to_owned()
                    });
                } else if let Some(days) = retention_days {
                    next.retention_days = Some((*days).clamp(1, 3650));
                    changes.push(if is_en {
                        format!("Recording auto-cleanup: {days} d.")
                    } else {
                        format!("Автоочистка записей: {days} дн.")
                    });
                }
                if let Some(lang) = ui_language.as_deref() {
                    if lang == "ru" || lang == "en" {
                        next.ui_language = lang.to_owned();
                        is_en = lang.eq_ignore_ascii_case("en");
                        changes.push(if is_en {
                            format!("Interface language: {lang}")
                        } else {
                            format!("Язык интерфейса: {lang}")
                        });
                    }
                }
            }
            ConfigAction::SetSpeech {
                remove_filler_words,
                model_unload_timeout_secs,
                language,
                add_vocabulary,
                remove_vocabulary,
            } => {
                if let Some(v) = remove_filler_words {
                    next.remove_filler_words = *v;
                    changes.push(if is_en {
                        format!("Filler removal: {}", if *v { "on" } else { "off" })
                    } else {
                        format!(
                            "Удаление слов-паразитов: {}",
                            if *v { "вкл" } else { "выкл" }
                        )
                    });
                }
                if let Some(secs) = model_unload_timeout_secs {
                    next.model_unload_timeout_secs = *secs;
                    changes.push(if is_en {
                        format!("Auto-unload model from RAM: {secs}s")
                    } else {
                        format!("Автовыгрузка модели из RAM: {secs} сек.")
                    });
                }
                if let Some(lang) = language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    next.language = lang.to_owned();
                    changes.push(if is_en {
                        format!("Transcription language: {lang}")
                    } else {
                        format!("Язык распознавания: {lang}")
                    });
                }
                if let Some(words) = add_vocabulary {
                    let mut added = Vec::new();
                    for w in words {
                        let clean = w.trim();
                        if !clean.is_empty()
                            && !next
                                .custom_vocabulary
                                .iter()
                                .any(|e| e.eq_ignore_ascii_case(clean))
                        {
                            next.custom_vocabulary.push(clean.to_owned());
                            added.push(clean.to_owned());
                        }
                    }
                    if !added.is_empty() {
                        changes.push(if is_en {
                            format!("Vocabulary: +{}", added.join(", "))
                        } else {
                            format!("Словарь: +{}", added.join(", "))
                        });
                    }
                }
                if let Some(words) = remove_vocabulary {
                    let before = next.custom_vocabulary.len();
                    next.custom_vocabulary
                        .retain(|e| !words.iter().any(|w| w.trim().eq_ignore_ascii_case(e)));
                    if next.custom_vocabulary.len() < before {
                        let removed = before - next.custom_vocabulary.len();
                        changes.push(if is_en {
                            format!("Vocabulary: removed {removed}")
                        } else {
                            format!("Словарь: удалено {removed}")
                        });
                    }
                }
            }
            ConfigAction::SetScreen {
                mode,
                scope,
                max_dimension,
                ocr_enabled,
                auto_link_ai,
                add_excluded_apps,
                remove_excluded_apps,
            } => {
                if let Some(m) = mode.as_deref() {
                    let parsed = match m {
                        "off" => Some(ScreenCaptureMode::Off),
                        "manual" => Some(ScreenCaptureMode::Manual),
                        "auto" => Some(ScreenCaptureMode::Auto),
                        _ => None,
                    };
                    if let Some(pm) = parsed {
                        next.screen_capture.mode = pm;
                        changes.push(if is_en {
                            format!("Screen capture: {m}")
                        } else {
                            format!("Захват экрана: {m}")
                        });
                    }
                }
                if let Some(sc) = scope.as_deref() {
                    let parsed = match sc {
                        "active_window" => Some(CaptureScope::ActiveWindow),
                        "display" => Some(CaptureScope::Display),
                        _ => None,
                    };
                    if let Some(ps) = parsed {
                        next.screen_capture.scope = ps;
                        changes.push(if is_en {
                            format!("Capture scope: {sc}")
                        } else {
                            format!("Область экрана: {sc}")
                        });
                    }
                }
                if let Some(dim) = max_dimension {
                    if matches!(*dim, 1920 | 2560 | 3840) {
                        next.screen_capture.max_dimension = *dim;
                        changes.push(if is_en {
                            format!("Screenshot resolution: {dim}px")
                        } else {
                            format!("Разрешение скриншотов: {dim}px")
                        });
                    }
                }
                if let Some(v) = ocr_enabled {
                    next.screen_capture.ocr_enabled = *v;
                    changes.push(format!(
                        "OCR: {}",
                        if *v {
                            if is_en {
                                "on"
                            } else {
                                "вкл"
                            }
                        } else if is_en {
                            "off"
                        } else {
                            "выкл"
                        }
                    ));
                }
                if let Some(v) = auto_link_ai {
                    next.screen_capture.auto_link_ai = *v;
                    changes.push(if is_en {
                        format!("Screen context in AI: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Контекст экрана в ИИ: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(apps) = add_excluded_apps {
                    let mut added = Vec::new();
                    for a in apps {
                        let clean = a.trim();
                        if !clean.is_empty()
                            && !next
                                .screen_capture
                                .excluded_apps
                                .iter()
                                .any(|e| e.eq_ignore_ascii_case(clean))
                        {
                            next.screen_capture.excluded_apps.push(clean.to_owned());
                            added.push(clean.to_owned());
                        }
                    }
                    if !added.is_empty() {
                        changes.push(if is_en {
                            format!("Excluded apps: +{}", added.join(", "))
                        } else {
                            format!("Исключённые приложения: +{}", added.join(", "))
                        });
                    }
                }
                if let Some(apps) = remove_excluded_apps {
                    let before = next.screen_capture.excluded_apps.len();
                    next.screen_capture
                        .excluded_apps
                        .retain(|e| !apps.iter().any(|a| a.trim().eq_ignore_ascii_case(e)));
                    if next.screen_capture.excluded_apps.len() < before {
                        let removed = before - next.screen_capture.excluded_apps.len();
                        changes.push(if is_en {
                            format!("Excluded apps: removed {removed}")
                        } else {
                            format!("Исключённые приложения: удалено {removed}")
                        });
                    }
                }
            }
            ConfigAction::SetAi {
                auto_analyze,
                auto_title,
                export_folder,
                auto_export_notes,
            } => {
                if let Some(v) = auto_analyze {
                    next.ai.auto_analyze = *v;
                    changes.push(if is_en {
                        format!("Auto AI analysis: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Авто-разбор ИИ: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(v) = auto_title {
                    next.ai.auto_title = *v;
                    changes.push(if is_en {
                        format!("Auto-title: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автозаголовок: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
                if let Some(folder) = export_folder.as_deref().map(str::trim) {
                    if folder.is_empty() {
                        next.ai.export_folder = None;
                        changes.push(if is_en {
                            "Default export folder cleared".to_owned()
                        } else {
                            "Папка экспорта по умолчанию очищена".to_owned()
                        });
                    } else {
                        next.ai.export_folder = Some(folder.to_owned());
                        changes.push(if is_en {
                            format!("Export folder: {folder}")
                        } else {
                            format!("Папка экспорта: {folder}")
                        });
                    }
                }
                if let Some(v) = auto_export_notes {
                    next.ai.auto_export_notes = *v;
                    changes.push(if is_en {
                        format!("Auto-export .md: {}", if *v { "on" } else { "off" })
                    } else {
                        format!("Автоэкспорт .md: {}", if *v { "вкл" } else { "выкл" })
                    });
                }
            }
        }
    }

    (next, changes)
}

fn build_config_state_summary(current: &crate::state::AppSettings) -> Value {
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
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/Applications/Voxi.app/Contents/MacOS/Voxi".to_owned()
            } else if cfg!(target_os = "windows") {
                "Voxi.exe".to_owned()
            } else {
                "voxi".to_owned()
            }
        });
    let mcp_config = crate::mcp::build_mcp_client_config_json();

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
- `voxi_list_recordings` — list recent recordings (`query`, `limit`).\n\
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
- `voxi_list_recordings` — список последних созвонов (`query`, `limit`).\n\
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
    current: &crate::state::AppSettings,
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
    current: &crate::state::AppSettings,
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
                verified: true,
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
  "title": "Архитектура Acme",
  "summary": "Первая строка
вторая строка ответа.",
  "key_points": [{"timestamp": "01:20", "label": "Деплой", "detail": "Обновили пайплайн",},],
  "action_items": [],
  "entities": [{"kind": "project", "name": "Acme"},],
}
```"#;
        let parsed = parse_analysis_payload(multi_fence, conv_id, 123, "deepseek-flash").unwrap();
        assert_eq!(parsed.analysis.title, "Архитектура Acme");
        assert!(parsed
            .analysis
            .summary
            .contains("Первая строка вторая строка"));
        assert_eq!(parsed.analysis.key_points.len(), 1);
        assert_eq!(parsed.analysis.entities[0].name, "Acme");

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
            clean_generated_title(r#"```json {"title": "Синк по Acme"} ```"#),
            Some("Синк по Acme".to_owned())
        );
        assert_eq!(clean_generated_title("Запись"), None);
        assert_eq!(clean_generated_title("x"), None);
    }

    #[test]
    fn continuation_appends_cleanly_without_losing_spaces_or_duplicating_overlap() {
        let mut acc = "## Сигналы\n- **Что осталось неяс".to_owned();
        append_continuation(&mut acc, "ным:** зарплата и команда.\n- Второй пункт.");
        assert_eq!(
            acc,
            "## Сигналы\n- **Что осталось неясным:** зарплата и команда.\n- Второй пункт."
        );

        let mut acc2 = "Обработка платежей: listener, Kafka, подтверждения".to_owned();
        append_continuation(&mut acc2, " и откат блоков.");
        assert_eq!(
            acc2,
            "Обработка платежей: listener, Kafka, подтверждения и откат блоков."
        );

        let mut acc3 = "Текст обрезался прямо вот тут".to_owned();
        append_continuation(
            &mut acc3,
            "<think>думаю</think>\nпрямо вот тут и пошёл дальше.",
        );
        assert_eq!(acc3, "Текст обрезался прямо вот тут и пошёл дальше.");
    }

    #[test]
    fn template_prompt_keeps_transcript_prefix_stable_across_templates() {
        let a =
            build_template_user_message("Interview", "", "[00:01] You: Hi", "Summary", "Prompt A");
        let b =
            build_template_user_message("Interview", "", "[00:01] You: Hi", "Debrief", "Prompt B");
        let shared = "Call title: Interview\n\nTranscript:\n[00:01] You: Hi\n\n---\n";
        assert!(a.starts_with(shared));
        assert!(b.starts_with(shared));
    }

    #[test]
    fn cancel_signal_aborts_pending_async_work_immediately() {
        let signal = std::sync::Arc::new(CancelSignal::new());
        let trigger = std::sync::Arc::clone(&signal);
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            trigger.cancel();
        });
        let started = std::time::Instant::now();
        let res: Result<(), String> = run_async_with_cancel(Some(&signal), async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(())
        });
        handle.join().unwrap();
        assert_eq!(res.unwrap_err(), "AI_ANALYSIS_CANCELED");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn enforces_https_for_cloud_ai_blocks_unsafe_redirects_and_localizes_defaults() {
        let http_cloud = AiSettings {
            provider: AiProvider::Cloud,
            base_url: "http://api.openai.com/v1".to_owned(),
            model: "gpt-4o-mini".to_owned(),
            api_key: "sk-secret".to_owned(),
            ..AiSettings::default()
        };
        assert!(resolve_ai_runtime(&http_cloud, false, true).is_err());

        let http_local = AiSettings {
            provider: AiProvider::Local,
            base_url: "http://127.0.0.1:11434/v1".to_owned(),
            model: "qwen3:8b".to_owned(),
            ..AiSettings::default()
        };
        assert!(resolve_ai_runtime(&http_local, false, true).is_ok());

        let orig = reqwest::Url::parse("https://api.anthropic.com/v1/messages").unwrap();
        let same = reqwest::Url::parse("https://api.anthropic.com/v1/messages/").unwrap();
        let downgrade = reqwest::Url::parse("http://api.anthropic.com/v1/messages").unwrap();
        let cross = reqwest::Url::parse("https://evil.example/v1/messages").unwrap();
        assert!(is_safe_ai_redirect(&orig, &same));
        assert!(!is_safe_ai_redirect(&orig, &downgrade));
        assert!(!is_safe_ai_redirect(&orig, &cross));

        let en_tpls = default_ai_templates_for_lang("en");
        assert_eq!(en_tpls.len(), 3);
        assert_eq!(en_tpls[0].name, "Meeting Summary");
        assert!(is_untouched_default_templates(&en_tpls));

        let empty_ans = parse_ask_answer_for_lang("{}", &[], "gpt-4o-mini", "en");
        assert_eq!(empty_ans.answer, "Unable to generate a text answer.");
    }
}

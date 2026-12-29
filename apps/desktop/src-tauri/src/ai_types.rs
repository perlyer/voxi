use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};
use voxi_domain::{AnalysisV1, TranscriptTurn};

pub(crate) const APPLE_INTELLIGENCE_SENTINEL: &str = "apple-intelligence://local";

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

pub(crate) struct ResolvedAiRuntime {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) api_key: String,
}

pub(crate) fn resolve_ai_runtime(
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
            if !cfg_apple_intelligence_available() {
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

pub use crate::storage_io::sanitize_template_filename;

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
    pub user_notes: Option<String>,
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

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AskScope {
    pub mode: String, // "all" | "current" | "project" | "selected"
    pub conversation_id: Option<String>,
    pub conversation_ids: Vec<String>,
    pub project: Option<String>,
    pub date_from_ms: Option<i64>,
    pub date_to_ms: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskCitation {
    pub conversation_id: String,
    pub title: String,
    #[serde(default)]
    pub date: String,
    pub timestamp_ms: u64,
    pub quote: String,
    #[serde(default = "default_citation_source")]
    pub source: String, // "transcript" | "screen" | "notes"
}

fn default_citation_source() -> String {
    "transcript".to_owned()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskAnswer {
    pub answer: String,
    pub citations: Vec<AskCitation>,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskChunkPayload {
    pub request_id: String,
    pub delta: String,
    pub done: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskSessionSummary {
    pub id: String,
    pub title: String,
    pub scope: AskScope,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskMessageRecord {
    pub id: String,
    pub role: String,
    pub content: String,
    pub citations: Vec<AskCitation>,
    pub model: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskSessionDetail {
    pub session: AskSessionSummary,
    pub messages: Vec<AskMessageRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SearchRecordingHit {
    pub conversation_id: String,
    pub snippet: String,
    pub source: String, // "transcript" | "summary" | "screen" | "notes" | "title"
    pub timestamp_ms: Option<u64>,
    pub rank: f64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AskCallContext {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub date: String,
    pub project: Option<String>,
    pub summary: String,
    pub user_notes: String,
    pub entities: Vec<String>,
    pub action_items: Vec<String>,
    pub excerpts: Vec<String>,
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

fn cfg_apple_intelligence_available() -> bool {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        voxi_capture_macos::apple_intelligence_available()
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    {
        false
    }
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

pub(crate) fn is_local_url(base_url: &str) -> bool {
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

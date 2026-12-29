use std::path::Path;

use serde_json::{json, Value};
use voxi_domain::{ConversationId, TranscriptTurn};
use voxi_whisper::format_timestamp_mm_ss;

use super::{
    analysis_parse::{cap_text, parse_analysis_payload, salvage_prose_analysis},
    completion::{chat_completion_messages, chat_completion_messages_with_budget},
    http::{append_ai_log, build_async_client, encode_base64, is_anthropic_url, INFERENCE_TIMEOUT},
    json_repair::{extract_and_parse_json_object, strip_think_and_fences},
};
use crate::ai_types::{
    resolve_ai_runtime, AiMemoryContext, AiSettings, AnalysisOutput, AnalysisPreset, CancelSignal,
};

const SINGLE_PASS_MAX_CHARS: usize = 12_000;
const CHUNK_MAX_CHARS: usize = 10_000;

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
    let has_memo = memory
        .user_notes
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if memory.known_entities.is_empty()
        && memory.related_calls.is_empty()
        && memory.visual_context.is_empty()
        && !has_memo
    {
        return String::new();
    }
    let mut sections = Vec::new();
    if let Some(memo) = memory
        .user_notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sections.push(format!(
            "=== USER MEMO (HIGH PRIORITY — preserve user's focus, verify and expand with transcript facts) ===\n{}",
            cap_text(memo, 1_500)
        ));
    }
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
    let stripped = crate::ai::json_repair::strip_think_tags_preserving_edges(&raw);
    let cleaned = stripped.trim().trim_matches('"').to_owned();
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

pub(super) fn build_title_excerpt(full_text: &str) -> String {
    let total_chars = full_text.chars().count();
    if total_chars <= 5_000 {
        return full_text.to_owned();
    }
    let head: String = full_text.chars().take(3_500).collect();
    let mid_start = total_chars / 2;
    let mid: String = full_text.chars().skip(mid_start).take(1_500).collect();
    format!("{head}\n...\n{mid}")
}

pub(super) fn clean_generated_title(raw: &str) -> Option<String> {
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

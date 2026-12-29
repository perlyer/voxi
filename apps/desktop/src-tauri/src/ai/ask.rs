use std::collections::HashSet;

use serde_json::{json, Value};

use super::{
    analysis_parse::cap_text,
    completion::{chat_completion_messages, stream_chat_completion_messages},
    http::{build_async_client, INFERENCE_TIMEOUT},
    json_repair::{extract_and_parse_json_object, parse_timestamp_ms, strip_think_and_fences},
};
use crate::{
    ai_types::{
        is_local_url, resolve_ai_runtime, AiProvider, AiSettings, AskAnswer, AskCallContext,
        AskCitation, AskHistoryTurn, CancelSignal, APPLE_INTELLIGENCE_SENTINEL,
    },
    storage_io::{format_date_iso, now_unix_ms},
};

pub const CITATIONS_DELIMITER: &str = "---CITATIONS---";

fn build_ask_messages(
    question: &str,
    history: &[AskHistoryTurn],
    contexts: &[AskCallContext],
    max_prompt_chars: usize,
) -> Vec<Value> {
    let mut prompt = String::new();
    prompt.push_str("=== CALL CONTEXT (sorted chronologically from oldest to newest) ===\n");
    for ctx in contexts {
        if prompt.chars().count() >= max_prompt_chars {
            break;
        }
        let date_attr = if ctx.date.trim().is_empty() {
            format_date_iso(ctx.created_at_ms)
        } else {
            ctx.date.clone()
        };
        let proj_attr = ctx
            .project
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| format!(" project=\"{p}\""))
            .unwrap_or_default();
        prompt.push_str(&format!(
            "\nCALL id=\"{}\" date=\"{date_attr}\"{proj_attr} title=\"{}\"\n",
            ctx.conversation_id, ctx.title
        ));
        if !ctx.summary.trim().is_empty() {
            prompt.push_str(&format!("Summary: {}\n", cap_text(&ctx.summary, 650)));
        }
        if !ctx.user_notes.trim().is_empty() {
            prompt.push_str(&format!("User memo: {}\n", cap_text(&ctx.user_notes, 500)));
        }
        if !ctx.entities.is_empty() {
            prompt.push_str(&format!("Entities: {}\n", ctx.entities.join(", ")));
        }
        if !ctx.action_items.is_empty() {
            prompt.push_str("Action items:\n");
            for item in ctx.action_items.iter().take(8) {
                prompt.push_str(&format!("- {}\n", cap_text(item, 220)));
            }
        }
        if !ctx.excerpts.is_empty() {
            prompt.push_str("Transcript & screen excerpts:\n");
            for line in &ctx.excerpts {
                if prompt.chars().count() + line.chars().count() > max_prompt_chars + 1_200 {
                    break;
                }
                prompt.push_str(line);
                prompt.push('\n');
            }
        }
    }

    let mut normalized_history: Vec<(&'static str, String)> = Vec::new();
    if !history.is_empty() {
        let start = history.len().saturating_sub(6);
        for turn in &history[start..] {
            let role = if turn.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let content = cap_text(&turn.content, 600);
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
    let question_content = format!("{prompt}\n=== QUESTION ===\n{}", question.trim());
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
    normalized_history
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect()
}

pub fn format_ask_context_for_prompt(
    contexts: &[AskCallContext],
    max_prompt_chars: usize,
) -> String {
    let msgs = build_ask_messages("", &[], contexts, max_prompt_chars);
    msgs.first()
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

/// Streams a clean Markdown answer and strips the trailing `---CITATIONS---` JSON block from live deltas.
#[derive(Default)]
pub struct CitationStreamFilter {
    pending: String,
    stopped: bool,
}

impl CitationStreamFilter {
    pub fn push(&mut self, delta: &str) -> String {
        if self.stopped || delta.is_empty() {
            return String::new();
        }
        self.pending.push_str(delta);
        if let Some(pos) = self.pending.find(CITATIONS_DELIMITER) {
            let emit = self.pending[..pos].trim_end().to_owned();
            self.pending.clear();
            self.stopped = true;
            return emit;
        }
        // Keep enough trailing characters so a split delimiter never flickers in the UI.
        let hold = CITATIONS_DELIMITER.len() + 2;
        if self.pending.len() <= hold {
            return String::new();
        }
        let mut split = self.pending.len() - hold;
        while split > 0 && !self.pending.is_char_boundary(split) {
            split -= 1;
        }
        let emit = self.pending[..split].to_owned();
        self.pending.drain(..split);
        emit
    }

    pub fn finish(&mut self) -> String {
        if self.stopped {
            return String::new();
        }
        if let Some(pos) = self.pending.find(CITATIONS_DELIMITER) {
            let emit = self.pending[..pos].trim_end().to_owned();
            self.pending.clear();
            self.stopped = true;
            return emit;
        }
        self.stopped = true;
        std::mem::take(&mut self.pending)
    }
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
    let is_local = is_local_url(&base_url);
    let max_prompt_chars = if base_url == APPLE_INTELLIGENCE_SENTINEL {
        7_500
    } else if is_local {
        14_500
    } else {
        36_000
    };
    let today = format_date_iso(now_unix_ms());

    let lang_instruction = if ui_language.eq_ignore_ascii_case("en") {
        "Respond strictly in English."
    } else {
        "Отвечай строго на русском языке."
    };

    let system_prompt = format!(
        "You are Voxi, a private local meeting memory assistant. Today is {today}. Answer the user's question ONLY from the provided call records, user memos, transcripts, and screen OCR excerpts. Calls are sorted chronologically from oldest to newest with explicit `date=\"YYYY-MM-DD\"` attributes — track how requirements, decisions, and commitments evolved over time. {lang_instruction} Return valid JSON only (no markdown fences) with schema: {{\"answer\": string, \"citations\": [{{\"conversation_id\": string, \"timestamp\": \"MM:SS\", \"quote\": string, \"source\": \"transcript\" | \"screen\" | \"notes\"}}]}}. Only cite exact conversation_id values and [MM:SS] timestamps present in the context. If the answer isn't in the records, say so honestly."
    );

    let messages = build_ask_messages(clean_question, history, contexts, max_prompt_chars);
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

#[allow(clippy::too_many_arguments)]
pub fn answer_question_streaming<F>(
    settings: &AiSettings,
    question: &str,
    history: &[AskHistoryTurn],
    contexts: &[AskCallContext],
    ui_language: &str,
    cancel: Option<&CancelSignal>,
    mut on_delta: F,
) -> Result<AskAnswer, String>
where
    F: FnMut(&str),
{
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
    let is_local = is_local_url(&base_url);
    let max_prompt_chars = if base_url == APPLE_INTELLIGENCE_SENTINEL {
        7_500
    } else if is_local {
        14_500
    } else {
        36_000
    };
    let today = format_date_iso(now_unix_ms());

    let lang_instruction = if ui_language.eq_ignore_ascii_case("en") {
        "Respond strictly in English."
    } else {
        "Отвечай строго на русском языке."
    };

    let system_prompt = format!(
        "You are Voxi, a private local meeting memory assistant. Today is {today}. Answer the user's question ONLY from the provided call records, user memos, transcripts, and screen OCR excerpts. Calls are sorted chronologically from oldest to newest with explicit `date=\"YYYY-MM-DD\"` attributes — pay close attention to dates when explaining how requirements, scope, or promises changed over time. {lang_instruction} First write a clear Markdown answer (citing dates like `2026-12-10` and timestamps `[MM:SS]` inline when helpful). Then append a final line `{CITATIONS_DELIMITER}` followed ONLY by a valid JSON array of citations: [{{\"conversation_id\":\"exact_id\",\"timestamp\":\"MM:SS\",\"quote\":\"short quote\",\"source\":\"transcript\"|\"screen\"|\"notes\"}}]. Never invent conversation_id values. If the answer isn't in the records, say so honestly."
    );

    let messages = build_ask_messages(clean_question, history, contexts, max_prompt_chars);
    let client = build_async_client(INFERENCE_TIMEOUT)?;
    let mut filter = CitationStreamFilter::default();

    let raw = stream_chat_completion_messages(
        &client,
        &base_url,
        api_key,
        model,
        &system_prompt,
        &messages,
        4096,
        cancel,
        None,
        |chunk| {
            let safe = filter.push(chunk);
            if !safe.is_empty() {
                on_delta(&safe);
            }
        },
    )?;

    let tail = filter.finish();
    if !tail.is_empty() {
        on_delta(&tail);
    }

    Ok(parse_ask_answer_for_lang(
        &raw,
        contexts,
        model,
        ui_language,
    ))
}

fn parse_citations_array(arr: &[Value], contexts: &[AskCallContext]) -> Vec<AskCitation> {
    let meta_by_id: std::collections::HashMap<&str, (&str, &str)> = contexts
        .iter()
        .map(|c| {
            (
                c.conversation_id.as_str(),
                (c.title.as_str(), c.date.as_str()),
            )
        })
        .collect();
    let default_ctx = contexts.first();
    let mut seen_citations = HashSet::new();

    arr.iter()
        .filter_map(|item| {
            let raw_id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let (conv_id, title, date) = if let Some(&(t, d)) = meta_by_id.get(raw_id) {
                (raw_id.to_owned(), t.to_owned(), d.to_owned())
            } else if raw_id.is_empty() && contexts.len() == 1 {
                let single = default_ctx?;
                (
                    single.conversation_id.clone(),
                    single.title.clone(),
                    single.date.clone(),
                )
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

            let source = match item
                .get("source")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("screen") | Some("ocr") => "screen".to_owned(),
                Some("notes") | Some("memo") => "notes".to_owned(),
                _ => "transcript".to_owned(),
            };

            let dedup = (conv_id.clone(), timestamp_ms / 1_000, source.clone());
            if !seen_citations.insert(dedup) {
                return None;
            }
            Some(AskCitation {
                conversation_id: conv_id,
                title,
                date,
                timestamp_ms,
                quote,
                source,
            })
        })
        .take(12)
        .collect()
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

    // 1. Streaming delimiter format: Markdown body + `---CITATIONS---` + JSON array.
    if let Some(delim_pos) = cleaned.find(CITATIONS_DELIMITER) {
        let answer = cleaned[..delim_pos].trim().to_owned();
        let tail_raw = strip_think_and_fences(&cleaned[delim_pos + CITATIONS_DELIMITER.len()..]);
        let citations = extract_citations_json_array(&tail_raw)
            .map(|arr| parse_citations_array(&arr, contexts))
            .unwrap_or_default();
        return AskAnswer {
            answer: if answer.is_empty() {
                if ui_language.eq_ignore_ascii_case("en") {
                    "Unable to generate a text answer.".to_owned()
                } else {
                    "Не удалось сформировать текстовый ответ.".to_owned()
                }
            } else {
                answer
            },
            citations,
            model: model.to_owned(),
            session_id: None,
        };
    }

    // 2. Legacy structured JSON object fallback.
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
            session_id: None,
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

    let citations = value
        .get("citations")
        .and_then(Value::as_array)
        .map(|arr| parse_citations_array(arr, contexts))
        .unwrap_or_default();

    AskAnswer {
        answer,
        citations,
        model: model.to_owned(),
        session_id: None,
    }
}

fn extract_citations_json_array(raw: &str) -> Option<Vec<Value>> {
    let trimmed = raw.trim();
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed) {
        return Some(arr);
    }
    let start = trimmed.find('[')?;
    let end = trimmed.rfind(']')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end])
        .ok()
        .and_then(|v| v.as_array().cloned())
}

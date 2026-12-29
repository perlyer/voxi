use std::path::Path;

use serde_json::{json, Value};

use super::{
    http::{
        append_ai_log, call_apple_intelligence, is_anthropic_url, is_openai_reasoning_model,
        run_async_with_cancel, send_post_with_transient_retries,
    },
    json_repair::{
        append_continuation, diagnose_empty_openai_response, extract_and_parse_json_object,
        extract_message_text, extract_message_text_raw, strip_think_and_fences,
        MAX_MARKDOWN_CONTINUATIONS,
    },
};
use crate::ai_types::{is_local_url, CancelSignal, APPLE_INTELLIGENCE_SENTINEL};

pub(super) struct CompletionChunk {
    pub(super) text: Option<String>,
    pub(super) raw_text: Option<String>,
    pub(super) truncated: bool,
    pub(super) has_reasoning: bool,
    pub(super) parsed: Value,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn chat_completion_messages(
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
pub(super) fn execute_single_completion(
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
pub(crate) fn chat_completion_messages_with_budget(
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
                        let summary = err.split(':').next().unwrap_or("request_error").trim();
                        append_ai_log(
                            log_path,
                            &format!(
                                "truncated_continue_err model={model} kind={summary} err_len={}",
                                err.len()
                            ),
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

/// Streams a chat completion via SSE (`text/event-stream`) using `reqwest::Response::chunk()`,
/// falling back gracefully to non-streaming completion when the provider does not stream.
#[allow(clippy::too_many_arguments)]
pub(super) fn stream_chat_completion_messages<F>(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    messages: &[Value],
    token_budget: u32,
    cancel: Option<&CancelSignal>,
    log_path: Option<&Path>,
    mut on_delta: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    if base_url == APPLE_INTELLIGENCE_SENTINEL {
        if cancel.is_some_and(CancelSignal::is_canceled) {
            return Err("AI_ANALYSIS_CANCELED".to_owned());
        }
        let text = call_apple_intelligence(system_prompt, messages)?;
        on_delta(&text);
        return Ok(text);
    }

    let is_anthropic = is_anthropic_url(base_url);
    let local_endpoint = is_local_url(base_url);
    let reasoning_openai = !is_anthropic && is_openai_reasoning_model(base_url, model);

    let (url, body, headers, bearer): (String, Value, Vec<(&str, &str)>, Option<&str>) =
        if is_anthropic {
            let mut h = vec![
                ("anthropic-version", "2023-06-01"),
                ("accept", "text/event-stream"),
            ];
            if !api_key.is_empty() {
                h.push(("x-api-key", api_key));
            }
            (
                format!("{base_url}/messages"),
                json!({
                    "model": model,
                    "max_tokens": token_budget,
                    "temperature": 0.2,
                    "stream": true,
                    "system": system_prompt,
                    "messages": messages,
                }),
                h,
                None,
            )
        } else {
            let mut full_messages = Vec::with_capacity(messages.len() + 1);
            full_messages.push(json!({ "role": "system", "content": system_prompt }));
            full_messages.extend(messages.iter().cloned());
            let mut b = json!({
                "model": model,
                "messages": full_messages,
                "stream": true,
            });
            if reasoning_openai {
                b["max_completion_tokens"] = json!(token_budget);
            } else {
                b["temperature"] = json!(0.2);
                b["max_tokens"] = json!(token_budget);
            }
            if local_endpoint {
                b["chat_template_kwargs"] = json!({ "enable_thinking": false });
            }
            let h = if local_endpoint {
                vec![("connection", "close"), ("accept", "text/event-stream")]
            } else {
                vec![("accept", "text/event-stream")]
            };
            (format!("{base_url}/chat/completions"), b, h, Some(api_key))
        };

    let res = run_async_with_cancel(cancel, async {
        let mut req = client.post(&url);
        for &(k, v) in &headers {
            req = req.header(k, v);
        }
        if let Some(tok) = bearer.filter(|s| !s.is_empty()) {
            req = req.bearer_auth(tok);
        }
        let mut resp = req
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("AI request failed: {e}"))?;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(format!(
                "SSE_HTTP_FALLBACK:{status}:body_len={}",
                text.len()
            ));
        }
        if !content_type.contains("text/event-stream") {
            let body_text = resp
                .text()
                .await
                .map_err(|e| format!("Failed to read AI response: {e}"))?;
            let parsed: Value = serde_json::from_str(&body_text)
                .map_err(|e| format!("Invalid AI JSON response: {e}"))?;
            let text = if is_anthropic {
                parsed
                    .get("content")
                    .and_then(extract_message_text)
                    .unwrap_or_default()
            } else {
                parsed
                    .pointer("/choices/0/message/content")
                    .and_then(extract_message_text)
                    .unwrap_or_default()
            };
            if !text.is_empty() {
                on_delta(&text);
            }
            return Ok(text);
        }

        let mut buf = String::new();
        let mut byte_buf: Vec<u8> = Vec::new();
        let mut accumulated = String::new();
        let mut think_filter = StreamThinkFilter::default();

        let mut process_sse_line = |raw_line: &str| {
            let Some(data) = raw_line.strip_prefix("data:").map(str::trim) else {
                return;
            };
            if data.is_empty() || data == "[DONE]" {
                return;
            }
            let Ok(val) = serde_json::from_str::<Value>(data) else {
                return;
            };
            let delta_piece = if is_anthropic {
                if val.get("type").and_then(Value::as_str) == Some("content_block_delta") {
                    val.pointer("/delta/text")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                } else {
                    None
                }
            } else {
                val.pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            if let Some(piece) = delta_piece {
                if !piece.is_empty() {
                    accumulated.push_str(&piece);
                    // Suppress raw <think>/<thought> blocks from live UI stream.
                    let safe = think_filter.push(&piece);
                    if !safe.is_empty() {
                        on_delta(&safe);
                    }
                }
            }
        };

        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("AI stream interrupted: {e}"))?
        {
            if cancel.is_some_and(CancelSignal::is_canceled) {
                return Err("AI_ANALYSIS_CANCELED".to_owned());
            }
            byte_buf.extend_from_slice(&chunk);
            loop {
                match std::str::from_utf8(&byte_buf) {
                    Ok(valid) => {
                        buf.push_str(valid);
                        byte_buf.clear();
                        break;
                    }
                    Err(e) => {
                        let valid_up_to = e.valid_up_to();
                        if valid_up_to > 0 {
                            if let Ok(prefix) = std::str::from_utf8(&byte_buf[..valid_up_to]) {
                                buf.push_str(prefix);
                            }
                            byte_buf.drain(..valid_up_to);
                        }
                        if let Some(err_len) = e.error_len() {
                            buf.push('\u{FFFD}');
                            byte_buf.drain(..err_len.max(1));
                        } else {
                            break;
                        }
                    }
                }
            }
            while let Some(nl) = buf.find('\n') {
                let raw_line = buf[..nl].trim_end_matches('\r').to_owned();
                buf.drain(..=nl);
                process_sse_line(&raw_line);
            }
        }
        // Flush any remaining UTF-8 bytes and a trailing SSE line without '\n'.
        if !byte_buf.is_empty() {
            buf.push_str(&String::from_utf8_lossy(&byte_buf));
            byte_buf.clear();
        }
        let trailing = buf.trim_end_matches('\r');
        if !trailing.is_empty() {
            process_sse_line(trailing);
        }
        let tail = think_filter.finish();
        if !tail.is_empty() {
            on_delta(&tail);
        }
        Ok(accumulated)
    });

    match res {
        Ok(text) if !text.trim().is_empty() => Ok(text),
        Ok(_) => chat_completion_messages_with_budget(
            client,
            base_url,
            api_key,
            model,
            system_prompt,
            messages,
            false,
            token_budget,
            cancel,
            log_path,
        ),
        Err(err) if err.starts_with("SSE_HTTP_FALLBACK:") => {
            append_ai_log(log_path, &format!("sse_fallback model={model} {err}"));
            chat_completion_messages_with_budget(
                client,
                base_url,
                api_key,
                model,
                system_prompt,
                messages,
                false,
                token_budget,
                cancel,
                log_path,
            )
        }
        Err(err) => Err(err),
    }
}

#[derive(Default)]
pub(super) struct StreamThinkFilter {
    close_tag: Option<&'static str>,
    pending: String,
}

impl StreamThinkFilter {
    pub(super) fn push(&mut self, chunk: &str) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.pending.push_str(chunk);
        let mut out = String::new();
        loop {
            if let Some(close) = self.close_tag {
                let lower = self.pending.to_ascii_lowercase();
                if let Some(end) = lower.find(close) {
                    self.pending.drain(..end + close.len());
                    self.close_tag = None;
                } else {
                    let hold = close.len().saturating_sub(1);
                    if self.pending.len() > hold {
                        let mut cut = self.pending.len() - hold;
                        while cut > 0 && !self.pending.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        self.pending.drain(..cut);
                    }
                    break;
                }
            } else {
                let lower = self.pending.to_ascii_lowercase();
                let open_match = [("<think>", "</think>"), ("<thought>", "</thought>")]
                    .into_iter()
                    .filter_map(|(open, close)| {
                        lower.find(open).map(|idx| (idx, open.len(), close))
                    })
                    .min_by_key(|(idx, _, _)| *idx);
                if let Some((start, open_len, close)) = open_match {
                    out.push_str(&self.pending[..start]);
                    self.pending.drain(..start + open_len);
                    self.close_tag = Some(close);
                } else {
                    // Hold at most the longest open tag length minus 1 bytes so split tags never leak.
                    const MAX_OPEN_HOLD: usize = "<thought>".len() - 1;
                    if self.pending.len() > MAX_OPEN_HOLD {
                        let mut cut = self.pending.len() - MAX_OPEN_HOLD;
                        while cut > 0 && !self.pending.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        out.push_str(&self.pending[..cut]);
                        self.pending.drain(..cut);
                    }
                    break;
                }
            }
        }
        out
    }

    pub(super) fn finish(&mut self) -> String {
        if self.close_tag.is_some() {
            self.pending.clear();
            String::new()
        } else {
            std::mem::take(&mut self.pending)
        }
    }
}

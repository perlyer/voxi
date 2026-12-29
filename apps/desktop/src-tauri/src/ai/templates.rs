use std::{path::Path, time::Duration};

use serde_json::json;
use voxi_domain::TranscriptTurn;

use super::{
    analysis::{chunk_transcript_lines, format_transcript_lines},
    completion::chat_completion_messages_with_budget,
    http::build_async_client,
    json_repair::{strip_markdown_outer_fence, strip_tag_block},
};
use crate::ai_types::{
    is_local_url, resolve_ai_runtime, AiProvider, AiSettings, CancelSignal,
    APPLE_INTELLIGENCE_SENTINEL,
};

pub(super) fn build_template_user_message(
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
    generate_template_markdown_with_memo(
        settings,
        template_name,
        template_prompt,
        conversation_title,
        turns,
        visual_context,
        None,
        cancel,
        log_path,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn generate_template_markdown_with_memo(
    settings: &AiSettings,
    template_name: &str,
    template_prompt: &str,
    conversation_title: &str,
    turns: &[TranscriptTurn],
    visual_context: &[String],
    user_notes: Option<&str>,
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
    if let Some(memo) = user_notes.map(str::trim).filter(|s| !s.is_empty()) {
        visual_block.push_str("\n\n=== USER MEMO (HIGH PRIORITY — preserve user's bullets/numbers, verify and expand with transcript facts) ===\n");
        visual_block.push_str(memo);
    }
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

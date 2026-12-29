use serde_json::Value;

pub(crate) fn strip_think_tags_preserving_edges(raw: &str) -> String {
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

pub(super) fn diagnose_empty_openai_response(parsed: &Value) -> String {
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

pub(super) fn extract_message_text(value: &Value) -> Option<String> {
    extract_message_text_raw(value).and_then(|s| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

pub(super) fn extract_message_text_raw(value: &Value) -> Option<String> {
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

pub(super) fn strip_tag_block(text: &mut String, open_tag: &str, close_tag: &str) {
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

pub(super) fn strip_tag_block_empty(text: &mut String, open_tag: &str, close_tag: &str) {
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

pub(super) fn strip_think_and_fences(raw: &str) -> String {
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

pub(super) fn repair_relaxed_json(input: &str) -> String {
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

pub(super) fn close_truncated_json(input: &str) -> String {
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

pub(super) fn extract_outer_json_object(text: &str) -> Option<&str> {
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

pub(super) fn extract_and_parse_json_object(text: &str) -> Option<Value> {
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

pub(crate) fn strip_markdown_outer_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
        if let Some(inner) = after_lang.strip_suffix("```") {
            return inner.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

pub(super) const MAX_MARKDOWN_CONTINUATIONS: usize = 2;

pub(super) fn append_continuation(accumulated: &mut String, raw_chunk: &str) {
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

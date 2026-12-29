use std::collections::HashSet;

use serde_json::Value;
use voxi_domain::{
    AnalysisActionItem, AnalysisEntity, AnalysisKeyPoint, AnalysisV1, ConversationId,
};

use super::json_repair::{
    extract_and_parse_json_object, parse_timestamp_ms, strip_think_and_fences,
};
use voxi_whisper::format_timestamp_mm_ss;

use crate::ai_types::{is_placeholder_entity_name, AnalysisOutput, SuggestedConversationLink};

pub(super) fn salvage_prose_analysis(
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

pub(super) fn cap_text(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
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

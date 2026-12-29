use std::time::Duration;

use serde::{Deserialize, Serialize};
use voxi_domain::AnalysisActionItem;

use crate::{
    ai::http::{build_client, validate_https_or_local_url},
    settings_store::{WebhookConfig, WebhookTrigger},
};

const MAX_WEBHOOK_PAYLOAD_BYTES: usize = 64 * 1024;
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WebhookPayload {
    pub event: String,
    pub conversation_id: String,
    pub title: String,
    pub created_at: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub project: Option<String>,
    pub summary: Option<String>,
    pub action_items: Vec<AnalysisActionItem>,
    pub user_notes: Option<String>,
    pub notes_markdown: Option<String>,
    pub transcript_excerpt: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WebhookTestResult {
    pub ok: bool,
    pub status: Option<u16>,
    pub message: String,
}

pub fn validate_webhook_url(raw: &str) -> Result<reqwest::Url, String> {
    validate_https_or_local_url(raw, "Webhook", false)
}

pub fn webhook_matches(hook: &WebhookConfig, event: WebhookTrigger, project: Option<&str>) -> bool {
    if !hook.enabled {
        return false;
    }
    let trigger_ok = match hook.trigger {
        WebhookTrigger::Both => true,
        WebhookTrigger::Transcription => event == WebhookTrigger::Transcription,
        WebhookTrigger::Analysis => event == WebhookTrigger::Analysis,
    };
    if !trigger_ok {
        return false;
    }
    if let Some(filter) = hook
        .project_filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return project.is_some_and(|p| p.trim().eq_ignore_ascii_case(filter));
    }
    true
}

pub fn serialize_bounded_payload(mut payload: WebhookPayload) -> Result<String, String> {
    let mut json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    if json.len() <= MAX_WEBHOOK_PAYLOAD_BYTES {
        return Ok(json);
    }
    if let Some(ref mut excerpt) = payload.transcript_excerpt {
        *excerpt = excerpt.chars().take(2_000).collect();
    }
    if let Some(ref mut notes) = payload.notes_markdown {
        *notes = notes.chars().take(8_000).collect();
    }
    if let Some(ref mut memo) = payload.user_notes {
        *memo = memo.chars().take(4_000).collect();
    }
    json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    if json.len() <= MAX_WEBHOOK_PAYLOAD_BYTES {
        return Ok(json);
    }
    payload.transcript_excerpt = None;
    if let Some(ref mut notes) = payload.notes_markdown {
        *notes = notes.chars().take(2_000).collect();
    }
    if let Some(ref mut memo) = payload.user_notes {
        *memo = memo.chars().take(1_000).collect();
    }
    json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    if json.len() > MAX_WEBHOOK_PAYLOAD_BYTES {
        payload.notes_markdown = None;
        payload.user_notes = None;
        json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    }
    Ok(json)
}

fn parse_auth_header(raw: Option<&str>) -> Option<(String, String)> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, val)) = trimmed.split_once(':') {
        let n = name.trim();
        let v = val.trim();
        if !n.is_empty()
            && !v.is_empty()
            && !n.chars().any(|c| c.is_ascii_whitespace())
            && reqwest::header::HeaderName::from_bytes(n.as_bytes()).is_ok()
        {
            return Some((n.to_owned(), v.to_owned()));
        }
    }
    Some(("Authorization".to_owned(), trimmed.to_owned()))
}

pub fn send_webhook_sync(hook: &WebhookConfig, payload: WebhookPayload) -> WebhookTestResult {
    let url = match validate_webhook_url(&hook.url) {
        Ok(u) => u,
        Err(err) => {
            return WebhookTestResult {
                ok: false,
                status: None,
                message: err,
            };
        }
    };
    let body = match serialize_bounded_payload(payload) {
        Ok(b) => b,
        Err(err) => {
            return WebhookTestResult {
                ok: false,
                status: None,
                message: err,
            };
        }
    };
    let client = match build_client(WEBHOOK_TIMEOUT) {
        Ok(c) => c,
        Err(err) => {
            return WebhookTestResult {
                ok: false,
                status: None,
                message: err,
            };
        }
    };
    let auth = parse_auth_header(hook.auth_header.as_deref());

    for attempt in 0..=1 {
        let mut req = client
            .post(url.clone())
            .header("content-type", "application/json")
            .body(body.clone());
        if let Some((ref name, ref val)) = auth {
            req = req.header(name.as_str(), val.as_str());
        }
        match req.send() {
            Ok(resp) => {
                let code = resp.status().as_u16();
                if resp.status().is_success() {
                    return WebhookTestResult {
                        ok: true,
                        status: Some(code),
                        message: format!("HTTP {code}"),
                    };
                }
                if attempt == 0 && (code == 429 || code >= 500) {
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
                return WebhookTestResult {
                    ok: false,
                    status: Some(code),
                    message: format!("Webhook returned HTTP {code}"),
                };
            }
            Err(err) => {
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
                return WebhookTestResult {
                    ok: false,
                    status: None,
                    message: format!("Webhook request failed: {err}"),
                };
            }
        }
    }
    WebhookTestResult {
        ok: false,
        status: None,
        message: "Webhook delivery failed".to_owned(),
    }
}

pub fn dispatch_webhooks(
    hooks: Vec<WebhookConfig>,
    event: WebhookTrigger,
    payload: WebhookPayload,
) {
    let matching: Vec<WebhookConfig> = hooks
        .into_iter()
        .filter(|h| webhook_matches(h, event, payload.project.as_deref()))
        .collect();
    if matching.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for hook in matching {
            let _ = send_webhook_sync(&hook, payload.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_webhook_urls_strictly() {
        assert!(validate_webhook_url("https://hooks.example.com/voxi").is_ok());
        assert!(validate_webhook_url("http://127.0.0.1:5678/webhook").is_ok());
        assert!(validate_webhook_url("http://hooks.example.com/voxi").is_err());
        assert!(validate_webhook_url("https://user:pass@hooks.example.com/voxi").is_err());
    }

    #[test]
    fn filters_webhooks_by_trigger_and_project() {
        let hook = WebhookConfig {
            id: "1".to_owned(),
            name: "Acme".to_owned(),
            url: "https://hooks.example.com/voxi".to_owned(),
            enabled: true,
            trigger: WebhookTrigger::Analysis,
            project_filter: Some("acme".to_owned()),
            auth_header: None,
        };
        assert!(!webhook_matches(
            &hook,
            WebhookTrigger::Transcription,
            Some("Acme")
        ));
        assert!(webhook_matches(
            &hook,
            WebhookTrigger::Analysis,
            Some("Acme")
        ));
        assert!(!webhook_matches(
            &hook,
            WebhookTrigger::Analysis,
            Some("Other")
        ));
    }

    #[test]
    fn caps_webhook_payload_at_64kib() {
        let payload = WebhookPayload {
            event: "analysis_ready".to_owned(),
            conversation_id: "c1".to_owned(),
            title: "Long Call".to_owned(),
            created_at: "1970-01-01".to_owned(),
            created_at_ms: 0,
            duration_ms: 1000,
            project: None,
            summary: Some("Summary".to_owned()),
            action_items: Vec::new(),
            user_notes: Some("z".repeat(20_000)),
            notes_markdown: Some("x".repeat(80_000)),
            transcript_excerpt: Some("y".repeat(80_000)),
        };
        let encoded = serialize_bounded_payload(payload).unwrap();
        assert!(encoded.len() <= MAX_WEBHOOK_PAYLOAD_BYTES);
    }

    #[test]
    fn parse_auth_header_preserves_bearer_tokens_with_colons() {
        assert_eq!(
            parse_auth_header(Some("Bearer client_id:secret:token")),
            Some((
                "Authorization".to_owned(),
                "Bearer client_id:secret:token".to_owned()
            ))
        );
        assert_eq!(
            parse_auth_header(Some("X-Webhook-Secret: abc:def")),
            Some(("X-Webhook-Secret".to_owned(), "abc:def".to_owned()))
        );
    }
}

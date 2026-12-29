use std::{collections::HashSet, time::Duration};

use serde_json::json;
use voxi_domain::ConversationId;

use super::{
    analysis::clean_generated_title,
    analysis_parse::salvage_prose_analysis,
    completion::StreamThinkFilter,
    http::{is_safe_ai_redirect, normalize_listed_model_id, run_async_with_cancel},
    json_repair::append_continuation,
    json_repair::{
        diagnose_empty_openai_response, extract_message_text, extract_outer_json_object,
        strip_think_and_fences,
    },
    templates::build_template_user_message,
    *,
};
use crate::ai_types::{resolve_ai_runtime, AskCallContext};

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
        user_notes: None,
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
        date: "2026-12-01".to_owned(),
        project: Some("Voxi".to_owned()),
        summary: "Discussed WAV cache".to_owned(),
        user_notes: String::new(),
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
    assert_eq!(parsed.citations[0].date, "2026-12-01");
    assert_eq!(parsed.citations[0].timestamp_ms, 135_000);
}

#[test]
fn ask_streaming_strips_citations_delimiter_and_includes_dates() {
    let contexts = vec![AskCallContext {
        conversation_id: "c1".to_owned(),
        title: "Scope Review".to_owned(),
        created_at_ms: 1_733_011_200_000,
        date: "2026-12-01".to_owned(),
        project: Some("ACME".to_owned()),
        summary: "Initial scope agreed".to_owned(),
        user_notes: "Remember deadline Dec 20".to_owned(),
        entities: vec![],
        action_items: vec![],
        excerpts: vec![],
    }];
    let prompt = format_ask_context_for_prompt(&contexts, 8_000);
    assert!(prompt.contains("date=\"2026-12-01\""));
    assert!(prompt.contains("project=\"ACME\""));
    assert!(prompt.contains("User memo: Remember deadline Dec 20"));

    let mut filter = CitationStreamFilter::default();
    let mut streamed = String::new();
    for chunk in [
        "Requirements ",
        "changed on 2026-12-01.\n---CITA",
        "TIONS---\n[{\"conversation_id\":\"c1\",\"timestamp\":\"01:05\",\"quote\":\"changed\",\"source\":\"screen\"}]",
    ] {
        streamed.push_str(&filter.push(chunk));
    }
    streamed.push_str(&filter.finish());
    assert_eq!(streamed, "Requirements changed on 2026-12-01.");

    let full = format!(
        "Requirements changed on 2026-12-01.\n{CITATIONS_DELIMITER}\n[{{\"conversation_id\":\"c1\",\"timestamp\":\"01:05\",\"quote\":\"changed\",\"source\":\"screen\"}}]"
    );
    let parsed = parse_ask_answer(&full, &contexts, "qwen3:8b");
    assert_eq!(parsed.answer, "Requirements changed on 2026-12-01.");
    assert_eq!(parsed.citations.len(), 1);
    assert_eq!(parsed.citations[0].source, "screen");
    assert_eq!(parsed.citations[0].date, "2026-12-01");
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
    let parsed_trunc = parse_analysis_payload(truncated, conv_id, 123, "deepseek-flash").unwrap();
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
        clean_generated_title("Title: **Weekly Platform Architecture Sync**\nExtra explanation"),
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
    let a = build_template_user_message("Interview", "", "[00:01] You: Hi", "Summary", "Prompt A");
    let b = build_template_user_message("Interview", "", "[00:01] You: Hi", "Debrief", "Prompt B");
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

#[test]
fn parse_ask_answer_preserves_code_fences_and_parses_fenced_citations() {
    let contexts = vec![AskCallContext {
        conversation_id: "conv-1".to_owned(),
        title: "API Review".to_owned(),
        created_at_ms: 1_000,
        date: "2026-12-20".to_owned(),
        project: None,
        summary: String::new(),
        user_notes: String::new(),
        entities: vec![],
        action_items: vec![],
        excerpts: vec![],
    }];
    let raw = "<think>planning</think>\nRun this command:\n```bash\ncargo test\n```\nDone.\n---CITATIONS---\n```json\n[{\"conversation_id\":\"conv-1\",\"timestamp\":\"01:05\",\"quote\":\"Run cargo test\",\"source\":\"transcript\"}]\n```";
    let parsed = parse_ask_answer_for_lang(raw, &contexts, "qwen3:8b", "en");
    assert!(parsed.answer.contains("Run this command:"));
    assert!(parsed.answer.contains("```bash\ncargo test\n```"));
    assert!(parsed.answer.contains("Done."));
    assert_eq!(parsed.citations.len(), 1);
    assert_eq!(parsed.citations[0].conversation_id, "conv-1");
    assert_eq!(parsed.citations[0].timestamp_ms, 65_000);
}

#[test]
fn stream_think_filter_handles_split_tags_and_thought_case_insensitively() {
    let mut filter = StreamThinkFilter::default();
    let mut out = String::new();
    for chunk in [
        "Hello <TH",
        "INK>secret ",
        "reasoning</th",
        "ink> world <tho",
        "ught>more",
        "</THOUGHT>!",
    ] {
        out.push_str(&filter.push(chunk));
    }
    out.push_str(&filter.finish());
    assert_eq!(out, "Hello  world !");
}

#[test]
fn configurator_retention_days_zero_disables_cleanup_and_reports_clamped_value() {
    let current = crate::settings_store::AppSettings {
        ui_language: "en".to_owned(),
        retention_days: Some(30),
        ..Default::default()
    };

    let (disabled, changes_zero) = apply_config_actions(
        &current,
        &[ConfigAction::SetGeneral {
            audio_feedback_enabled: None,
            autostart_enabled: None,
            start_hidden: None,
            retention_days: Some(0),
            clear_retention: None,
            ui_language: None,
        }],
    );
    assert_eq!(disabled.retention_days, None);
    assert!(changes_zero.iter().any(|c| c.contains("disabled")));

    let (clamped, changes_hi) = apply_config_actions(
        &current,
        &[ConfigAction::SetGeneral {
            audio_feedback_enabled: None,
            autostart_enabled: None,
            start_hidden: None,
            retention_days: Some(9999),
            clear_retention: None,
            ui_language: None,
        }],
    );
    assert_eq!(clamped.retention_days, Some(3650));
    assert!(changes_hi.iter().any(|c| c.contains("3650 d.")));
}

#[test]
fn strip_think_tags_strips_vlm_reasoning_wrappers() {
    let cleaned = strip_think_tags_preserving_edges(
        "<thought>analyzing slide</thought>\n\"Q4 roadmap chart\"",
    )
    .trim()
    .trim_matches('"')
    .to_owned();
    assert_eq!(cleaned, "Q4 roadmap chart");
}

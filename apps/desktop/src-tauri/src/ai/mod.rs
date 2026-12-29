mod analysis;
mod analysis_parse;
mod ask;
pub(crate) mod completion;
mod configurator;
mod configurator_actions;
pub(crate) mod http;
mod json_repair;
mod templates;
#[cfg(test)]
mod tests;

pub use crate::ai_types::{
    default_ai_templates, default_ai_templates_for_lang, is_placeholder_entity_name,
    is_untouched_default_templates, match_project_rule, normalize_base_url,
    sanitize_template_filename, AiConnectionCheck, AiMemoryContext, AiProjectRule, AiProvider,
    AiProviderProfile, AiSettings, AiTemplate, AnalysisOutput, AnalysisPreset, AskAnswer,
    AskChunkPayload, AskCitation, AskHistoryTurn, AskMessageRecord, AskScope, AskSessionDetail,
    AskSessionSummary, CancelSignal, ConfigAction, LocalAiProbe, RelatedCallContext,
    SearchRecordingHit, SuggestedConversationLink,
};

pub use analysis::{
    analyze_screenshot_image, analyze_transcript_with_controls, chunk_transcript_lines,
    format_memory_context_block, format_transcript_lines, generate_call_title, preset_guidance,
};
pub use analysis_parse::{parse_analysis_payload, render_analysis_markdown};
pub use ask::{
    answer_question, answer_question_streaming, format_ask_context_for_prompt, parse_ask_answer,
    parse_ask_answer_for_lang, CitationStreamFilter, CITATIONS_DELIMITER,
};
pub use configurator::{
    build_external_config_prompt, parse_config_patch_response, propose_settings_patch,
    AiConfigProposal,
};
pub use configurator_actions::apply_config_actions;
pub(crate) use http::append_ai_log;
pub use http::{
    encode_base64, is_anthropic_url, is_apple_intelligence_available, probe_local_servers,
    test_connection,
};
pub use json_repair::parse_timestamp_ms;
pub(crate) use json_repair::{strip_markdown_outer_fence, strip_think_tags_preserving_edges};
pub use templates::{generate_template_markdown, generate_template_markdown_with_memo};

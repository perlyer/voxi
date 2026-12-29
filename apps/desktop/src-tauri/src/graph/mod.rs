mod ask_context;
mod obsidian;
mod query;
mod schema;
#[cfg(test)]
mod tests;

use rusqlite::{params, Connection};

pub use crate::ai_types::{
    AskCallContext, AskMessageRecord, AskScope, AskSessionDetail, AskSessionSummary,
    SearchRecordingHit,
};
#[cfg(test)]
pub use ask_context::gather_ask_context;
pub use ask_context::{
    delete_ask_session, gather_ask_context_for_lang, gather_ask_context_scoped, get_ask_session,
    list_ask_sessions, upsert_ask_session_turn,
};
#[cfg(test)]
pub use obsidian::{collect_obsidian_export_data, export_obsidian_vault};
pub use obsidian::{
    collect_obsidian_export_data_for_lang, write_obsidian_export_data, ObsidianCallExportRow,
    ObsidianExportData, ObsidianExportResult,
};
pub use query::{
    build_memory_context, list_action_items_filtered, list_action_items_for_lang,
    list_related_conversations_for_lang, list_top_entities, search_recordings_fts,
    ActionItemRecord, RelatedRecordingSummary,
};
#[cfg(test)]
pub use query::{list_action_items, list_related_conversations, toggle_action_item};
pub use schema::{
    backfill_from_storage_for_lang, canonicalize_entity_name, ensure_column,
    index_conversation_analysis, index_conversation_transcript, init_graph_schema,
    init_recordings_extra_columns, remove_conversation, sync_action_items_for_conversation,
    sync_memo_fts, sync_screenshots_fts, update_conversation_title,
};

pub(super) fn format_local_date(conn: &Connection, ms: i64) -> String {
    conn.query_row(
        "SELECT strftime('%Y-%m-%d', ?1 / 1000.0, 'unixepoch', 'localtime')",
        params![ms],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .filter(|s| s.len() == 10)
    .unwrap_or_else(|| crate::storage_io::format_date_iso(ms))
}

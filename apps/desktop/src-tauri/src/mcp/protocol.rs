use std::path::Path;

use serde_json::{json, Value};

use super::tools::{
    tool_apply_config_actions, tool_export_notes, tool_get_recording, tool_get_screenshots,
    tool_get_settings, tool_get_timeline, tool_list_action_items, tool_list_projects,
    tool_list_recordings, tool_search,
};

pub(super) fn tool_definitions() -> Value {
    json!([
        {
            "name": "voxi_get_settings",
            "description": "Read current Voxi configuration (templates, project routing rules, AI export folder, speech, screen capture, general flags). API keys and webhook auth headers are redacted.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "voxi_apply_config_actions",
            "description": "Apply structured configuration actions to Voxi settings.json (upsert/delete AI templates, upsert/delete project auto-routing rules with export folders, toggle general/speech/screen/AI options).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "actions": {
                        "type": "array",
                        "description": "List of tagged ConfigAction objects (upsert_template, delete_template, upsert_project_rule, delete_project_rule, set_general, set_speech, set_screen, set_ai).",
                        "items": { "type": "object" }
                    }
                },
                "required": ["actions"]
            }
        },
        {
            "name": "voxi_list_recordings",
            "description": "List recent Voxi call recordings from voxi.db, optionally filtered by title query, project, date range (YYYY-MM-DD), or analysis presence.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional case-insensitive title filter" },
                    "project": { "type": "string", "description": "Optional project id/name filter" },
                    "date_from": { "type": "string", "description": "Optional inclusive start date (YYYY-MM-DD)" },
                    "date_to": { "type": "string", "description": "Optional inclusive end date (YYYY-MM-DD)" },
                    "has_analysis": { "type": "boolean", "description": "Optional filter for recordings with or without AI notes" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                }
            }
        },
        {
            "name": "voxi_search",
            "description": "Full-text FTS5 search across Voxi call transcripts, summaries, user memos, and screenshot OCR text. Returns snippets, dates, sources, and timestamps.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query" },
                    "project": { "type": "string", "description": "Optional project id/name filter" },
                    "date_from": { "type": "string", "description": "Optional inclusive start date (YYYY-MM-DD)" },
                    "date_to": { "type": "string", "description": "Optional inclusive end date (YYYY-MM-DD)" },
                    "include_ocr": { "type": "boolean", "default": true },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                },
                "required": ["query"]
            }
        },
        {
            "name": "voxi_get_timeline",
            "description": "Chronological timeline of calls (oldest to newest) for a project, entity/person, or query across a date range — ideal for tracking requirement/scope evolution and commitments.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string" },
                    "entity": { "type": "string" },
                    "query": { "type": "string" },
                    "date_from": { "type": "string", "description": "Inclusive start date (YYYY-MM-DD)" },
                    "date_to": { "type": "string", "description": "Inclusive end date (YYYY-MM-DD)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 30 }
                }
            }
        },
        {
            "name": "voxi_list_action_items",
            "description": "List extracted action items / commitments across calls with optional owner, done, project, and date range filters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "owner": { "type": "string" },
                    "done": { "type": "boolean" },
                    "project": { "type": "string" },
                    "date_from": { "type": "string" },
                    "date_to": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
                }
            }
        },
        {
            "name": "voxi_list_projects",
            "description": "List configured Voxi project routing rules and top extracted entities (projects, people, companies) with call counts.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "voxi_get_screenshots",
            "description": "List promoted/pinned screenshots for a recording with timestamps, window title, OCR text, and caption. Raw file paths are omitted for redacted screenshots.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "conversation_id": { "type": "string" }
                },
                "required": ["conversation_id"]
            }
        },
        {
            "name": "voxi_get_recording",
            "description": "Read a recording's transcript, user memo, and generated AI notes (Markdown) by conversation_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "conversation_id": { "type": "string" },
                    "include_transcript": { "type": "boolean", "default": true }
                },
                "required": ["conversation_id"]
            }
        },
        {
            "name": "voxi_export_notes",
            "description": "Export a recording's AI notes as Markdown files into target_dir (or automatically into the matched project rule's export_folder / global export_folder).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "conversation_id": { "type": "string" },
                    "target_dir": { "type": "string", "description": "Optional explicit destination directory" }
                },
                "required": ["conversation_id"]
            }
        }
    ])
}

pub(super) fn call_tool(data_root: &Path, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "voxi_get_settings" => tool_get_settings(data_root),
        "voxi_apply_config_actions" => tool_apply_config_actions(data_root, args),
        "voxi_list_recordings" => tool_list_recordings(data_root, args),
        "voxi_search" => tool_search(data_root, args),
        "voxi_get_timeline" => tool_get_timeline(data_root, args),
        "voxi_list_action_items" => tool_list_action_items(data_root, args),
        "voxi_list_projects" => tool_list_projects(data_root),
        "voxi_get_screenshots" => tool_get_screenshots(data_root, args),
        "voxi_get_recording" => tool_get_recording(data_root, args),
        "voxi_export_notes" => tool_export_notes(data_root, args),
        other => Err(format!("Unknown tool: {other}")),
    }
}

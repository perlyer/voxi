use serde::{Deserialize, Serialize};

use crate::ConversationId;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotTrigger {
    Auto,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotStatus {
    Promoted,
    Filmstrip,
    Dismissed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotInterval {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactStyle {
    Pixelate,
    Solid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationItem {
    Arrow {
        id: String,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: String,
        stroke_width: f64,
    },
    Rect {
        id: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: String,
        stroke_width: f64,
    },
    Pen {
        id: String,
        points: Vec<[f64; 2]>,
        color: String,
        stroke_width: f64,
    },
    Highlight {
        id: String,
        points: Vec<[f64; 2]>,
        color: String,
        stroke_width: f64,
    },
    Text {
        id: String,
        x: f64,
        y: f64,
        text: String,
        color: String,
        font_size: f64,
    },
    Redact {
        id: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        style: RedactStyle,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationsV1 {
    #[serde(
        deserialize_with = "crate::deserialize_v1_schema_version",
        serialize_with = "crate::serialize_v1_schema_version"
    )]
    pub schema_version: u32,
    #[serde(default)]
    pub items: Vec<AnnotationItem>,
}

impl Default for AnnotationsV1 {
    fn default() -> Self {
        Self {
            schema_version: 1,
            items: Vec::new(),
        }
    }
}

impl AnnotationsV1 {
    pub fn has_redaction(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, AnnotationItem::Redact { .. }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotEntry {
    pub id: String,
    pub timestamp_ms: u64,
    pub end_timestamp_ms: u64,
    #[serde(default)]
    pub intervals: Vec<ScreenshotInterval>,
    #[serde(
        deserialize_with = "crate::deserialize_portable_relative_path",
        serialize_with = "crate::serialize_portable_relative_path"
    )]
    pub relative_path: String,
    #[serde(
        default,
        deserialize_with = "crate::deserialize_optional_portable_relative_path",
        serialize_with = "crate::serialize_optional_portable_relative_path"
    )]
    pub filmstrip_path: Option<String>,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub app_name: Option<String>,
    #[serde(default)]
    pub window_title: Option<String>,
    pub trigger: ScreenshotTrigger,
    pub status: ScreenshotStatus,
    pub score_bps: u16,
    pub pinned: bool,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub linked_turn_index: Option<u32>,
    #[serde(default)]
    pub annotations: AnnotationsV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotsV1 {
    #[serde(
        deserialize_with = "crate::deserialize_v1_schema_version",
        serialize_with = "crate::serialize_v1_schema_version"
    )]
    pub schema_version: u32,
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub items: Vec<ScreenshotEntry>,
}

impl ScreenshotsV1 {
    pub fn new(conversation_id: ConversationId, items: Vec<ScreenshotEntry>) -> Self {
        Self {
            schema_version: 1,
            conversation_id,
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry() -> ScreenshotEntry {
        ScreenshotEntry {
            id: "s_001000".to_owned(),
            timestamp_ms: 1000,
            end_timestamp_ms: 6000,
            intervals: vec![ScreenshotInterval {
                start_ms: 1000,
                end_ms: 6000,
            }],
            relative_path: "screenshots/s_001000.jpg".to_owned(),
            filmstrip_path: None,
            width: 1920,
            height: 1080,
            app_name: Some("Figma".to_owned()),
            window_title: Some("Design Spec".to_owned()),
            trigger: ScreenshotTrigger::Manual,
            status: ScreenshotStatus::Promoted,
            score_bps: 10_000,
            pinned: true,
            caption: Some("Header layout".to_owned()),
            ocr_text: None,
            linked_turn_index: Some(2),
            annotations: AnnotationsV1 {
                schema_version: 1,
                items: vec![
                    AnnotationItem::Arrow {
                        id: "a1".to_owned(),
                        x1: 0.1,
                        y1: 0.2,
                        x2: 0.5,
                        y2: 0.6,
                        color: "#ff6b00".to_owned(),
                        stroke_width: 0.005,
                    },
                    AnnotationItem::Redact {
                        id: "r1".to_owned(),
                        x: 0.7,
                        y: 0.1,
                        w: 0.2,
                        h: 0.05,
                        style: RedactStyle::Pixelate,
                    },
                ],
            },
        }
    }

    #[test]
    fn screenshots_v1_round_trips_json() {
        let doc = ScreenshotsV1::new(ConversationId::new(), vec![sample_entry()]);
        let json = serde_json::to_string_pretty(&doc).unwrap();
        let parsed: ScreenshotsV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, doc);
        assert!(parsed.items[0].annotations.has_redaction());
    }

    #[test]
    fn screenshots_v1_rejects_wrong_schema_version_and_unknown_fields() {
        let doc = ScreenshotsV1::new(ConversationId::new(), vec![sample_entry()]);
        let mut val: serde_json::Value = serde_json::to_value(&doc).unwrap();
        val["schema_version"] = serde_json::json!(2);
        assert!(serde_json::from_value::<ScreenshotsV1>(val).is_err());

        let mut val2: serde_json::Value = serde_json::to_value(&doc).unwrap();
        val2["extra_field"] = serde_json::json!("bad");
        assert!(serde_json::from_value::<ScreenshotsV1>(val2).is_err());
    }

    #[test]
    fn screenshot_entry_rejects_path_traversal() {
        let mut entry = sample_entry();
        entry.relative_path = "../escape.jpg".to_owned();
        let doc = ScreenshotsV1::new(ConversationId::new(), vec![entry]);
        let val = serde_json::to_value(&doc);
        assert!(val.is_err());

        let raw = serde_json::json!({
            "schema_version": 1,
            "conversation_id": ConversationId::new(),
            "items": [{
                "id": "s1",
                "timestamp_ms": 0,
                "end_timestamp_ms": 1000,
                "intervals": [],
                "relative_path": "../escape.jpg",
                "width": 100,
                "height": 100,
                "trigger": "auto",
                "status": "promoted",
                "score_bps": 5000,
                "pinned": false,
                "annotations": { "schema_version": 1, "items": [] }
            }]
        });
        assert!(serde_json::from_value::<ScreenshotsV1>(raw).is_err());
    }
}

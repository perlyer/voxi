use std::collections::HashSet;

use voxi_domain::{ScreenshotInterval, ScreenshotTrigger, TranscriptTurn};

use crate::{session::SpoolVisualFrame, VadSpeechMarker};

const ALIGN_LOOKBACK_MS: u64 = 1_500;
const ALIGN_LOOKAHEAD_MS: u64 = 2_000;
const MIN_DWELL_MS: u64 = 2_500;
const PROMOTE_THRESHOLD: f64 = 0.45;
const STRONG_DEICTIC_THRESHOLD: f64 = 0.55;
const NMS_SPACING_MS: u64 = 12_000;
pub(super) const OCR_CANDIDATE_CAP: usize = 30;

const STRONG_RU_CUES: &[&str] = &[
    "на экране",
    "смотри сюда",
    "смотрите сюда",
    "смотри на",
    "смотрите на",
    "посмотри на",
    "посмотрите на",
    "видишь экран",
    "видно экран",
    "вот этот слайд",
    "вот эта таблица",
    "вот этот график",
    "вот здесь",
    "вот тут",
    "расшарю",
    "покажу экран",
    "в этой таблице",
    "на этом слайде",
    "на графике",
    "в коде",
    "вот ошибка",
];

const STRONG_EN_CUES: &[&str] = &[
    "on screen",
    "on my screen",
    "on the screen",
    "look here",
    "look at this",
    "look at the",
    "can you see",
    "as you can see",
    "this slide",
    "this chart",
    "this graph",
    "this table",
    "this diagram",
    "this mockup",
    "sharing my screen",
    "right here",
];

const MEDIUM_RU_CUES: &[&str] = &[
    "слайд",
    "таблиц",
    "график",
    "диаграмм",
    "макет",
    "фигм",
    "метрик",
    "архитектур",
    "документ",
    "дашборд",
    "скрин",
    "кнопк",
];

const MEDIUM_EN_CUES: &[&str] = &[
    "slide",
    "chart",
    "spreadsheet",
    "dashboard",
    "figma",
    "architecture",
    "prototype",
    "pull request",
    "diff",
    "diagram",
    "screenshot",
    "mockup",
];

pub fn deictic_cue_score(text: &str) -> f64 {
    let lower = text.to_lowercase();
    let has_strong = STRONG_RU_CUES.iter().any(|c| lower.contains(c))
        || STRONG_EN_CUES.iter().any(|c| lower.contains(c));
    if has_strong {
        return 0.55;
    }
    let has_medium = MEDIUM_RU_CUES.iter().any(|c| lower.contains(c))
        || MEDIUM_EN_CUES.iter().any(|c| lower.contains(c));
    if has_medium {
        return 0.25;
    }
    0.0
}

pub(super) fn app_prior(app_name: Option<&str>, window_title: Option<&str>) -> f64 {
    let combined =
        format!("{} {}", app_name.unwrap_or(""), window_title.unwrap_or("")).to_lowercase();
    if combined.trim().is_empty() {
        return 0.0;
    }
    for high in [
        "figma",
        "keynote",
        "powerpoint",
        "slides",
        "miro",
        "excalidraw",
        "code",
        "xcode",
        "cursor",
        "intellij",
        "rustrover",
        "notion",
        "sheets",
        "excel",
        "browser",
        "chrome",
        "safari",
        "arc",
        "firefox",
    ] {
        if combined.contains(high) {
            return 0.15;
        }
    }
    for low in [
        "finder",
        "desktop",
        "wallpaper",
        "screensaver",
        "loginwindow",
    ] {
        if combined.contains(low) {
            return -0.25;
        }
    }
    0.0
}

pub(super) fn intervals_overlap_turn(
    intervals: &[ScreenshotInterval],
    turn: &TranscriptTurn,
) -> bool {
    let win_start = turn.start_ms.saturating_sub(ALIGN_LOOKBACK_MS);
    let win_end = turn.end_ms.saturating_add(ALIGN_LOOKAHEAD_MS);
    intervals
        .iter()
        .any(|iv| iv.end_ms >= win_start && iv.start_ms <= win_end)
}

pub(super) fn total_dwell_ms(intervals: &[ScreenshotInterval]) -> u64 {
    intervals
        .iter()
        .map(|iv| iv.end_ms.saturating_sub(iv.start_ms).max(1_000))
        .sum()
}

pub(super) fn ocr_lexical_overlap(ocr_text: &str, overlapping_turns: &[&TranscriptTurn]) -> f64 {
    let ocr_tokens: HashSet<String> = ocr_text
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.chars().count() >= 4)
        .collect();
    if ocr_tokens.is_empty() {
        return 0.0;
    }
    let mut hits = 0usize;
    let mut seen = HashSet::new();
    for turn in overlapping_turns {
        for word in turn.text.split(|c: char| !c.is_alphanumeric()) {
            let lower = word.to_lowercase();
            if lower.chars().count() >= 4 && ocr_tokens.contains(&lower) && seen.insert(lower) {
                hits += 1;
            }
        }
    }
    if hits >= 2 {
        0.35
    } else if hits == 1 {
        0.18
    } else {
        0.0
    }
}

pub(super) struct ScoredCandidate {
    pub(super) frame: SpoolVisualFrame,
    pub(super) deictic_score: f64,
    pub(super) base_score: f64,
    pub(super) ocr_text: Option<String>,
    pub(super) final_score: f64,
    pub(super) linked_turn_index: Option<u32>,
    pub(super) dismissed: bool,
}

pub(super) fn score_frames(
    frames: &[SpoolVisualFrame],
    turns: &[TranscriptTurn],
    vad_markers: &[VadSpeechMarker],
) -> Vec<ScoredCandidate> {
    let mut out = Vec::with_capacity(frames.len());
    for frame in frames {
        let mut best_deictic = 0.0_f64;
        let mut best_turn: Option<u32> = None;
        let mut overlapping_turns = 0usize;

        for (t_idx, turn) in turns.iter().enumerate() {
            if intervals_overlap_turn(&frame.intervals, turn) {
                overlapping_turns += 1;
                let d = deictic_cue_score(&turn.text);
                if d > best_deictic || best_turn.is_none() {
                    if d >= best_deictic {
                        best_deictic = d;
                    }
                    best_turn = Some(t_idx as u32);
                }
            }
        }

        let dwell = total_dwell_ms(&frame.intervals);
        let s_dwell = if dwell < MIN_DWELL_MS {
            0.0
        } else {
            ((dwell as f64 / 1000.0).ln_1p() / 4.5).clamp(0.0, 0.20)
        };
        let s_change = (f64::from(frame.dirty_ratio) * 0.25).clamp(0.0, 0.15);

        let vad_hits = vad_markers
            .iter()
            .filter(|m| {
                frame.intervals.iter().any(|iv| {
                    m.timestamp_ms >= iv.start_ms.saturating_sub(1500)
                        && m.timestamp_ms <= iv.end_ms.saturating_add(1500)
                })
            })
            .count();
        let s_speech = if overlapping_turns > 0 || vad_hits > 0 {
            ((overlapping_turns + vad_hits) as f64 * 0.05).clamp(0.05, 0.15)
        } else {
            0.0
        };
        let s_prior = app_prior(frame.app_name.as_deref(), frame.window_title.as_deref());

        let base = if frame.trigger == ScreenshotTrigger::Manual || frame.pinned {
            1.0
        } else {
            (best_deictic + s_dwell + s_change + s_speech + s_prior).clamp(0.0, 1.0)
        };

        out.push(ScoredCandidate {
            frame: frame.clone(),
            deictic_score: best_deictic,
            base_score: base,
            ocr_text: None,
            final_score: base,
            linked_turn_index: best_turn,
            dismissed: false,
        });
    }
    out
}

pub(super) fn select_promoted_indices(
    candidates: &[ScoredCandidate],
    turns: &[TranscriptTurn],
) -> HashSet<usize> {
    let mut selected = HashSet::new();
    let max_ts = candidates
        .iter()
        .map(|c| c.frame.end_timestamp_ms)
        .chain(turns.iter().map(|t| t.end_ms))
        .max()
        .unwrap_or(0);
    let hours = ((max_ts as f64) / 3_600_000.0).ceil().max(1.0);
    let auto_cap = (hours * 25.0).round().max(8.0) as usize;

    // 1. Always promote non-dismissed manual/pinned or annotated frames.
    for (idx, c) in candidates.iter().enumerate() {
        if c.dismissed {
            continue;
        }
        if c.frame.trigger == ScreenshotTrigger::Manual
            || c.frame.pinned
            || !c.frame.annotations.items.is_empty()
        {
            selected.insert(idx);
        }
    }

    // 2. Rank auto non-dismissed candidates by score desc and apply Temporal NMS.
    let mut ranked: Vec<usize> = (0..candidates.len())
        .filter(|i| {
            !selected.contains(i)
                && !candidates[*i].dismissed
                && candidates[*i].final_score >= PROMOTE_THRESHOLD
        })
        .collect();
    ranked.sort_by(|&a, &b| {
        candidates[b]
            .final_score
            .partial_cmp(&candidates[a].final_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut auto_timestamps: Vec<u64> = Vec::new();
    for idx in ranked {
        if auto_timestamps.len() >= auto_cap {
            break;
        }
        let ts = candidates[idx].frame.timestamp_ms;
        let strong = candidates[idx].deictic_score >= STRONG_DEICTIC_THRESHOLD;
        let too_close = !strong
            && auto_timestamps
                .iter()
                .any(|&other| ts.abs_diff(other) < NMS_SPACING_MS);
        if !too_close {
            selected.insert(idx);
            auto_timestamps.push(ts);
        }
    }

    // 3. If no screenshots were promoted yet but active frames exist, promote the highest-scoring
    // frame with dwell >= MIN_DWELL_MS (or highest-scoring overall if none reach MIN_DWELL_MS).
    if selected.is_empty() {
        let best_dwell = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.dismissed && total_dwell_ms(&c.frame.intervals) >= MIN_DWELL_MS)
            .max_by(|(_, a), (_, b)| {
                a.final_score
                    .partial_cmp(&b.final_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        let fallback = best_dwell.or_else(|| {
            candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.dismissed)
                .max_by(|(_, a), (_, b)| {
                    a.final_score
                        .partial_cmp(&b.final_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        if let Some((best_idx, _)) = fallback {
            selected.insert(best_idx);
        }
    }

    selected
}

use voxi_domain::{ConversationId, TrackRole, TranscriptTurn, TranscriptV1};

const HALLUCINATION_PREFIXES: &[&str] = &[
    "продолжение следует",
    "субтитры сделал",
    "субтитры создавал",
    "субтитры делал",
    "редактор субтитров",
    "спасибо за просмотр",
    "подписывайтесь",
    "thank you for watching",
    "thank you so much for watching",
    "thanks for watching",
    "please subscribe",
    "subtitles by",
    "дякую за перегляд",
    "субтитри",
];

const NON_SPEECH_CUES: &[&str] = &[
    "music",
    "applause",
    "laughter",
    "laughing",
    "laughs",
    "sigh",
    "cough",
    "silence",
    "noise",
    "inaudible",
    "blank_audio",
    "blank audio",
    "sound",
    "sfx",
    "crosstalk",
    "музыка",
    "смех",
    "аплодисмент",
    "вздох",
    "кашель",
    "тишина",
    "шум",
    "пауза",
    "звук",
    "неразборчиво",
];

fn is_non_speech_inner(inner: &str, bracket_kind: char) -> bool {
    let lower = inner.trim().to_lowercase();
    if lower.is_empty() {
        return true;
    }
    if NON_SPEECH_CUES.iter().any(|cue| lower.contains(cue)) {
        return true;
    }
    match bracket_kind {
        '[' | '{' | '【' => lower.split_whitespace().count() <= 4,
        '*' => lower.split_whitespace().count() <= 2 && !lower.chars().any(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// Strips non-speech bracketed tags such as `[музыка]`, `(смех)`, `*sigh*`, or musical notes.
pub fn strip_non_speech_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let closing = match ch {
            '[' => Some(']'),
            '(' => Some(')'),
            '{' => Some('}'),
            '（' => Some('）'),
            '【' => Some('】'),
            '*' => Some('*'),
            '♪' | '♫' | '🎶' | '🎵' => {
                out.push(' ');
                continue;
            }
            _ => None,
        };
        if let Some(end) = closing {
            let mut found_closing = false;
            let mut inner = String::new();
            for next in chars.by_ref() {
                if next == end {
                    found_closing = true;
                    break;
                }
                inner.push(next);
            }
            if !found_closing {
                out.push(ch);
                out.push_str(&inner);
            } else if is_non_speech_inner(&inner, ch) {
                out.push(' ');
            } else {
                out.push(ch);
                out.push_str(&inner);
                out.push(end);
            }
        } else {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_hallucination(text: &str) -> bool {
    let cleaned = strip_non_speech_tags(text);
    let trimmed = cleaned
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if trimmed.is_empty() {
        return true;
    }
    if HALLUCINATION_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return true;
    }
    // Catch repetitive ASR loops (e.g., "да да да да да").
    let words: Vec<&str> = trimmed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() >= 6 {
        let mut run = 1usize;
        for pair in words.windows(2) {
            if pair[0] == pair[1] {
                run += 1;
                if run >= 5 {
                    return true;
                }
            } else {
                run = 1;
            }
        }
    }
    false
}

fn normalize_word(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let m = b.len();
    if a.is_empty() {
        return m;
    }
    if m == 0 {
        return a.len();
    }
    let mut dist: Vec<usize> = (0..=m).collect();
    for &ca in a {
        let mut prev = dist[0];
        dist[0] += 1;
        for (j, &cb) in b.iter().enumerate() {
            let tmp = dist[j + 1];
            dist[j + 1] = (dist[j + 1] + 1)
                .min(dist[j] + 1)
                .min(prev + usize::from(ca != cb));
            prev = tmp;
        }
    }
    dist[m]
}

const STANDALONE_FILLERS: &[&str] = &[
    "um", "uh", "uhm", "uhh", "erm", "hmm", "hm", "mhm", "mmm", "эм", "эмм", "ээ", "эээ", "э-э",
    "мм", "ммм", "ааа", "а-а",
];

const PARENTHETICAL_FILLERS: &[&str] = &[
    "типа",
    "как бы",
    "короче",
    "ну типа",
    "в общем",
    "you know",
    "i mean",
    "sort of",
    "kind of",
];

/// Removes common Russian and English hesitation fillers while preserving sentence structure.
pub fn remove_filler_words(text: &str) -> String {
    let mut working = text.to_owned();

    // 1. Remove comma-wrapped parenthetical fillers (e.g., ", типа," -> ",").
    for phrase in PARENTHETICAL_FILLERS {
        let needle_comma = format!(", {phrase},");
        let needle_chars: Vec<char> = needle_comma.chars().collect();
        let orig_chars: Vec<(usize, char)> = working.char_indices().collect();
        if orig_chars.len() < needle_chars.len() {
            continue;
        }
        let mut next = String::with_capacity(working.len());
        let mut ci = 0usize;
        let mut modified = false;
        while ci < orig_chars.len() {
            if ci + needle_chars.len() <= orig_chars.len() {
                let matched = needle_chars.iter().enumerate().all(|(k, &nc)| {
                    let oc = orig_chars[ci + k].1;
                    oc.to_lowercase().next() == Some(nc) && oc.to_lowercase().count() == 1
                });
                if matched {
                    next.push(',');
                    ci += needle_chars.len();
                    modified = true;
                    continue;
                }
            }
            next.push(orig_chars[ci].1);
            ci += 1;
        }
        if modified {
            working = next;
        }
    }

    // 2. Remove standalone hesitation interjections (um, uh, эм, ммм, э-э...).
    let tokens: Vec<&str> = working.split_whitespace().collect();
    let mut kept: Vec<String> = Vec::with_capacity(tokens.len());
    let mut capitalize_next = false;
    let mut pending_prefix = String::new();

    for token in tokens {
        let leading_punct: String = token
            .chars()
            .take_while(|c| !c.is_alphanumeric() && *c != '-')
            .collect();
        let trailing_punct: String = token
            .chars()
            .rev()
            .take_while(|c| !c.is_alphanumeric() && *c != '-')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let core_start = leading_punct.len();
        let core_end = token.len().saturating_sub(trailing_punct.len());
        let core = if core_start < core_end {
            &token[core_start..core_end]
        } else {
            ""
        };
        let core_lower = core.to_lowercase();

        if !core_lower.is_empty() && STANDALONE_FILLERS.contains(&core_lower.as_str()) {
            let starts_upper = core.chars().next().is_some_and(char::is_uppercase);
            if starts_upper && kept.is_empty() {
                capitalize_next = true;
            }
            // Keep opening brackets/quotes (e.g. "(эм, давай)" -> "(давай)").
            for ch in leading_punct.chars() {
                if matches!(ch, '(' | '[' | '{' | '"' | '«' | '“') {
                    pending_prefix.push(ch);
                }
            }
            if trailing_punct.contains('.')
                || trailing_punct.contains('!')
                || trailing_punct.contains('?')
            {
                if let Some(prev) = kept.last_mut() {
                    if !prev.ends_with(['.', '!', '?', ',']) {
                        prev.push_str(&trailing_punct);
                    }
                }
                capitalize_next = true;
            } else {
                // Keep closing brackets/quotes attached to previous word if any.
                for ch in trailing_punct.chars() {
                    if matches!(ch, ')' | ']' | '}' | '"' | '»' | '”') {
                        if let Some(prev) = kept.last_mut() {
                            prev.push(ch);
                        }
                    }
                }
            }
            continue;
        }

        let mut cleaned = if !pending_prefix.is_empty() {
            let mut combined = std::mem::take(&mut pending_prefix);
            combined.push_str(token);
            combined
        } else {
            token.to_owned()
        };
        if capitalize_next {
            let mut chars = cleaned.chars();
            if let Some(first) = chars.next() {
                let mut rebuilt = String::new();
                for u in first.to_uppercase() {
                    rebuilt.push(u);
                }
                rebuilt.push_str(chars.as_str());
                cleaned = rebuilt;
            }
            capitalize_next = false;
        }
        kept.push(cleaned);
    }

    let joined = kept.join(" ");
    // Clean up orphaned leading commas or double punctuation left after removals.
    let trimmed = joined.trim_start_matches([',', ' ']).trim();
    let mut final_out = String::with_capacity(trimmed.len());
    let mut prev_space = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                final_out.push(' ');
                prev_space = true;
            }
        } else {
            if ch == ',' && final_out.ends_with(' ') {
                final_out.pop();
            }
            if ch == ',' && final_out.ends_with(',') {
                continue;
            }
            final_out.push(ch);
            prev_space = false;
        }
    }
    final_out.trim().to_owned()
}

/// Post-processes recognized words against a custom vocabulary using exact, n-gram, or bounded Levenshtein matching.
pub fn apply_vocabulary(text: &str, vocab: &[String]) -> String {
    struct Entry<'a> {
        canonical: &'a str,
        key: Vec<char>,
    }

    let entries: Vec<Entry<'_>> = vocab
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .filter_map(|canonical| {
            let key: Vec<char> = normalize_word(canonical).chars().collect();
            (key.len() >= 2).then_some(Entry { canonical, key })
        })
        .collect();

    if entries.is_empty() {
        return text.to_owned();
    }

    let match_entry = |norm: &[char]| -> Option<&str> {
        if norm.len() < 2 {
            return None;
        }
        // Pass 1: always prefer an exact match across the entire vocabulary.
        for entry in &entries {
            if norm == entry.key.as_slice() {
                return Some(entry.canonical);
            }
        }
        // Pass 2: pick the closest fuzzy match only for words >= 5 chars,
        // requiring matching first char for shorter words (5..=6) to avoid corrupting
        // common words like "must" -> "Rust" or "сбор" -> "Сбер".
        let mut best: Option<(usize, &str)> = None;
        for entry in &entries {
            let len = entry.key.len();
            let max_dist = if len >= 10 {
                len / 5
            } else if len >= 5 {
                1
            } else {
                0
            };
            if max_dist == 0 {
                continue;
            }
            if len <= 6 && norm.first() != entry.key.first() {
                continue;
            }
            if norm.len().abs_diff(len) > max_dist.min(2) {
                continue;
            }
            let dist = levenshtein(norm, &entry.key);
            if dist <= max_dist
                && match best {
                    None => true,
                    Some((best_d, _)) => dist < best_d,
                }
            {
                best = Some((dist, entry.canonical));
            }
        }
        best.map(|(_, canonical)| canonical)
    };

    // Split into alternating word / separator spans so we can test 2-word and 3-word n-grams
    // (e.g., "Charge B" -> "ChargeBee") as well as single words.
    #[derive(Clone)]
    struct Token {
        text: String,
        is_word: bool,
    }
    let mut tokens: Vec<Token> = Vec::new();
    for ch in text.chars() {
        let is_word = ch.is_alphanumeric();
        if let Some(last) = tokens.last_mut() {
            if last.is_word == is_word {
                last.text.push(ch);
                continue;
            }
        }
        tokens.push(Token {
            text: ch.to_string(),
            is_word,
        });
    }

    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < tokens.len() {
        if !tokens[i].is_word {
            out.push_str(&tokens[i].text);
            i += 1;
            continue;
        }

        // Try 2-word and 3-word concatenated n-grams, preferring exact/closest and shorter spans
        // so trailing prepositions ("Charge B to") are never swallowed.
        let first_norm: Vec<char> = normalize_word(&tokens[i].text).chars().collect();
        let mut matched_ngram = false;
        if first_norm.len() >= 2 && match_entry(&first_norm).is_none() {
            let mut best: Option<(usize, usize, &str)> = None; // (dist, token_span, canonical)
            for word_span in [2usize, 3usize] {
                let token_span = word_span * 2 - 1;
                if i + token_span <= tokens.len() {
                    let valid_seps = (0..word_span - 1).all(|k| {
                        let sep = &tokens[i + k * 2 + 1];
                        !sep.is_word
                            && sep
                                .text
                                .chars()
                                .all(|c| c.is_whitespace() || c == '-' || c == '\'')
                    });
                    if valid_seps {
                        let mut combined = String::new();
                        let mut any_sub_matches = false;
                        for k in 0..word_span {
                            let part = normalize_word(&tokens[i + k * 2].text);
                            let part_chars: Vec<char> = part.chars().collect();
                            if k > 0 && match_entry(&part_chars).is_some() {
                                any_sub_matches = true;
                                break;
                            }
                            combined.push_str(&part);
                        }
                        if any_sub_matches {
                            continue;
                        }
                        let norm: Vec<char> = combined.chars().collect();
                        if norm.len() >= 5 {
                            for entry in &entries {
                                if entry.key.first() != first_norm.first() {
                                    continue;
                                }
                                let max_dist = if word_span == 2 {
                                    (entry.key.len() / 4).min(2)
                                } else {
                                    1
                                };
                                let dist = if norm == entry.key {
                                    0
                                } else if entry.key.len() >= 6
                                    && norm.len().abs_diff(entry.key.len()) <= max_dist
                                {
                                    let d = levenshtein(&norm, &entry.key);
                                    if d <= max_dist {
                                        d
                                    } else {
                                        usize::MAX
                                    }
                                } else {
                                    usize::MAX
                                };
                                if dist < usize::MAX {
                                    let better = match best {
                                        None => true,
                                        Some((best_dist, best_span, _)) => {
                                            dist < best_dist
                                                || (dist == best_dist && token_span < best_span)
                                        }
                                    };
                                    if better {
                                        best = Some((dist, token_span, entry.canonical));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((_, token_span, canon)) = best {
                out.push_str(canon);
                i += token_span;
                matched_ngram = true;
            }
        }
        if matched_ngram {
            continue;
        }

        if let Some(canon) = match_entry(&first_norm) {
            out.push_str(canon);
        } else {
            out.push_str(&tokens[i].text);
        }
        i += 1;
    }
    out
}

pub fn clean_segment_text(raw: &str, vocab: &[String]) -> Option<String> {
    clean_segment_text_with_options(raw, vocab, false)
}

pub fn clean_segment_text_with_options(
    raw: &str,
    vocab: &[String],
    remove_fillers: bool,
) -> Option<String> {
    let stripped = strip_non_speech_tags(raw);
    if is_hallucination(&stripped) {
        return None;
    }
    let defillered = if remove_fillers {
        remove_filler_words(&stripped)
    } else {
        stripped
    };
    let adjusted = apply_vocabulary(&defillered, vocab);
    let final_text = adjusted.trim().to_owned();
    (!final_text.is_empty()).then_some(final_text)
}

/// Chronologically orders turns and merges consecutive same-track turns within 1.5s.
pub fn assemble_dialogue(mut turns: Vec<TranscriptTurn>) -> Vec<TranscriptTurn> {
    turns.sort_by_key(|turn| (turn.start_ms, turn.end_ms));
    let mut merged: Vec<TranscriptTurn> = Vec::with_capacity(turns.len());
    for turn in turns {
        if turn.text.trim().is_empty() {
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            if prev.track == turn.track
                && prev.speaker == turn.speaker
                && turn.start_ms.saturating_sub(prev.end_ms) <= 1_500
            {
                prev.end_ms = prev.end_ms.max(turn.end_ms);
                if !prev.text.ends_with(' ') {
                    prev.text.push(' ');
                }
                prev.text.push_str(turn.text.trim());
                continue;
            }
        }
        merged.push(turn);
    }
    merged
}

pub fn default_speaker_label(track: TrackRole) -> &'static str {
    match track {
        TrackRole::Microphone => "You",
        TrackRole::System => "Other",
    }
}

pub fn format_timestamp_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn render_markdown(title: &str, turns: &[TranscriptTurn]) -> String {
    let mut out = format!("# {title}\n\n");
    for turn in turns {
        out.push_str(&format!(
            "**[{}] {}:** {}\n\n",
            format_timestamp_mm_ss(turn.start_ms),
            turn.speaker,
            turn.text
        ));
    }
    out
}

pub fn render_json(
    conversation_id: ConversationId,
    turns: &[TranscriptTurn],
) -> Result<String, serde_json::Error> {
    let doc = TranscriptV1::new(conversation_id, turns.to_vec());
    serde_json::to_string_pretty(&doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_tags_and_hallucinations() {
        assert_eq!(
            strip_non_speech_tags("[музыка] Привет (смех) мир ♪♪"),
            "Привет мир"
        );
        assert_eq!(
            strip_non_speech_tags("Цена 500 (без НДС) и 2 * 3 = 6 * 4"),
            "Цена 500 (без НДС) и 2 * 3 = 6 * 4"
        );
        assert!(is_hallucination("[BLANK_AUDIO]"));
        assert!(is_hallucination("Субтитры сделал DimaTorzok"));
        assert!(is_hallucination("Thank you for watching!"));
        assert!(is_hallucination("да да да да да да"));
        assert!(!is_hallucination("Привет, как дела?"));
    }

    #[test]
    fn vocabulary_corrects_casing_and_close_misspellings() {
        let vocab = vec![
            "Kubernetes".to_owned(),
            "PostgreSQL".to_owned(),
            "Tauri".to_owned(),
            "Beta".to_owned(),
            "Meta".to_owned(),
            "Rust".to_owned(),
        ];
        assert_eq!(
            apply_vocabulary("Мы деплоим в kubernetis и postgreSql на tauri.", &vocab),
            "Мы деплоим в Kubernetes и PostgreSQL на Tauri."
        );
        // Exact match must never be shadowed by an earlier fuzzy entry,
        // and short common words must not be corrupted into short vocab entries.
        assert_eq!(
            apply_vocabulary("Meta must use Rust, not room.", &vocab),
            "Meta must use Rust, not room."
        );
        let ngram_vocab = vec!["ChargeBee".to_owned(), "TypeScript".to_owned()];
        assert_eq!(
            apply_vocabulary("We migrated Charge B to type script.", &ngram_vocab),
            "We migrated ChargeBee to TypeScript."
        );
    }

    #[test]
    fn removes_russian_and_english_filler_words() {
        assert_eq!(
            remove_filler_words("Эм, привет, типа, давай начнём э-э встречу."),
            "Привет, давай начнём встречу."
        );
        assert_eq!(
            remove_filler_words("Um, I think, you know, we should ship uh today."),
            "I think, we should ship today."
        );
        assert_eq!(
            remove_filler_words("(эм, давай) 10 mm угу"),
            "(давай) 10 mm угу"
        );
    }

    #[test]
    fn merges_adjacent_same_speaker_turns_and_keeps_chronology() {
        let turns = vec![
            TranscriptTurn {
                start_ms: 2_000,
                end_ms: 3_000,
                speaker: "Other".to_owned(),
                track: TrackRole::System,
                text: "Yes".to_owned(),
            },
            TranscriptTurn {
                start_ms: 0,
                end_ms: 900,
                speaker: "You".to_owned(),
                track: TrackRole::Microphone,
                text: "Hello,".to_owned(),
            },
            TranscriptTurn {
                start_ms: 1_100,
                end_ms: 1_800,
                speaker: "You".to_owned(),
                track: TrackRole::Microphone,
                text: "can you hear me?".to_owned(),
            },
        ];
        let assembled = assemble_dialogue(turns);
        assert_eq!(assembled.len(), 2);
        assert_eq!(assembled[0].text, "Hello, can you hear me?");
        assert_eq!(assembled[1].speaker, "Other");
    }
}

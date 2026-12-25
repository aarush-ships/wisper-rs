//! Pure-Rust audio silence trimmer (energy VAD), Unicode-safe Dictionary/Snippet engine,
//! and Sayso-inspired Zero-Lost-Text dictation history ring buffer.

use crate::config::SnippetEntry;
use chrono::Local;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub id: u64,
    pub timestamp: String,
    pub raw_text: String,
    pub final_text: String,
    pub engine_label: String,
    pub paste_succeeded: bool,
    pub status_note: Option<String>,
}

#[derive(Debug, Default)]
pub struct DictationHistory {
    entries: VecDeque<HistoryItem>,
    max_items: usize,
    next_id: u64,
}

impl DictationHistory {
    pub fn new(max_items: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(max_items),
            max_items: max_items.max(1),
            next_id: 1,
        }
    }

    pub fn push(&mut self, mut item: HistoryItem) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        item.id = id;
        if self.entries.len() >= self.max_items {
            self.entries.pop_back();
        }
        self.entries.push_front(item);
        id
    }

    pub fn get(&self, id: u64) -> Option<&HistoryItem> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn update_paste_result(&mut self, id: u64, succeeded: bool, note: Option<String>) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|item| item.id == id) {
            entry.paste_succeeded = succeeded;
            entry.status_note = note;
            return true;
        }
        false
    }

    pub fn iter(&self) -> impl Iterator<Item = &HistoryItem> {
        self.entries.iter()
    }
}

/// Pure-Rust RMS energy Voice Activity Detection trimmer.
/// Strips leading and trailing silence so Whisper never hallucinates on silent buffers.
pub fn trim_silence(samples: &[f32], sample_rate: usize, rms_threshold: f32) -> &[f32] {
    let frame_len = (sample_rate / 50).max(1); // 20 ms frames
    if samples.len() < frame_len {
        return samples;
    }

    let mut first_active = None;
    let mut last_active = 0usize;

    for (idx, chunk) in samples.chunks(frame_len).enumerate() {
        let sum_sq: f32 = chunk.iter().map(|s| s * s).sum();
        let rms = (sum_sq / chunk.len() as f32).sqrt();
        if rms >= rms_threshold {
            if first_active.is_none() {
                first_active = Some(idx * frame_len);
            }
            last_active = ((idx + 1) * frame_len).min(samples.len());
        }
    }

    match first_active {
        Some(start) => {
            let pad = frame_len * 3; // 60 ms speech padding
            let s = start.saturating_sub(pad);
            let e = (last_active + pad).min(samples.len());
            &samples[s..e]
        }
        None => &[],
    }
}

/// Applies case-insensitive custom dictionary replacements only.
pub fn apply_dictionary(input: &str, dictionary: &BTreeMap<String, String>) -> String {
    let mut out = input.trim().to_string();
    for (needle, replacement) in dictionary {
        if needle.is_empty() {
            continue;
        }
        out = replace_case_insensitive(&out, needle, replacement);
    }
    out
}

/// Returns true if any matching snippet expansion references `{{clipboard}}`.
pub fn needs_clipboard_for_snippets(text: &str, snippets: &[SnippetEntry]) -> bool {
    snippets.iter().any(|s| {
        !s.trigger.is_empty() && text.contains(&s.trigger) && s.expansion.contains("{{clipboard}}")
    })
}

/// Expands OpenWhispr dynamic snippets (`{{date}}`, `{{time}}`, `{{weekday}}`, `{{clipboard}}`).
pub fn expand_snippets(input: &str, snippets: &[SnippetEntry], clipboard_text: &str) -> String {
    let mut out = input.to_string();
    let now = Local::now();
    for snippet in snippets {
        if snippet.trigger.is_empty() || !out.contains(&snippet.trigger) {
            continue;
        }
        let expanded = snippet
            .expansion
            .replace("{{date}}", &now.format("%Y-%m-%d").to_string())
            .replace("{{time}}", &now.format("%H:%M").to_string())
            .replace("{{weekday}}", &now.format("%A").to_string())
            .replace("{{clipboard}}", clipboard_text);
        out = out.replace(&snippet.trigger, &expanded);
    }
    out
}

/// Applies case-insensitive custom dictionary replacements and OpenWhispr dynamic snippets.
#[cfg(test)]
pub fn apply_text_transforms(
    input: &str,
    dictionary: &BTreeMap<String, String>,
    snippets: &[SnippetEntry],
    clipboard_text: &str,
) -> String {
    let after_dict = apply_dictionary(input, dictionary);
    expand_snippets(&after_dict, snippets, clipboard_text)
}

/// Matches `needle` case-insensitively across Unicode boundaries without slicing
/// original UTF-8 text using lowercase byte offsets.
fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let needle_chars: Vec<char> = needle.chars().flat_map(|c| c.to_lowercase()).collect();
    if needle_chars.is_empty() {
        return haystack.to_string();
    }

    let mut folded = Vec::with_capacity(haystack.len());
    for (orig_start, ch) in haystack.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            folded.push((lower, orig_start, orig_end));
        }
    }

    let mut result = String::with_capacity(haystack.len());
    let mut byte_cursor = 0usize;
    let mut idx = 0usize;
    let nlen = needle_chars.len();

    while idx + nlen <= folded.len() {
        let match_start = folded[idx].1;
        if match_start < byte_cursor {
            idx += 1;
            continue;
        }
        let matched = folded[idx..idx + nlen]
            .iter()
            .zip(needle_chars.iter())
            .all(|((ch, _, _), target)| ch == target);
        if matched {
            let match_end = folded[idx + nlen - 1].2;
            result.push_str(&haystack[byte_cursor..match_start]);
            result.push_str(replacement);
            byte_cursor = match_end;
            idx += nlen;
        } else {
            idx += 1;
        }
    }
    result.push_str(&haystack[byte_cursor..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vad_trims_leading_and_trailing_silence() {
        let mut buf = vec![0.0_f32; 3200]; // 200 ms silence at 16 kHz
        buf.extend(vec![0.25_f32; 1600]); // 100 ms speech
        buf.extend(vec![0.0_f32; 3200]); // 200 ms silence
        let trimmed = trim_silence(&buf, 16_000, 0.02);
        assert!(trimmed.len() >= 1600 && trimmed.len() < buf.len());
    }

    #[test]
    fn vad_returns_empty_for_pure_silence() {
        let buf = vec![0.001_f32; 6400];
        assert!(trim_silence(&buf, 16_000, 0.015).is_empty());
    }

    #[test]
    fn transforms_apply_dictionary_and_snippets() {
        let mut dict = BTreeMap::new();
        dict.insert("git hub".to_string(), "GitHub".to_string());
        let snippets = vec![SnippetEntry {
            trigger: "/clip".to_string(),
            expansion: "Clip: {{clipboard}}".to_string(),
        }];
        let out = apply_text_transforms("Push to git hub /clip", &dict, &snippets, "v1.0");
        assert_eq!(out, "Push to GitHub Clip: v1.0");
    }

    #[test]
    fn unicode_case_folding_never_panics_and_replaces_accurately() {
        let mut dict = BTreeMap::new();
        dict.insert("open whisper".to_string(), "OpenWhispr".to_string());
        let input = "İstanbul café — OPEN WHISPER & open whisper!";
        let out = apply_text_transforms(input, &dict, &[], "");
        assert_eq!(out, "İstanbul café — OpenWhispr & OpenWhispr!");

        let mut sharp_s = BTreeMap::new();
        sharp_s.insert("s".to_string(), "S".to_string());
        // Unicode `to_lowercase()` keeps `ß` as `ß` (only `to_uppercase()` expands it to `SS`).
        assert_eq!(apply_text_transforms("straße", &sharp_s, &[], ""), "Straße");
        assert_eq!(apply_text_transforms("Straße", &sharp_s, &[], ""), "Straße");
        let mut after_sharp_s = BTreeMap::new();
        after_sharp_s.insert("e".to_string(), "E".to_string());
        assert_eq!(
            apply_text_transforms("Straße", &after_sharp_s, &[], ""),
            "StraßE"
        );
    }

    #[test]
    fn history_preserves_raw_and_final_text_across_retry() {
        let mut hist = DictationHistory::new(2);
        let id1 = hist.push(HistoryItem {
            id: 0,
            timestamp: "12:00:00".to_string(),
            raw_text: "raw one".to_string(),
            final_text: "Final one".to_string(),
            engine_label: "tiny".to_string(),
            paste_succeeded: false,
            status_note: Some("Clipboard occupied".to_string()),
        });
        assert!(hist.update_paste_result(id1, true, None));
        let item = hist.get(id1).expect("entry must persist");
        assert_eq!(item.raw_text, "raw one");
        assert_eq!(item.final_text, "Final one");
        assert!(item.paste_succeeded);
        assert!(item.status_note.is_none());
    }
}

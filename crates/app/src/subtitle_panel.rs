//! Subtitle / caption timeline sidebar (SRT/VTT).

use std::ops::Range;

use photonix_core::{Buffer, Edit, EditText, Transaction, TransactionKind};
use photonix_syntax::{format_srt_timestamp, parse_srt_timeline, TimelineEntry};

#[derive(Debug, Clone)]
pub struct SubtitleRow {
    pub entry: TimelineEntry,
    pub block_index: usize,
}

#[derive(Default)]
pub struct SubtitlePanel {
    pub rows: Vec<SubtitleRow>,
    pub selected: Option<usize>,
    streaming_buffer: String,
}

impl SubtitlePanel {
    pub fn reset_buffer(&mut self) {
        self.streaming_buffer.clear();
        self.rows.clear();
        self.selected = None;
    }

    pub fn append_from_buffer(&mut self, chunk: &str, language: photonix_core::LanguageHint) {
        self.streaming_buffer.push_str(chunk);
        let text = self.streaming_buffer.clone();
        self.refresh_from_buffer(&text, language);
    }

    pub fn refresh_from_buffer(&mut self, text: &str, language: photonix_core::LanguageHint) {
        if !matches!(language, photonix_core::LanguageHint::Srt) {
            self.rows.clear();
            self.selected = None;
            return;
        }
        let entries = parse_srt_timeline(text);
        let blocks: Vec<_> = text.split("\n\n").collect();
        self.rows = entries
            .into_iter()
            .enumerate()
            .map(|(i, entry)| SubtitleRow {
                entry,
                block_index: i.min(blocks.len().saturating_sub(1)),
            })
            .collect();
        if self.selected.is_some_and(|i| i >= self.rows.len()) {
            self.selected = None;
        }
    }

    pub fn select_index(&mut self, index: usize) -> Option<usize> {
        self.rows.get(index).map(|row| {
            self.selected = Some(index);
            row.block_index
        })
    }

    /// Merge selected entry with the next — block-level edit (no full-document diff).
    pub fn merge_selected_transaction(
        buffer: &Buffer,
        panel: &SubtitlePanel,
    ) -> Option<Transaction> {
        let idx = panel.selected?;
        if idx + 1 >= panel.rows.len() {
            return None;
        }
        let a = &panel.rows[idx];
        let b = &panel.rows[idx + 1];
        let para = paragraph_char_ranges(buffer);
        if a.block_index >= para.len() || b.block_index >= para.len() {
            return None;
        }
        let start = para[a.block_index].start;
        let end = para
            .get(b.block_index + 1)
            .map(|r| r.start)
            .unwrap_or(buffer.len());
        let merged_text = format!("{}\n{}", a.entry.text.trim(), b.entry.text.trim());
        let new_block = format!(
            "{}\n{} --> {}\n{}",
            a.entry.index,
            format_srt_timestamp(a.entry.start_ms),
            format_srt_timestamp(b.entry.end_ms),
            merged_text
        );
        Some(Transaction {
            kind: TransactionKind::User,
            label: Some("subtitle".into()),
            edits: vec![Edit {
                range: start..end,
                new_text: EditText::from_text(&new_block),
            }],
        })
    }

    /// Split selected entry — block-level edit.
    pub fn split_selected_transaction(
        buffer: &Buffer,
        panel: &SubtitlePanel,
    ) -> Option<Transaction> {
        let idx = panel.selected?;
        let row = panel.rows.get(idx)?;
        let entry = &row.entry;
        let (first, second) = split_subtitle_text(&entry.text);
        if second.trim().is_empty() {
            return None;
        }
        let para = paragraph_char_ranges(buffer);
        if row.block_index >= para.len() {
            return None;
        }
        let block_range = para[row.block_index].clone();
        let mid_ms = entry.start_ms + (entry.end_ms.saturating_sub(entry.start_ms) / 2);
        let first_block = format!(
            "{}\n{} --> {}\n{first}",
            entry.index,
            format_srt_timestamp(entry.start_ms),
            format_srt_timestamp(mid_ms),
        );
        let second_block = format!(
            "{}\n{} --> {}\n{second}",
            entry.index + 1,
            format_srt_timestamp(mid_ms.saturating_add(1)),
            format_srt_timestamp(entry.end_ms),
        );
        let new_block = format!("{first_block}\n\n{second_block}");
        Some(Transaction {
            kind: TransactionKind::User,
            label: Some("subtitle".into()),
            edits: vec![Edit {
                range: block_range,
                new_text: EditText::from_text(&new_block),
            }],
        })
    }

    /// Shift selected entry timestamps — single-line edit.
    pub fn shift_selected_time_transaction(
        buffer: &Buffer,
        panel: &SubtitlePanel,
        delta_ms: i64,
    ) -> Option<Transaction> {
        let idx = panel.selected?;
        let row = panel.rows.get(idx)?;
        let entry = &row.entry;
        let para = paragraph_char_ranges(buffer);
        if row.block_index >= para.len() {
            return None;
        }
        let block_start_line = buffer.offset_to_line_col(para[row.block_index].start).0;
        if block_start_line + 1 >= buffer.line_count() {
            return None;
        }
        let ts_line = block_start_line + 1;
        let start = buffer.line_start_char(ts_line);
        let end = start + buffer.line_len_chars(ts_line);
        let start_ms = (entry.start_ms as i64 + delta_ms).max(0) as u64;
        let end_ms =
            ((entry.end_ms as i64 + delta_ms).max(start_ms.saturating_add(1) as i64)) as u64;
        let new_ts = format!(
            "{} --> {}",
            format_srt_timestamp(start_ms),
            format_srt_timestamp(end_ms)
        );
        Some(Transaction {
            kind: TransactionKind::User,
            label: Some("subtitle".into()),
            edits: vec![Edit {
                range: start..end,
                new_text: EditText::from_text(&new_ts),
            }],
        })
    }
}

/// SRT paragraph ranges (blank-line separated blocks) without materializing the whole buffer.
pub fn paragraph_char_ranges(buffer: &Buffer) -> Vec<Range<usize>> {
    let line_count = buffer.line_count();
    let mut ranges = Vec::new();
    let mut para_start_line = 0;
    for line in 0..line_count {
        if buffer.line_cow(line).trim().is_empty() {
            if line > para_start_line {
                let start = buffer.line_start_char(para_start_line);
                let end_line = line.saturating_sub(1);
                let end = buffer.line_start_char(end_line) + buffer.line_len_chars(end_line);
                if end > start {
                    ranges.push(start..end);
                }
            }
            para_start_line = line + 1;
        }
    }
    if para_start_line < line_count {
        let start = buffer.line_start_char(para_start_line);
        let end_line = line_count - 1;
        let end = buffer.line_start_char(end_line) + buffer.line_len_chars(end_line);
        if end > start {
            ranges.push(start..end);
        }
    }
    ranges
}

fn split_subtitle_text(text: &str) -> (String, String) {
    if let Some(pos) = text.find('\n') {
        let (a, b) = text.split_at(pos);
        return (a.trim_end().to_string(), b.trim_start().to_string());
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 2 {
        return (text.to_string(), String::new());
    }
    let mid = chars.len() / 2;
    (chars[..mid].iter().collect(), chars[mid..].iter().collect())
}

#[cfg(test)]
mod tests {
    use photonix_core::Buffer;

    use super::*;

    #[test]
    fn merge_selected_transaction_edits_blocks() {
        let srt = "1\n00:00:01,000 --> 00:00:04,000\nLine one\n\n2\n00:00:05,000 --> 00:00:08,000\nLine two\n\n";
        let buf = Buffer::from_text(srt);
        let mut panel = SubtitlePanel::default();
        panel.refresh_from_buffer(srt, photonix_core::LanguageHint::Srt);
        panel.selected = Some(0);
        let tx = SubtitlePanel::merge_selected_transaction(&buf, &panel).expect("tx");
        assert_eq!(tx.edits.len(), 1);
        let mut edited = buf;
        edited.apply(tx).expect("apply");
        let body = edited.materialize_text();
        assert!(body.contains("Line one"));
        assert!(body.contains("Line two"));
        assert!(edited.can_undo());
    }

    #[test]
    fn splits_subtitle_text_at_newline() {
        let (a, b) = split_subtitle_text("Hello\nWorld");
        assert_eq!(a, "Hello");
        assert_eq!(b, "World");
    }

    #[test]
    fn split_selected_divides_block() {
        let srt = "1\n00:00:01,000 --> 00:00:04,000\nLine one\nLine two\n\n";
        let buf = Buffer::from_text(srt);
        let mut panel = SubtitlePanel::default();
        panel.refresh_from_buffer(srt, photonix_core::LanguageHint::Srt);
        panel.selected = Some(0);
        let tx = SubtitlePanel::split_selected_transaction(&buf, &panel).expect("split tx");
        let mut edited = buf;
        edited.apply(tx).expect("apply");
        let body = edited.materialize_text();
        assert!(body.contains("Line one"));
        assert!(body.contains("Line two"));
        assert_eq!(panel.rows.len(), 1);
        panel.refresh_from_buffer(&body, photonix_core::LanguageHint::Srt);
        assert_eq!(panel.rows.len(), 2);
    }
}

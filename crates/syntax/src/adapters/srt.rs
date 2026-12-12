//! SRT / WebVTT subtitle parsing to timeline entries.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry {
    pub index: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Parse SRT or WebVTT content into timeline entries.
pub fn parse_srt_timeline(content: &str) -> Vec<TimelineEntry> {
    let trimmed = content.trim_start();
    if trimmed.starts_with("WEBVTT") {
        parse_vtt(content)
    } else {
        parse_srt(content)
    }
}

fn parse_srt(content: &str) -> Vec<TimelineEntry> {
    let mut entries = Vec::new();
    let blocks: Vec<&str> = content.split("\n\n").collect();
    for block in blocks {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.len() < 2 {
            continue;
        }
        let (index_line, time_line) = if lines[0].contains("-->") {
            (None, lines[0])
        } else if lines.len() >= 3 && lines[1].contains("-->") {
            (Some(lines[0]), lines[1])
        } else {
            continue;
        };
        let Some((start_ms, end_ms)) = parse_time_range(time_line) else {
            continue;
        };
        let text_start = if index_line.is_some() { 2 } else { 1 };
        let text = lines[text_start..].join("\n");
        let index = index_line
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(entries.len() as u32 + 1);
        entries.push(TimelineEntry {
            index,
            start_ms,
            end_ms,
            text,
        });
    }
    entries
}

fn parse_vtt(content: &str) -> Vec<TimelineEntry> {
    let mut entries = Vec::new();
    let mut index = 0u32;
    for block in content.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).collect();
        let time_idx = lines.iter().position(|l| l.contains("-->"));
        let Some(ti) = time_idx else {
            continue;
        };
        let Some((start_ms, end_ms)) = parse_time_range(lines[ti]) else {
            continue;
        };
        let text: Vec<&str> = lines[ti + 1..]
            .iter()
            .copied()
            .filter(|l| !l.is_empty() && !l.starts_with("NOTE"))
            .collect();
        if text.is_empty() {
            continue;
        }
        index += 1;
        entries.push(TimelineEntry {
            index,
            start_ms,
            end_ms,
            text: text.join("\n"),
        });
    }
    entries
}

fn parse_time_range(line: &str) -> Option<(u64, u64)> {
    let (start, end) = line.split_once("-->")?;
    let start_ms = parse_timestamp(start.trim())?;
    let end_ms = parse_timestamp(end.split_whitespace().next()?)?;
    Some((start_ms, end_ms))
}

fn parse_timestamp(raw: &str) -> Option<u64> {
    let raw = raw.trim().replace(',', ".");
    let parts: Vec<&str> = raw.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [m, s] => (0u64, parse_component(m)?, parse_seconds(s)?),
        [h, m, s] => (parse_component(h)?, parse_component(m)?, parse_seconds(s)?),
        _ => return None,
    };
    Some(h * 3_600_000 + m * 60_000 + s)
}

fn parse_component(part: &str) -> Option<u64> {
    part.parse::<u64>().ok()
}

fn parse_seconds(part: &str) -> Option<u64> {
    let secs: f64 = part.parse().ok()?;
    Some(Duration::from_secs_f64(secs).as_millis() as u64)
}

/// Format milliseconds as SRT timestamp `HH:MM:SS,mmm`.
pub fn format_srt_timestamp(ms: u64) -> String {
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s_total = ms % 60_000;
    let s = s_total / 1000;
    let milli = s_total % 1000;
    format!("{h:02}:{m:02}:{s:02},{milli:03}")
}

/// Format milliseconds as WebVTT timestamp `HH:MM:SS.mmm`.
pub fn format_vtt_timestamp(ms: u64) -> String {
    format_srt_timestamp(ms).replace(',', ".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_block() {
        let srt = "1\n00:00:01,000 --> 00:00:04,000\nHello world\n\n";
        let entries = parse_srt_timeline(srt);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].index, 1);
        assert_eq!(entries[0].start_ms, 1000);
        assert_eq!(entries[0].end_ms, 4000);
        assert_eq!(entries[0].text, "Hello world");
    }

    #[test]
    fn parses_vtt_block() {
        let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n";
        let entries = parse_srt_timeline(vtt);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "Hi");
    }
}

//! Format adapters (subtitles, etc.).

pub mod srt;

pub use srt::{format_srt_timestamp, format_vtt_timestamp, parse_srt_timeline, TimelineEntry};

//! Spike demo document with compile-time fallback.

const PRIMARY: &str = include_str!("../../../docs/spike-sample.md");
const FALLBACK: &str = include_str!("assets/spike-sample-fallback.md");

pub fn spike_sample_text() -> &'static str {
    if PRIMARY.trim().is_empty() {
        FALLBACK
    } else {
        PRIMARY
    }
}

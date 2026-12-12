//! Truncate tool output for context limits.

pub const DEFAULT_MAX_OUTPUT: usize = 48 * 1024;

pub fn truncate_output(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = text[..end].to_string();
    out.push_str("\n… (output truncated)");
    (out, true)
}

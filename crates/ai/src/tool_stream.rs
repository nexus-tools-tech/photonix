//! SSE reader with tool_calls support.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use reqwest::Response;
use serde::Deserialize;

use crate::agent::{AssistantTurn, FinishReason, ToolCall};
use crate::provider::{classify_tools_http_error, AiError};

#[derive(Debug, Default)]
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
struct StreamChunk {
    choices: Vec<StreamChoice>,
}

#[derive(Deserialize)]
struct StreamChoice {
    delta: StreamDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct StreamDelta {
    content: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    tool_calls: Option<Vec<StreamToolCallDelta>>,
}

#[derive(Deserialize)]
struct StreamToolCallDelta {
    index: usize,
    id: Option<String>,
    function: Option<StreamFunctionDelta>,
}

#[derive(Deserialize)]
struct StreamFunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

/// Streaming filter that prevents raw machine tool tags (e.g. `<｜DSML｜calls>`, `<tool_call>`)
/// from being displayed to the user in chat bubbles while SSE deltas are streaming.
#[derive(Default)]
pub struct StreamingToolCallFilter {
    buffer: String,
    suppressing: bool,
    in_calls_block: bool,
}

impl StreamingToolCallFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &str, mut on_text: impl FnMut(&str)) {
        self.buffer.push_str(chunk);
        self.drain(&mut on_text);
    }

    fn drain(&mut self, on_text: &mut impl FnMut(&str)) {
        while !self.buffer.is_empty() {
            if self.suppressing {
                // Look for the end of the tool invocation block
                if let Some(mut end_idx) = find_closing_tool_tag(&self.buffer, self.in_calls_block) {
                    // Consume any immediate trailing newline after the closing tag
                    if end_idx < self.buffer.len() {
                        if self.buffer[end_idx..].starts_with("\r\n") {
                            end_idx += 2;
                        } else if self.buffer[end_idx..].starts_with('\n') {
                            end_idx += 1;
                        }
                    }
                    if self.buffer.is_char_boundary(end_idx) {
                        self.buffer.drain(..end_idx);
                        self.suppressing = false;
                        self.in_calls_block = false;
                    } else {
                        let mut safe_end = end_idx;
                        while safe_end < self.buffer.len() && !self.buffer.is_char_boundary(safe_end) {
                            safe_end += 1;
                        }
                        if safe_end <= self.buffer.len() {
                            self.buffer.drain(..safe_end);
                            self.suppressing = false;
                            self.in_calls_block = false;
                        }
                    }
                } else {
                    // Retain at most the last 48 bytes to detect split closing tags across chunks,
                    // ensuring drain_to is strictly on a UTF-8 char boundary.
                    if self.buffer.len() > 64 {
                        let mut drain_to = self.buffer.len().saturating_sub(48);
                        while drain_to > 0 && !self.buffer.is_char_boundary(drain_to) {
                            drain_to -= 1;
                        }
                        if drain_to > 0 {
                            self.buffer.drain(..drain_to);
                        }
                    }
                    break;
                }
            } else if let Some(tag_pos) = self.buffer.find('<') {
                if tag_pos > 0 {
                    let emit_text = self.buffer[..tag_pos].to_string();
                    self.buffer.drain(..tag_pos);
                    on_text(&emit_text);
                }
                // Check if buffer starts with a known tool tag or a prefix of one
                if is_tool_call_start(&self.buffer) {
                    let norm = self.buffer.to_ascii_lowercase();
                    if norm.contains("calls") || norm.contains("tool_calls") {
                        self.in_calls_block = true;
                    }
                    self.suppressing = true;
                } else if could_be_tool_call_start_prefix(&self.buffer) {
                    // Ambiguous prefix, wait for more chunks
                    break;
                } else {
                    // Normal text starting with '<'
                    let c = self.buffer.chars().next().unwrap();
                    let len = c.len_utf8();
                    let mut s = String::new();
                    s.push(c);
                    self.buffer.drain(..len);
                    on_text(&s);
                }
            } else {
                let emit_text = std::mem::take(&mut self.buffer);
                on_text(&emit_text);
                break;
            }
        }
    }

    pub fn finish(self, mut on_text: impl FnMut(&str)) {
        if !self.suppressing && !self.buffer.is_empty() {
            on_text(&self.buffer);
        }
    }
}

/// Canonicalize any variation of DeepSeek DSML tags (ASCII `|` or fullwidth `｜`,
/// single or multiple pipes, optional whitespace between `<` and pipes or between pipes and `DSML`)
/// into standard `<|DSML|tag>` / `</|DSML|tag>`.
pub fn normalize_dsml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let n = chars.len();
    let mut i = 0;

    'outer: while i < n {
        if chars[i] == '<' {
            let mut j = i + 1;
            while j < n && chars[j].is_whitespace() {
                j += 1;
            }
            let is_close = j < n && chars[j] == '/';
            if is_close {
                j += 1;
                while j < n && chars[j].is_whitespace() {
                    j += 1;
                }
            }

            // Count pipes before DSML, allowing whitespace between pipes
            let mut pipe_count_before = 0;
            while j < n {
                if chars[j] == '|' || chars[j] == '｜' {
                    pipe_count_before += 1;
                    j += 1;
                } else if chars[j].is_whitespace() {
                    j += 1;
                } else {
                    break;
                }
            }

            if pipe_count_before > 0 && j + 3 < n {
                let d = chars[j].to_ascii_uppercase();
                let s = chars[j + 1].to_ascii_uppercase();
                let m = chars[j + 2].to_ascii_uppercase();
                let l = chars[j + 3].to_ascii_uppercase();
                if d == 'D' && s == 'S' && m == 'M' && l == 'L' {
                    j += 4;
                    // Count pipes after DSML, allowing whitespace between pipes
                    let mut pipe_count_after = 0;
                    while j < n {
                        if chars[j] == '|' || chars[j] == '｜' {
                            pipe_count_after += 1;
                            j += 1;
                        } else if chars[j].is_whitespace() {
                            j += 1;
                        } else {
                            break;
                        }
                    }

                    if pipe_count_after > 0 {
                        while j < n && chars[j].is_whitespace() {
                            j += 1;
                        }
                        if is_close {
                            out.push_str("</|DSML|");
                            // Strip whitespace before '>' in closing tag if present
                            let tag_names = ["parameter", "invoke", "calls", "tool_calls"];
                            for name in tag_names {
                                let name_chars: Vec<char> = name.chars().collect();
                                if j + name_chars.len() <= n
                                    && chars[j..j + name_chars.len()]
                                        .iter()
                                        .zip(name_chars.iter())
                                        .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
                                {
                                    let mut k = j + name_chars.len();
                                    while k < n && chars[k].is_whitespace() {
                                        k += 1;
                                    }
                                    if k < n && chars[k] == '>' {
                                        out.push_str(name);
                                        out.push('>');
                                        i = k + 1;
                                        continue 'outer;
                                    }
                                }
                            }
                        } else {
                            out.push_str("<|DSML|");
                        }
                        i = j;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_tool_call_start(s: &str) -> bool {
    let s = s.trim_start();
    if s.starts_with("<tool_call") {
        return true;
    }
    if s.starts_with('<') {
        let after_lt = s[1..].trim_start();
        let after_slash = after_lt.strip_prefix('/').unwrap_or(after_lt).trim_start();
        let norm = after_slash.replace('｜', "|");
        if norm.starts_with("|tool call begin") {
            return true;
        }
        let pipes = norm.chars().take_while(|c| *c == '|' || c.is_whitespace()).filter(|c| *c == '|').count();
        if pipes > 0 {
            let after_pipes = norm.trim_start_matches(|c| c == '|' || char::is_whitespace(c));
            if after_pipes.to_ascii_uppercase().starts_with("DSML") {
                return true;
            }
        }
    }
    false
}

fn could_be_tool_call_start_prefix(s: &str) -> bool {
    let s = s.trim_start();
    if s.is_empty() || s.len() > 40 {
        return false;
    }
    if "<tool_call".starts_with(s) {
        return true;
    }
    if s.starts_with('<') {
        let after_lt = s[1..].trim_start();
        if after_lt.is_empty() {
            return true;
        }
        let after_slash = after_lt.strip_prefix('/').unwrap_or(after_lt).trim_start();
        if after_slash.is_empty() {
            return true;
        }
        let norm = after_slash.replace('｜', "|");
        if "<|tool call begin|>".starts_with(&format!("<|{norm}")) {
            return true;
        }
        let pipes = norm.chars().take_while(|c| *c == '|' || c.is_whitespace()).filter(|c| *c == '|').count();
        if pipes > 0 {
            let after_pipes = norm.trim_start_matches(|c| c == '|' || char::is_whitespace(c));
            if after_pipes.is_empty() {
                return true;
            }
            let upper = after_pipes.to_ascii_uppercase();
            if "DSML".starts_with(&upper) || upper.starts_with("DSML") {
                return true;
            }
        }
    }
    false
}

fn find_closing_tool_tag(s: &str, in_calls_block: bool) -> Option<usize> {
    const CLOSING_TAGS: &[&str] = &[
        "</tool_call>",
        "<|tool call end|>",
        "<｜tool call end｜>",
    ];
    let mut earliest: Option<usize> = None;
    for tag in CLOSING_TAGS {
        if let Some(pos) = s.find(tag) {
            let end = pos + tag.len();
            earliest = Some(earliest.map_or(end, |prev| prev.min(end)));
        }
    }

    // Check for DSML closing tags with any pipe/space/case variation
    for target in &["calls>", "tool_calls>"] {
        if let Some(pos) = s.to_ascii_lowercase().find(target) {
            let before = &s[..pos];
            if let Some(close_pos) = before.rfind('<') {
                if before[close_pos..].to_ascii_uppercase().contains("DSML") {
                    let end = pos + target.len();
                    earliest = Some(earliest.map_or(end, |prev| prev.min(end)));
                }
            }
        }
    }
    if !in_calls_block && earliest.is_none() && !s.to_ascii_lowercase().contains("calls") {
        if let Some(pos) = s.to_ascii_lowercase().find("invoke>") {
            let before = &s[..pos];
            if let Some(close_pos) = before.rfind('<') {
                if before[close_pos..].to_ascii_uppercase().contains("DSML") {
                    let end = pos + "invoke>".len();
                    earliest = Some(end);
                }
            }
        }
    }
    earliest
}

pub async fn read_chat_with_tools_sse(
    resp: Response,
    cancel: &AtomicBool,
    mut on_text: impl FnMut(&str),
    mut on_thought: impl FnMut(&str),
) -> Result<AssistantTurn, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(classify_tools_http_error(status.as_u16(), &body));
    }

    let mut text = String::new();
    let mut tool_builders: HashMap<usize, ToolCallBuilder> = HashMap::new();
    let mut finish_reason = FinishReason::Stop;
    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    let mut filter = StreamingToolCallFilter::new();

    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let chunk = chunk.map_err(|e| AiError::Failed(e.to_string()))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        drain_buffer(
            &mut buffer,
            &mut text,
            &mut tool_builders,
            &mut finish_reason,
            &mut filter,
            &mut on_text,
            &mut on_thought,
        );
    }

    if !buffer.trim().is_empty() {
        process_line(
            buffer.trim(),
            &mut text,
            &mut tool_builders,
            &mut finish_reason,
            &mut filter,
            &mut on_text,
            &mut on_thought,
        );
    }

    filter.finish(&mut on_text);

    let mut tool_calls: Vec<ToolCall> = tool_builders
        .into_values()
        .map(|b| {
            let args = serde_json::from_str(&b.arguments)
                .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
            ToolCall {
                id: b.id,
                name: b.name,
                arguments: args,
            }
        })
        .collect();

    // Check for DSML or embedded tool calls in text
    let (cleaned_text, embedded) = extract_embedded_tool_calls(&text);
    if !embedded.is_empty() {
        text = cleaned_text;
        tool_calls.extend(embedded);
    }

    if !tool_calls.is_empty() {
        finish_reason = FinishReason::ToolCalls;
    }

    if text.is_empty() && tool_calls.is_empty() {
        return Err(AiError::ToolsUnsupported(
            "empty model response — use a provider and model that supports function/tool calling \
             (e.g. DeepSeek, OpenAI, or Ollama with an OpenAI-compatible endpoint and a tool-capable model)"
                .into(),
        ));
    }

    Ok(AssistantTurn {
        content: if text.is_empty() { None } else { Some(text) },
        tool_calls,
        finish_reason,
    })
}

fn drain_buffer(
    buffer: &mut String,
    text: &mut String,
    tool_builders: &mut HashMap<usize, ToolCallBuilder>,
    finish_reason: &mut FinishReason,
    filter: &mut StreamingToolCallFilter,
    on_text: &mut impl FnMut(&str),
    on_thought: &mut impl FnMut(&str),
) {
    while let Some(pos) = buffer.find('\n') {
        let line = buffer[..pos].trim().to_string();
        buffer.drain(..=pos);
        process_line(&line, text, tool_builders, finish_reason, filter, on_text, on_thought);
    }
}

fn process_line(
    line: &str,
    text: &mut String,
    tool_builders: &mut HashMap<usize, ToolCallBuilder>,
    finish_reason: &mut FinishReason,
    filter: &mut StreamingToolCallFilter,
    on_text: &mut impl FnMut(&str),
    on_thought: &mut impl FnMut(&str),
) {
    let line = line.trim();
    let payload = match line.strip_prefix("data:") {
        Some(p) => p.trim(),
        None => return,
    };
    if payload == "[DONE]" {
        return;
    }
    let Ok(chunk) = serde_json::from_str::<StreamChunk>(payload) else {
        return;
    };
    let Some(choice) = chunk.choices.first() else {
        return;
    };
    if let Some(reason) = choice.finish_reason.as_deref() {
        if reason == "tool_calls" {
            *finish_reason = FinishReason::ToolCalls;
        } else if reason == "stop" {
            *finish_reason = FinishReason::Stop;
        }
    }
    if let Some(thought) = choice.delta.reasoning_content.as_deref().or(choice.delta.reasoning.as_deref()) {
        on_thought(thought);
    }
    if let Some(delta) = &choice.delta.content {
        text.push_str(delta);
        filter.push(delta, |chunk| on_text(chunk));
    }
    if let Some(calls) = &choice.delta.tool_calls {
        for tc in calls {
            let entry = tool_builders.entry(tc.index).or_default();
            if let Some(id) = &tc.id {
                entry.id.clone_from(id);
            }
            if let Some(func) = &tc.function {
                if let Some(name) = &func.name {
                    entry.name.clone_from(name);
                }
                if let Some(args) = &func.arguments {
                    entry.arguments.push_str(args);
                }
            }
        }
    }
}

/// Extract embedded tool calls (DeepSeek DSML, `<tool_call>`, token-level tool calls)
/// from conversational text, returning the cleaned text (with raw tool tags removed)
/// and the parsed `ToolCall` vector.
pub fn extract_embedded_tool_calls(text: &str) -> (String, Vec<ToolCall>) {
    if !text.to_ascii_uppercase().contains("DSML") && !text.contains("tool_call") && !text.contains("tool call begin") {
        return (text.to_string(), Vec::new());
    }

    let mut tool_calls = Vec::new();
    let mut cleaned = if text.to_ascii_uppercase().contains("DSML") {
        normalize_dsml(text)
    } else {
        text.to_string()
    };

    extract_dsml_tool_calls(&mut cleaned, &mut tool_calls);
    extract_xml_tool_calls(&mut cleaned, &mut tool_calls);
    extract_token_tool_calls(&mut cleaned, &mut tool_calls);

    (cleaned.trim().to_string(), tool_calls)
}

fn extract_attr_val(tag: &str, attr: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pattern = format!("{attr}={quote}");
        if let Some(start) = tag.find(&pattern) {
            let after = &tag[start + pattern.len()..];
            if let Some(end) = after.find(quote) {
                return Some(after[..end].to_string());
            }
        }
    }
    None
}

fn extract_dsml_tool_calls(text: &mut String, tool_calls: &mut Vec<ToolCall>) {
    loop {
        let block_span = find_dsml_block_in_text(text);
        let Some((start, end)) = block_span else {
            break;
        };

        let block = text[start..end].to_string();
        let normalized = block.replace('｜', "|");

        // Parse invokes in block
        let mut invoke_cursor = 0;
        while let Some(mut inv_start) = normalized[invoke_cursor..].find("<|DSML|invoke") {
            inv_start += invoke_cursor;
            let after_inv = &normalized[inv_start..];
            let inv_open_end = match after_inv.find('>') {
                Some(p) => inv_start + p + 1,
                None => break,
            };
            let inv_tag = &normalized[inv_start..inv_open_end];
            let tool_name = extract_attr_val(inv_tag, "name").unwrap_or_default();

            let (inv_body, next_inv_pos) = if let Some(end_inv) = normalized[inv_open_end..].find("</|DSML|invoke>") {
                let end = inv_open_end + end_inv;
                (&normalized[inv_open_end..end], end + "</|DSML|invoke>".len())
            } else if let Some(next_inv) = normalized[inv_open_end..].find("<|DSML|invoke") {
                let end = inv_open_end + next_inv;
                (&normalized[inv_open_end..end], end)
            } else {
                (&normalized[inv_open_end..], normalized.len())
            };

            let mut args_map = serde_json::Map::new();
            let mut param_cursor = 0;
            while let Some(mut param_start) = inv_body[param_cursor..].find("<|DSML|parameter") {
                param_start += param_cursor;
                let after_param = &inv_body[param_start..];
                let param_open_end = match after_param.find('>') {
                    Some(p) => param_start + p + 1,
                    None => break,
                };
                let param_tag = &inv_body[param_start..param_open_end];
                let param_name = extract_attr_val(param_tag, "name").unwrap_or_default();
                let is_string_attr = extract_attr_val(param_tag, "string");

                let (param_val, next_param_pos) = if let Some(end_param) = inv_body[param_open_end..].find("</|DSML|parameter>") {
                    let end = param_open_end + end_param;
                    (&inv_body[param_open_end..end], end + "</|DSML|parameter>".len())
                } else {
                    (&inv_body[param_open_end..], inv_body.len())
                };

                let param_val = param_val.trim();
                let val_json = if is_string_attr.as_deref() == Some("true") {
                    serde_json::Value::String(param_val.to_string())
                } else if is_string_attr.as_deref() == Some("false") {
                    serde_json::from_str(param_val).unwrap_or_else(|_| serde_json::Value::String(param_val.to_string()))
                } else {
                    serde_json::from_str(param_val).unwrap_or_else(|_| serde_json::Value::String(param_val.to_string()))
                };

                if !param_name.is_empty() {
                    args_map.insert(param_name, val_json);
                }
                param_cursor = next_param_pos;
            }

            if !tool_name.is_empty() {
                tool_calls.push(ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: tool_name,
                    arguments: serde_json::Value::Object(args_map),
                });
            }
            invoke_cursor = next_inv_pos;
        }

        // Drain the parsed DSML block from text safely
        if text.is_char_boundary(start) && text.is_char_boundary(end) {
            text.drain(start..end);
        } else {
            break;
        }
    }
}

fn find_dsml_block_in_text(text: &str) -> Option<(usize, usize)> {
    let start = text.find("<|DSML|calls")
        .or_else(|| text.find("<|DSML|tool_calls"))
        .or_else(|| text.find("<|DSML|invoke"))?;

    let after = &text[start..];
    if let Some(pos) = after.find("</|DSML|calls>") {
        Some((start, start + pos + "</|DSML|calls>".len()))
    } else if let Some(pos) = after.find("</|DSML|tool_calls>") {
        Some((start, start + pos + "</|DSML|tool_calls>".len()))
    } else if let Some(pos) = after.find("</|DSML|invoke>") {
        let mut last_end = pos + "</|DSML|invoke>".len();
        while let Some(next_pos) = after[last_end..].find("</|DSML|invoke>") {
            last_end += next_pos + "</|DSML|invoke>".len();
        }
        Some((start, start + last_end))
    } else {
        Some((start, text.len()))
    }
}

fn extract_xml_tool_calls(text: &mut String, tool_calls: &mut Vec<ToolCall>) {
    while let Some(start) = text.find("<tool_call>") {
        let after = &text[start..];
        let (body, end) = if let Some(pos) = after.find("</tool_call>") {
            (&after["<tool_call>".len()..pos], start + pos + "</tool_call>".len())
        } else {
            (&after["<tool_call>".len()..], text.len())
        };

        if let Ok(v) = serde_json::from_str::<serde_json::Value>(body.trim()) {
            if let Some(name) = v.get("name").and_then(|n| n.as_str()) {
                let args = v.get("arguments")
                    .or_else(|| v.get("parameters"))
                    .cloned()
                    .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
                tool_calls.push(ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: name.to_string(),
                    arguments: args,
                });
            }
        }
        if text.is_char_boundary(start) && text.is_char_boundary(end) {
            text.drain(start..end);
        } else {
            break;
        }
    }
}

fn extract_token_tool_calls(text: &mut String, tool_calls: &mut Vec<ToolCall>) {
    loop {
        let start = text.find("<|tool call begin|>")
            .or_else(|| text.find("<｜tool call begin｜>"));
        let Some(start) = start else {
            break;
        };

        let after = &text[start..];
        let (body, end) = if let Some(pos) = after.find("<|tool call end|>") {
            let tag_len = "<|tool call begin|>".len();
            (&after[tag_len..pos], start + pos + "<|tool call end|>".len())
        } else if let Some(pos) = after.find("<｜tool call end｜>") {
            let tag_len = "<｜tool call begin｜>".len();
            (&after[tag_len..pos], start + pos + "<｜tool call end｜>".len())
        } else {
            let tag_len = if after.starts_with("<|tool call begin|>") {
                "<|tool call begin|>".len()
            } else {
                "<｜tool call begin｜>".len()
            };
            (&after[tag_len..], text.len())
        };

        let normalized = body.replace('｜', "|");
        let (func_part, args_part) = if let Some(sep) = normalized.find("<|tool sep|>") {
            (&normalized[..sep], &normalized[sep + "<|tool sep|>".len()..])
        } else {
            ("", normalized.as_str())
        };

        let name = func_part.trim().strip_prefix("function").unwrap_or(func_part).trim();
        let cleaned_args = args_part.trim()
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim();
        let args = serde_json::from_str::<serde_json::Value>(cleaned_args)
            .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));

        if !name.is_empty() {
            tool_calls.push(ToolCall {
                id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                name: name.to_string(),
                arguments: args,
            });
        }
        if text.is_char_boundary(start) && text.is_char_boundary(end) {
            text.drain(start..end);
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::FinishReason;

    #[test]
    fn accumulates_tool_calls_from_sse_lines() {
        let mut text = String::new();
        let mut builders = HashMap::new();
        let mut finish = FinishReason::Stop;
        let mut filter = StreamingToolCallFilter::new();
        let line1 = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_abc","function":{"name":"grep","arguments":"{\"pat"}}]}}]}"#;
        process_line(line1, &mut text, &mut builders, &mut finish, &mut filter, &mut |_| {}, &mut |_| {});
        let line2 = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"tern\":\"x\"}"}}]},"finish_reason":"tool_calls"}]}"#;
        process_line(line2, &mut text, &mut builders, &mut finish, &mut filter, &mut |_| {}, &mut |_| {});
        let built = builders.get(&0).expect("tool call builder");
        assert_eq!(built.id, "call_abc");
        assert_eq!(built.name, "grep");
        assert!(built.arguments.contains("pattern"));
        assert!(matches!(finish, FinishReason::ToolCalls));
    }

    #[test]
    fn parses_deepseek_dsml_from_screenshot() {
        let raw = "<｜DSML｜calls>\n<｜DSML｜invoke name=\"read\">\n<｜DSML｜parameter name=\"path\" string=\"true\">d:/Workspace/Codexify/src/services/storageService.ts</｜DSML｜parameter>\n</｜DSML｜invoke>\n</｜DSML｜calls>";
        let (cleaned, calls) = extract_embedded_tool_calls(raw);
        assert_eq!(cleaned, "");
        assert_eq!(calls.len(), 1);
        let call = &calls[0];
        assert_eq!(call.name, "read");
        assert_eq!(
            call.arguments.get("path").and_then(|v| v.as_str()),
            Some("d:/Workspace/Codexify/src/services/storageService.ts")
        );
    }

    #[test]
    fn parses_deepseek_dsml_with_preceding_prose_and_number_param() {
        let raw = "好的，我来读取指定范围：\n<|DSML|calls>\n<|DSML|invoke name=\"read\">\n<|DSML|parameter name=\"path\" string=\"true\">src/main.rs</|DSML|parameter>\n<|DSML|parameter name=\"offset\" string=\"false\">10</|DSML|parameter>\n<|DSML|parameter name=\"limit\" string=\"false\">50</|DSML|parameter>\n</|DSML|invoke>\n</|DSML|calls>";
        let (cleaned, calls) = extract_embedded_tool_calls(raw);
        assert_eq!(cleaned, "好的，我来读取指定范围：");
        assert_eq!(calls.len(), 1);
        let call = &calls[0];
        assert_eq!(call.name, "read");
        assert_eq!(call.arguments.get("path").and_then(|v| v.as_str()), Some("src/main.rs"));
        assert_eq!(call.arguments.get("offset").and_then(|v| v.as_u64()), Some(10));
        assert_eq!(call.arguments.get("limit").and_then(|v| v.as_u64()), Some(50));
    }

    #[test]
    fn streaming_filter_suppresses_dsml_from_ui() {
        let mut filter = StreamingToolCallFilter::new();
        let mut streamed = String::new();

        filter.push("我将为您分析文件。\n", |c| streamed.push_str(c));
        assert_eq!(streamed, "我将为您分析文件。\n");

        filter.push("<｜DSML｜calls>\n", |c| streamed.push_str(c));
        filter.push("<｜DSML｜invoke name=\"read\">\n", |c| streamed.push_str(c));
        filter.push("<｜DSML｜parameter name=\"path\" string=\"true\">file.rs</｜DSML｜parameter>\n", |c| streamed.push_str(c));
        filter.push("</｜DSML｜invoke>\n</｜DSML｜calls>", |c| streamed.push_str(c));
        filter.finish(|c| streamed.push_str(c));

        // Tool tag content was completely filtered out from chat stream!
        assert_eq!(streamed, "我将为您分析文件。\n");
    }

    #[test]
    fn streaming_filter_preserves_normal_tags_in_markdown() {
        let mut filter = StreamingToolCallFilter::new();
        let mut streamed = String::new();

        filter.push("Use `<div>` or `<button>` for UI.\n", |c| streamed.push_str(c));
        filter.finish(|c| streamed.push_str(c));

        assert_eq!(streamed, "Use `<div>` or `<button>` for UI.\n");
    }

    #[test]
    fn parses_deepseek_v4_double_pipe_dsml() {
        let raw = "<｜｜DSML｜｜ calls>\n<｜｜DSML｜｜ invoke name=\"read\">\n<｜｜DSML｜｜ parameter name=\"path\" string=\"true\">D:/Workspace/code-plus-plus/skillhub.md</｜｜DSML｜｜ parameter>\n</｜｜DSML｜｜ invoke>\n</｜｜DSML｜｜ calls>";
        let (cleaned, calls) = extract_embedded_tool_calls(raw);
        assert_eq!(cleaned, "");
        assert_eq!(calls.len(), 1);
        let call = &calls[0];
        assert_eq!(call.name, "read");
        assert_eq!(
            call.arguments.get("path").and_then(|v| v.as_str()),
            Some("D:/Workspace/code-plus-plus/skillhub.md")
        );
    }

    #[test]
    fn parses_deepseek_v4_spaced_dsml_from_screenshot() {
        let raw = "< | | DSML | | calls>\n< | | DSML | | invoke name=\"read\">\n< | | DSML | | parameter name=\"path\" string=\"true\">D:/Workspace/code-plus-plus/skillhub.md</ | | DSML | | parameter>\n</ | | DSML | | invoke>\n</ | | DSML | | calls>";
        let (cleaned, calls) = extract_embedded_tool_calls(raw);
        assert_eq!(cleaned, "");
        assert_eq!(calls.len(), 1);
        let call = &calls[0];
        assert_eq!(call.name, "read");
        assert_eq!(
            call.arguments.get("path").and_then(|v| v.as_str()),
            Some("D:/Workspace/code-plus-plus/skillhub.md")
        );
    }

    #[test]
    fn streaming_filter_suppresses_deepseek_v4_spaced_dsml() {
        let mut filter = StreamingToolCallFilter::new();
        let mut streamed = String::new();

        filter.push("正在分析：\n", |c| streamed.push_str(c));
        filter.push("< | | DSML | | calls>\n", |c| streamed.push_str(c));
        filter.push("< | | DSML | | invoke name=\"read\">\n", |c| streamed.push_str(c));
        filter.push("< | | DSML | | parameter name=\"path\" string=\"true\">D:/skillhub.md</ | | DSML | | parameter>\n", |c| streamed.push_str(c));
        filter.push("</ | | DSML | | invoke>\n</ | | DSML | | calls>", |c| streamed.push_str(c));
        filter.finish(|c| streamed.push_str(c));

        assert_eq!(streamed, "正在分析：\n");
    }
}

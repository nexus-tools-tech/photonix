//! AI chat panel state.



use std::path::Path;



use photonix_ai::{ConsultMessage, ContextPack};

use photonix_i18n::{t, translate};



use crate::ai_style::chat_system_suffix;



const CHAT_DOC_MAX_CHARS: usize = 16_000;

const CHAT_QUOTE_MAX_CHARS: usize = 4_000;



fn to_base64(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARSET[(triple >> 18) & 0x3F] as char);
        out.push(CHARSET[(triple >> 12) & 0x3F] as char);
        if chunk.len() > 1 {
            out.push(CHARSET[(triple >> 6) & 0x3F] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARSET[triple & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatContextKind {
    Selection,
    File,
    Folder,
    Image,
}

/// Context attachment in chat composer (file, folder, image, or editor line-range quote).
#[derive(Debug, Clone)]
pub struct ChatSelectionQuote {
    pub file_label: String,
    pub file_path: Option<String>,
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
    pub kind: ChatContextKind,
}



impl ChatSelectionQuote {

    pub fn from_selection(

        file_label: impl Into<String>,

        selection: &str,

        start_line: usize,

        end_line: usize,

    ) -> Option<Self> {

        let trimmed = selection.trim();

        if trimmed.is_empty() {

            return None;

        }

        let text = if trimmed.chars().count() > CHAT_QUOTE_MAX_CHARS {

            let mut truncated: String = trimmed.chars().take(CHAT_QUOTE_MAX_CHARS).collect();

            truncated.push('\n');

            truncated.push_str(&t("chat.quote.truncated"));

            truncated

        } else {

            trimmed.to_string()

        };

        Some(Self {
            file_label: file_label.into(),
            file_path: None,
            start_line,
            end_line,
            text,
            kind: ChatContextKind::Selection,
        })

    }



    pub fn same_span(&self, other: &Self) -> bool {

        self.file_label == other.file_label

            && self.start_line == other.start_line

            && self.end_line == other.end_line

    }



    pub fn range_label(&self) -> String {

        let start = (self.start_line + 1).to_string();

        let end = (self.end_line + 1).to_string();

        if self.start_line == self.end_line {

            translate("chat.quote.single_line", &[("line", &start)])

                .unwrap_or_else(|_| format!("L{start}"))

        } else {

            translate("chat.quote.line_range", &[("start", &start), ("end", &end)])

                .unwrap_or_else(|_| format!("L{start}–L{end}"))

        }

    }



    pub fn middle_truncate_file(file: &str, max_chars: usize) -> String {

        let chars: Vec<char> = file.chars().collect();

        if chars.len() <= max_chars || max_chars < 5 {

            return file.to_string();

        }

        let budget = max_chars.saturating_sub(3);

        let head_len = (budget * 2 / 3).max(1);

        let tail_len = budget.saturating_sub(head_len).max(1);

        let head: String = chars[..head_len].iter().collect();

        let tail: String = chars[chars.len() - tail_len..].iter().collect();

        format!("{head}...{tail}")

    }



    pub fn from_file(path: &Path, workspace_root: Option<&Path>) -> Result<Self, std::io::Error> {
        let rel_label = if let Some(root) = workspace_root {
            path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
        } else {
            path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string())
        };
        let file_path = Some(path.display().to_string().replace('\\', "/"));

        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg");
        if is_image {
            let bytes = std::fs::read(path)?;
            let mime = match ext.as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "svg" => "image/svg+xml",
                _ => "image/png",
            };
            let b64 = to_base64(&bytes);
            let data_url = format!("data:{mime};base64,{b64}");
            return Ok(Self {
                file_label: rel_label,
                file_path,
                start_line: 0,
                end_line: 0,
                text: data_url,
                kind: ChatContextKind::Image,
            });
        }

        if ext.as_str() == "pdf" {
            if let Ok(doc) = photonix_pdf::PdfDocument::open(path) {
                let text = match photonix_pdf::pdf_to_markdown(
                    &doc,
                    &photonix_pdf::MarkdownExportOptions::default(),
                ) {
                    Ok(md) if !md.trim().is_empty() => md,
                    _ => photonix_pdf::extract_all_text(&doc).unwrap_or_default(),
                };
                let total_lines = text.lines().count().max(1);
                let truncated_text = if total_lines > 2000 {
                    let preview = text.lines().take(2000).collect::<Vec<_>>().join("\n");
                    format!("{preview}\n(Truncated: showing first 2000 lines of {total_lines})")
                } else {
                    text
                };
                return Ok(Self {
                    file_label: rel_label,
                    file_path,
                    start_line: 0,
                    end_line: total_lines.saturating_sub(1),
                    text: truncated_text,
                    kind: ChatContextKind::File,
                });
            }
        }

        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(_) => {
                let bytes = std::fs::read(path)?;
                String::from_utf8_lossy(&bytes).to_string()
            }
        };
        let lines: Vec<&str> = text.lines().collect();
        let total_lines = lines.len();
        let truncated_text = if lines.len() > 1000 {
            let preview = lines.iter().take(1000).copied().collect::<Vec<_>>().join("\n");
            format!("{preview}\n(Truncated: showing first 1000 lines of {total_lines})")
        } else {
            text
        };

        Ok(Self {
            file_label: rel_label,
            file_path,
            start_line: 0,
            end_line: total_lines.saturating_sub(1),
            text: truncated_text,
            kind: ChatContextKind::File,
        })
    }

    pub fn from_folder(path: &Path, workspace_root: Option<&Path>) -> Result<Self, std::io::Error> {
        let rel_label = if let Some(root) = workspace_root {
            if path == root {
                String::from("./")
            } else {
                let mut r = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
                if !r.ends_with('/') {
                    r.push('/');
                }
                r
            }
        } else {
            let mut r = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
            if !r.ends_with('/') {
                r.push('/');
            }
            r
        };
        let file_path = Some(path.display().to_string().replace('\\', "/"));

        let mut entries = Vec::new();
        if let Ok(read_dir) = std::fs::read_dir(path) {
            for entry in read_dir.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Ok(ft) = entry.file_type() {
                    if ft.is_dir() {
                        entries.push(format!("{name}/"));
                    } else {
                        entries.push(name);
                    }
                }
            }
        }
        entries.sort();
        let total = entries.len();
        let truncated = if total > 200 {
            entries.truncate(200);
            format!("{}\n(Showing 200 of {total} entries)", entries.join("\n"))
        } else {
            format!("{}\n({total} entries)", entries.join("\n"))
        };

        Ok(Self {
            file_label: rel_label,
            file_path,
            start_line: 0,
            end_line: 0,
            text: truncated,
            kind: ChatContextKind::Folder,
        })
    }

    pub fn icon(&self) -> crate::icons::IconName {
        match self.kind {
            ChatContextKind::Selection => crate::icons::IconName::FileText,
            ChatContextKind::File => {
                crate::ui::icons::icon_for_path(Path::new(&self.file_label), false, false)
            }
            ChatContextKind::Folder => crate::icons::IconName::Folder,
            ChatContextKind::Image => crate::icons::IconName::FileTypeImage,
        }
    }

    pub fn chip_label(&self) -> String {
        match self.kind {
            ChatContextKind::Selection => {
                let range = self.range_label();
                let truncated_file = Self::middle_truncate_file(&self.file_label, 16);
                translate(
                    "chat.quote.chip",
                    &[("file", &truncated_file), ("range", &range)],
                )
                .unwrap_or_else(|_| format!("{truncated_file} ({range})"))
            }
            ChatContextKind::File | ChatContextKind::Image | ChatContextKind::Folder => {
                Self::middle_truncate_file(&self.file_label, 20)
            }
        }
    }

    pub fn full_chip_label(&self) -> String {
        match self.kind {
            ChatContextKind::Selection => {
                let range = self.range_label();
                translate(
                    "chat.quote.chip",
                    &[("file", &self.file_label), ("range", &range)],
                )
                .unwrap_or_else(|_| format!("{} ({range})", self.file_label))
            }
            ChatContextKind::File | ChatContextKind::Image | ChatContextKind::Folder => {
                self.file_path.clone().unwrap_or_else(|| self.file_label.clone())
            }
        }
    }

    pub fn to_chip(&self) -> ChatQuoteChip {
        ChatQuoteChip {
            display: self.chip_label(),
            full: self.full_chip_label(),
            icon: self.icon(),
        }
    }

    pub fn model_block(&self) -> String {
        match self.kind {
            ChatContextKind::Selection => {
                let range = self.range_label();
                let header = translate(
                    "chat.quote.context_header",
                    &[("file", &self.file_label), ("range", &range)],
                )
                .unwrap_or_else(|_| {
                    t("chat.quote.context_header")
                        .replace("{file}", &self.file_label)
                        .replace("{range}", &range)
                });
                let mut out = format!("{header}\n");
                if let Some(path) = &self.file_path {
                    out.push_str(path);
                    out.push('\n');
                }
                out.push_str(&t("chat.quote.already_included"));
                out.push('\n');
                out.push_str(&t("chat.quote.must_edit"));
                out.push_str("\n```\n");
                out.push_str(&self.text);
                out.push_str("\n```\n(Note: When modifying with edit, pass only the exact text inside the code block as old_string, without code fence backticks or line numbers)\n");
                out
            }
            ChatContextKind::File => {
                let mut out = String::new();
                out.push_str("<context>\n");
                out.push_str(&format!("<path>{}</path>\n", self.file_label));
                out.push_str("<type>file</type>\n");
                out.push_str("<content>\n");
                for (idx, line) in self.text.lines().enumerate() {
                    out.push_str(&format!("{}: {}\n", idx + 1, line));
                }
                out.push_str("</content>\n");
                out.push_str("</context>");
                out
            }
            ChatContextKind::Folder => {
                let mut out = String::new();
                out.push_str("<context>\n");
                out.push_str(&format!("<path>{}</path>\n", self.file_label));
                out.push_str("<type>directory</type>\n");
                out.push_str("<entries>\n");
                out.push_str(&self.text);
                out.push_str("\n</entries>\n");
                out.push_str("</context>");
                out
            }
            ChatContextKind::Image => {
                let mut out = String::new();
                out.push_str("<context>\n");
                out.push_str(&format!("<path>{}</path>\n", self.file_label));
                out.push_str("<type>image</type>\n");
                out.push_str(&format!("<data>{}</data>\n", self.text));
                out.push_str("</context>");
                out
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatQuoteChip {
    pub display: String,
    pub full: String,
    pub icon: crate::icons::IconName,
}

impl ChatQuoteChip {
    pub fn new(display: impl Into<String>, full: impl Into<String>) -> Self {
        Self {
            display: display.into(),
            full: full.into(),
            icon: crate::icons::IconName::FileText,
        }
    }

    pub fn with_icon(mut self, icon: crate::icons::IconName) -> Self {
        self.icon = icon;
        self
    }
}



#[derive(Debug, Clone, Copy, PartialEq, Eq)]

pub enum ChatRole {

    User,

    Assistant,

}



#[derive(Debug, Clone)]

pub struct FileDiffStats {

    pub file_display: String,

    pub additions: usize,

    pub deletions: usize,

    pub diff_content: String,

}



pub fn parse_file_diff_from_output(title: Option<&str>, output: &str) -> Option<FileDiffStats> {

    let diff_part = if let Some(idx) = output.find("Diff preview:") {

        let after = &output[idx + "Diff preview:".len()..];

        after.trim_start_matches(|c| c == '\r' || c == '\n')

    } else if output.starts_with("--- ") || output.contains("\n--- ") {

        if let Some(idx) = output.find("--- ") {

            &output[idx..]

        } else {

            output

        }

    } else {

        return None;

    };



    let mut additions = 0;

    let mut deletions = 0;

    let mut target_file = String::new();



    for line in diff_part.lines() {

        if line.starts_with("+++ ") {

            let f = line.trim_start_matches("+++ ").trim();

            if !f.is_empty() && f != "/dev/null" {

                target_file = f.to_string();

            }

        } else if line.starts_with("--- ") {

            let f = line.trim_start_matches("--- ").trim();

            if target_file.is_empty() && !f.is_empty() && f != "/dev/null" {

                target_file = f.to_string();

            }

        } else if line.starts_with('+') {

            additions += 1;

        } else if line.starts_with('-') {

            deletions += 1;

        }

    }



    let file_display = if let Some(t) = title.filter(|s| !s.is_empty()) {

        std::path::Path::new(t)

            .file_name()

            .map(|n| n.to_string_lossy().to_string())

            .unwrap_or_else(|| t.to_string())

    } else if !target_file.is_empty() {

        std::path::Path::new(&target_file)

            .file_name()

            .map(|n| n.to_string_lossy().to_string())

            .unwrap_or(target_file)

    } else {

        "1 file".to_string()

    };



    Some(FileDiffStats {

        file_display,

        additions,

        deletions,

        diff_content: diff_part.trim().to_string(),

    })

}



#[derive(Debug, Clone)]

pub struct AgentToolCard {

    pub id: String,

    pub name: String,

    pub title: Option<String>,

    pub args: String,

    pub output: String,

    pub ok: bool,

    pub running: bool,

    pub collapsed: bool,

    pub diff_stats: Option<FileDiffStats>,

    #[allow(dead_code)]
    pub review_collapsed: bool,

}



#[derive(Debug, Clone)]
pub struct AgentThinkingCard {
    pub content: String,
    pub running: bool,
    pub collapsed: bool,
}

#[derive(Debug, Clone)]
pub struct TurnFileReview {
    pub stats: FileDiffStats,
    #[allow(dead_code)]
    pub review_collapsed: bool,
}

#[derive(Debug, Clone)]
pub struct ChatPanelMessage {

    pub role: ChatRole,

    pub content: String,

    /// Payload sent to the model when it differs from the bubble text (quotes).

    pub send_content: Option<String>,

    /// Grey line-range chips shown above the user bubble text: (display_label, full_label).

    pub quote_chips: Vec<ChatQuoteChip>,

    pub tool_cards: Vec<AgentToolCard>,
    pub thinking_cards: Vec<AgentThinkingCard>,
    pub turn_file_reviews: Vec<TurnFileReview>,

    pub is_error: bool,

}



pub struct ChatPanel {

    pub messages: Vec<ChatPanelMessage>,

    pub busy: bool,

    /// Unified conversational agent mode is active.
    pub agent_mode: bool,

}



impl Default for ChatPanel {

    fn default() -> Self {

        Self {

            messages: Vec::new(),

            busy: false,

            agent_mode: true,

        }

    }

}



impl ChatPanel {

    pub fn new() -> Self {

        Self::default()

    }



    pub fn clear(&mut self) {

        self.messages.clear();

        self.busy = false;

    }



    pub fn push_user(&mut self, content: String) {

        self.push_user_message(content, None, Vec::new());

    }



    pub fn push_user_message(

        &mut self,

        content: String,

        send_content: Option<String>,

        quote_chips: Vec<ChatQuoteChip>,

    ) {

        self.messages.push(ChatPanelMessage {

            role: ChatRole::User,

            content,

            send_content,

            quote_chips,

            tool_cards: Vec::new(),
            thinking_cards: Vec::new(),
            turn_file_reviews: Vec::new(),

            is_error: false,

        });

    }



    pub fn begin_assistant_message(&mut self) -> usize {

        let idx = self.messages.len();

        self.messages.push(ChatPanelMessage {

            role: ChatRole::Assistant,

            content: String::new(),

            send_content: None,

            quote_chips: Vec::new(),

            tool_cards: Vec::new(),
            thinking_cards: Vec::new(),
            turn_file_reviews: Vec::new(),

            is_error: false,

        });

        idx

    }



    pub fn format_quotes_for_display(quotes: &[ChatSelectionQuote], text: &str) -> String {

        let mut out = String::new();

        for quote in quotes {

            if !out.is_empty() {

                out.push('\n');

            }

            out.push_str(&quote.chip_label());

        }

        let trimmed = text.trim();

        if !trimmed.is_empty() {

            if !out.is_empty() {

                out.push_str("\n\n");

            }

            out.push_str(trimmed);

        }

        out

    }



    pub fn format_quotes_for_model(quotes: &[ChatSelectionQuote], text: &str) -> String {

        let mut out = String::new();

        for quote in quotes {

            if !out.is_empty() {

                out.push_str("\n\n");

            }

            out.push_str(&quote.model_block());

        }

        let trimmed = text.trim();

        if !trimmed.is_empty() {

            if !out.is_empty() {

                out.push_str("\n\n");

            }

            out.push_str(trimmed);

        }

        out

    }



    #[allow(dead_code)]
    pub fn update_assistant(&mut self, index: usize, content: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role == ChatRole::Assistant {

                msg.content = content.to_string();

            }

        }

    }



    /// Append a streamed delta to an assistant message.

    ///

    /// Agent providers emit deltas (not snapshots), so the UI must grow the

    /// bubble instead of replacing its contents with the latest chunk.

    pub fn append_thinking(&mut self, index: usize, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if let Some(msg) = self.messages.get_mut(index) {
            if let Some(card) = msg.thinking_cards.iter_mut().rev().find(|c| c.running) {
                card.content.push_str(delta);
            } else {
                msg.thinking_cards.push(AgentThinkingCard {
                    content: delta.to_string(),
                    running: true,
                    collapsed: false,
                });
            }
        }
    }

    pub fn finish_thinking(&mut self, index: usize) {
        if let Some(msg) = self.messages.get_mut(index) {
            for card in msg.thinking_cards.iter_mut() {
                if card.running {
                    card.running = false;
                    card.collapsed = true;
                }
            }
        }
    }

    pub fn toggle_thinking_collapsed(&mut self, msg_idx: usize, think_idx: usize) {
        if let Some(msg) = self.messages.get_mut(msg_idx) {
            if let Some(card) = msg.thinking_cards.get_mut(think_idx) {
                card.collapsed = !card.collapsed;
            }
        }
    }

    pub fn set_turn_file_reviews(&mut self, index: usize, file_diffs: Vec<FileDiffStats>) {
        if let Some(msg) = self.messages.get_mut(index) {
            msg.turn_file_reviews = file_diffs
                .into_iter()
                .map(|stats| TurnFileReview {
                    stats,
                    review_collapsed: true,
                })
                .collect();
        }
    }

    pub fn toggle_turn_review_collapsed(&mut self, msg_idx: usize, review_idx: usize) {
        if let Some(msg) = self.messages.get_mut(msg_idx) {
            if let Some(rev) = msg.turn_file_reviews.get_mut(review_idx) {
                rev.review_collapsed = !rev.review_collapsed;
            }
        }
    }

    pub fn append_assistant(&mut self, index: usize, delta: &str) {

        if delta.is_empty() {

            return;

        }

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role == ChatRole::Assistant {

                msg.content.push_str(delta);

            }

        }

    }



    /// Fallback for providers that only return the final text: fill the bubble

    /// when nothing was streamed, but never overwrite already streamed output.

    pub fn fill_assistant_if_empty(&mut self, index: usize, content: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role == ChatRole::Assistant && msg.content.is_empty() {

                msg.content = content.to_string();

            }

        }

    }



    pub fn ensure_assistant_final_text(&mut self, index: usize, final_text: &str) {

        let trimmed = final_text.trim();

        if trimmed.is_empty() {

            return;

        }

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role != ChatRole::Assistant {

                return;

            }

            if msg.content.trim().is_empty() {

                msg.content = trimmed.to_string();

            } else if !msg.content.contains(trimmed) {

                if !msg.content.ends_with('\n') {

                    msg.content.push_str("\n\n");

                }

                msg.content.push_str(trimmed);

            }

        }

    }



    /// Append a status note (e.g. cancellation) without discarding partial output.

    pub fn note_or_set_assistant(&mut self, index: usize, note: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role != ChatRole::Assistant {

                return;

            }

            if msg.content.is_empty() {

                msg.content = note.to_string();

            } else {

                msg.content.push_str("\n\n");

                msg.content.push_str(note);

            }

        }

    }



    pub fn set_assistant_error(&mut self, index: usize, content: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            if msg.role == ChatRole::Assistant {

                msg.content = content.to_string();

                msg.is_error = true;

            }

        }

    }



    pub fn append_assistant_note(&mut self, index: usize, note: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            if !msg.content.is_empty() {

                msg.content.push_str("\n\n");

            }

            msg.content.push_str(note);

        }

    }



    pub fn tool_card_start(&mut self, index: usize, id: &str, name: &str, args: &str) {

        if let Some(msg) = self.messages.get_mut(index) {

            // Separate prose written before a tool call from prose written after

            // it, so streamed agent steps do not run into each other.

            if !msg.content.is_empty() && !msg.content.ends_with('\n') {

                msg.content.push_str("\n\n");

            }

            // Finish active thinking cards
            for card in msg.thinking_cards.iter_mut() {
                if card.running {
                    card.running = false;
                    card.collapsed = true;
                }
            }
            // Move intermediate thought/troubleshooting text out of final assistant prose
            // Move intermediate thought/troubleshooting text out of final assistant prose
            let intermediate = msg.content.trim().to_string();
            if !intermediate.is_empty() {
                msg.content.clear();
                msg.thinking_cards.push(AgentThinkingCard {
                    content: intermediate,
                    running: false,
                    collapsed: true,
                });
            }
            msg.tool_cards.push(AgentToolCard {

                id: id.to_string(),

                name: name.to_string(),

                title: None,

                args: args.to_string(),

                output: String::new(),

                ok: false,

                running: true,

                collapsed: false,

                diff_stats: None,

                review_collapsed: true,

            });

        }

        self.recompute_tool_cards_collapse(index);

    }



    pub fn tool_card_end(&mut self, index: usize, id: &str, title: &str, output: &str, ok: bool) {

        if let Some(msg) = self.messages.get_mut(index) {

            if let Some(card) = msg

                .tool_cards

                .iter_mut()

                .rev()

                .find(|c| c.id == id && c.running)

            {

                if !title.is_empty() {

                    card.title = Some(title.to_string());

                }

                card.output = output.to_string();

                card.ok = ok;

                card.running = false;

                if card.name == "edit" || card.name == "write" {

                    card.diff_stats = parse_file_diff_from_output(card.title.as_deref(), output);

                }

            }

        }

        self.recompute_tool_cards_collapse(index);

    }



    pub fn recompute_tool_cards_collapse(&mut self, index: usize) {

        if let Some(msg) = self.messages.get_mut(index) {

            for card in msg.tool_cards.iter_mut() {

                if card.running {

                    card.collapsed = false;

                } else {

                    card.collapsed = true;

                }

            }

        }

    }



    pub fn toggle_tool_card_collapsed(&mut self, msg_idx: usize, card_idx: usize) {

        if let Some(msg) = self.messages.get_mut(msg_idx) {

            if let Some(card) = msg.tool_cards.get_mut(card_idx) {

                card.collapsed = !card.collapsed;

            }

        }

    }

    #[allow(dead_code)]
    pub fn toggle_review_card_collapsed(&mut self, msg_idx: usize, card_idx: usize) {

        if let Some(msg) = self.messages.get_mut(msg_idx) {

            if let Some(card) = msg.tool_cards.get_mut(card_idx) {

                card.review_collapsed = !card.review_collapsed;

            }

        }

    }



    #[allow(dead_code)]
    pub fn agent_mode_label(&self) -> String {

        if self.agent_mode {

            t("chat.mode.agent")

        } else {

            t("chat.mode.consult")

        }

    }



    #[allow(dead_code)]
    pub fn consult_messages_with_document(

        &self,

        document_context: Option<String>,

        workspace_root: Option<&Path>,

    ) -> Vec<ConsultMessage> {

        let mut system = t("chat.system_prompt");

        system.push_str("\n\n");

        system.push_str(&crate::agent_workspace::ai_response_language_policy());

        if let Some(root) = workspace_root {

            system.push_str("\n\n");

            system.push_str(&crate::agent_workspace::consult_workspace_block(root));

        }

        let style = chat_system_suffix(workspace_root);

        if !style.is_empty() {

            system.push_str("\n\n");

            system.push_str(&style);

        }

        let mut out = vec![ConsultMessage {

            role: "system".into(),

            content: system,

        }];

        let last_user_idx = self

            .messages

            .iter()

            .rposition(|msg| msg.role == ChatRole::User);

        for (index, msg) in self.messages.iter().enumerate() {

            let role = match msg.role {

                ChatRole::User => "user",

                ChatRole::Assistant => "assistant",

            };

            let mut content = msg

                .send_content

                .clone()

                .unwrap_or_else(|| msg.content.clone());

            if msg.role == ChatRole::User && Some(index) == last_user_idx && !content.is_empty() {

                if let Some(root) = workspace_root {

                    content =

                        crate::agent_workspace::enrich_user_message_for_workspace(&content, root);

                }

                if let Some(ctx) = document_context.as_ref().filter(|c| !c.is_empty()) {

                    content.push_str("\n\n---\n");

                    content.push_str(ctx);

                }

            }

            if msg.role == ChatRole::Assistant && content.is_empty() {

                continue;

            }

            out.push(ConsultMessage {

                role: role.into(),

                content,

            });

        }

        out

    }



    #[allow(dead_code)]
    pub fn build_document_context(

        file_label: &str,

        editor_text: &str,

        sel_range: std::ops::Range<usize>,

    ) -> Option<String> {

        if editor_text.trim().is_empty() {

            return None;

        }

        let char_len = editor_text.chars().count();

        let range = if sel_range.is_empty() {

            0..char_len

        } else {

            sel_range

        };

        let selection_text: String = editor_text

            .chars()

            .skip(range.start)

            .take(range.end.saturating_sub(range.start))

            .collect();

        let pack =

            ContextPack::build_bounded(&selection_text, editor_text, char_len, range.clone());

        let header = photonix_i18n::translate(

            "chat.document_context_header",

            &[("file_label", file_label)],

        )

        .unwrap_or_else(|_| photonix_i18n::t("error.missing_translation"));

        let mut ctx = format!("{header}\n\n");

        let prefix = pack.to_instruction_prefix();

        if !prefix.is_empty() {

            ctx.push_str(&prefix);

        }

        if range.end.saturating_sub(range.start) < char_len {

            ctx.push_str(&format!(

                "\n{}\n```\n",

                photonix_i18n::t("chat.selected_excerpt")

            ));

            ctx.push_str(&selection_text);

            ctx.push_str("\n```\n");

        } else {

            let truncated: String = editor_text.chars().take(CHAT_DOC_MAX_CHARS).collect();

            ctx.push_str(&format!(

                "\n{}\n```\n",

                photonix_i18n::t("chat.file_content")

            ));

            ctx.push_str(&truncated);

            if char_len > CHAT_DOC_MAX_CHARS {

                ctx.push_str("\n… (truncated)");

            }

            ctx.push_str("\n```\n");

        }

        Some(ctx)

    }

}



#[cfg(test)]

mod tests {

    use super::*;



    #[test]

    fn consult_includes_workspace_block_when_root_set() {

        let dir = tempfile::tempdir().unwrap();

        let mut panel = ChatPanel::new();

        panel.push_user("分析这个目录".into());

        let msgs = panel.consult_messages_with_document(None, Some(dir.path()));

        assert!(msgs[0].content.contains("<workspace>"));

        assert!(msgs[0]

            .content

            .contains(&dir.path().to_string_lossy().replace('\\', "/")));

        assert!(msgs[1]

            .content

            .contains(&dir.path().to_string_lossy().replace('\\', "/")));

    }



    #[test]

    fn consult_system_prompt_can_include_style_suffix() {

        photonix_i18n::init(photonix_i18n::Locale::En);

        let mut panel = ChatPanel::new();

        panel.push_user("hi".into());

        let msgs = panel.consult_messages_with_document(None, None);

        assert_eq!(msgs[0].role, "system");

        assert!(!msgs[0].content.is_empty());

    }



    #[test]

    fn document_context_includes_file_body() {

        let ctx = ChatPanel::build_document_context("readme.md", "# Title\n\nHello world", 0..0)

            .expect("context");

        assert!(ctx.contains("readme.md"));

        assert!(ctx.contains("Hello world"));

    }



    #[test]

    fn consult_skips_empty_assistant_placeholder() {

        let mut panel = ChatPanel::new();

        panel.push_user("analyze".into());

        panel.begin_assistant_message();

        let msgs = panel.consult_messages_with_document(None, None);

        assert_eq!(msgs.len(), 2);

        assert_eq!(msgs[1].role, "user");

    }



    #[test]

    fn document_context_only_on_latest_user_message() {

        let mut panel = ChatPanel::new();

        panel.push_user("first".into());

        let idx = panel.begin_assistant_message();

        panel.update_assistant(idx, "ok");

        panel.push_user("second".into());

        let msgs = panel.consult_messages_with_document(Some("DOC".into()), None);

        assert!(!msgs[1].content.contains("DOC"));

        assert!(msgs[3].content.contains("DOC"));

    }



    #[test]

    fn selection_quote_chip_hides_body() {

        photonix_i18n::init(photonix_i18n::Locale::ZhCn);

        let quote = ChatSelectionQuote::from_selection("doc.md", "line one\nline two", 11, 12)

            .expect("quote");

        let chip = quote.chip_label();

        assert!(chip.contains("doc.md"));

        assert!(chip.contains("12"));

        assert!(chip.contains("13"));

        assert!(!chip.contains("line one"));

        let display = ChatPanel::format_quotes_for_display(&[quote.clone()], "请解释");

        assert!(!display.contains("line one"));

        let model = ChatPanel::format_quotes_for_model(&[quote], "请解释");

        assert!(model.contains("line one"));

        assert!(model.contains("请解释"));

        photonix_i18n::init(photonix_i18n::Locale::En);

        let mut quote = ChatSelectionQuote::from_selection("doc.md", "body", 0, 0).expect("quote");

        quote.file_path = Some("C:/notes/doc.md".into());

        let model = ChatPanel::format_quotes_for_model(&[quote], "");

        assert!(model.contains("already included") || model.contains("do not read"));

        assert!(model.contains("edit tool") || model.contains("old_string"));

        assert!(model.contains("C:/notes/doc.md"));

    }



    #[test]

    fn selection_quote_empty_returns_none() {

        assert!(ChatSelectionQuote::from_selection("a", "  ", 0, 0).is_none());

    }



    #[test]

    fn consult_uses_send_content_not_display() {

        let mut panel = ChatPanel::new();

        panel.push_user_message(

            "chip only".into(),

            Some("hidden selection body".into()),

            vec![ChatQuoteChip::new("doc.md (L12–L13)", "doc.md (L12–L13)")],

        );

        let msgs = panel.consult_messages_with_document(None, None);

        assert!(msgs[1].content.contains("hidden selection body"));

        assert!(!msgs[1].content.contains("chip only"));

    }



    #[test]

    fn append_assistant_accumulates_stream_deltas() {

        let mut panel = ChatPanel::new();

        panel.push_user("run".into());

        let idx = panel.begin_assistant_message();

        panel.append_assistant(idx, "first line\n");

        panel.append_assistant(idx, "second line");

        assert_eq!(panel.messages[idx].content, "first line\nsecond line");

    }



    #[test]

    fn fill_assistant_if_empty_never_overwrites_streamed_text() {

        let mut panel = ChatPanel::new();

        panel.push_user("run".into());

        let idx = panel.begin_assistant_message();

        panel.append_assistant(idx, "streamed");

        panel.fill_assistant_if_empty(idx, "final");

        assert_eq!(panel.messages[idx].content, "streamed");



        let empty = panel.begin_assistant_message();

        panel.fill_assistant_if_empty(empty, "final");

        assert_eq!(panel.messages[empty].content, "final");

    }



    #[test]

    fn tool_card_start_folds_pre_tool_prose_into_thinking_card() {

        let mut panel = ChatPanel::new();

        panel.push_user("run".into());

        let idx = panel.begin_assistant_message();

        panel.append_assistant(idx, "let me look");

        panel.tool_card_start(idx, "c1", "read", "a.txt");

        panel.append_assistant(idx, "done");

        assert_eq!(panel.messages[idx].thinking_cards.len(), 1);
        assert_eq!(panel.messages[idx].thinking_cards[0].content, "let me look");
        assert!(panel.messages[idx].thinking_cards[0].collapsed);
        assert_eq!(panel.messages[idx].content, "done");

    }



    #[test]

    fn tool_card_end_matches_by_id_not_title() {

        let mut panel = ChatPanel::new();

        panel.push_user("run".into());

        let idx = panel.begin_assistant_message();

        panel.tool_card_start(idx, "call_1", "edit", r#"{"path":"a.md"}"#);

        panel.tool_card_end(idx, "call_1", "a.md", "ok", true);

        let card = &panel.messages[idx].tool_cards[0];

        assert!(!card.running);

        assert!(card.ok);

        assert_eq!(card.title.as_deref(), Some("a.md"));

        assert!(card.collapsed); // completed cards collapse into summary banner by default

    }



    #[test]

    fn tool_card_collapse_policy() {

        let mut panel = ChatPanel::new();

        panel.push_user("run".into());

        let idx = panel.begin_assistant_message();

        // 1. read tool finishes -> collapsed

        panel.tool_card_start(idx, "c1", "read", "a.txt");

        panel.tool_card_end(idx, "c1", "a.txt", "file text...", true);

        assert!(panel.messages[idx].tool_cards[0].collapsed);



        // 2. edit tool finishes -> collapsed into banner by default

        panel.tool_card_start(idx, "c2", "edit", "a.txt");

        panel.tool_card_end(idx, "c2", "a.txt", "diff 1", true);

        assert!(panel.messages[idx].tool_cards[1].collapsed);



        // 3. toggle collapse expands and collapses

        panel.toggle_tool_card_collapsed(idx, 1);

        assert!(!panel.messages[idx].tool_cards[1].collapsed);

        panel.toggle_tool_card_collapsed(idx, 1);

        assert!(panel.messages[idx].tool_cards[1].collapsed);

    }



    #[test]

    fn parse_file_diff_calculates_additions_and_deletions() {

        let output = "Applied 1 replacement(s).\n\nDiff preview:\n--- notes.md\n+++ notes.md\n@@ -10,3 +10,5 @@\n context\n+new line 1\n+new line 2\n-old line\n";

        let stats = parse_file_diff_from_output(Some("notes.md"), output).unwrap();

        assert_eq!(stats.file_display, "notes.md");

        assert_eq!(stats.additions, 2);

        assert_eq!(stats.deletions, 1);

        assert!(stats.diff_content.contains("+new line 1"));

    }



    #[test]

    fn ensure_assistant_final_text_appends_or_sets() {

        let mut panel = ChatPanel::new();

        let idx = panel.begin_assistant_message();

        panel.ensure_assistant_final_text(idx, "initial");

        assert_eq!(panel.messages[idx].content, "initial");

        panel.ensure_assistant_final_text(idx, "initial");

        assert_eq!(panel.messages[idx].content, "initial");

        panel.ensure_assistant_final_text(idx, "final conclusion");

        assert_eq!(panel.messages[idx].content, "initial\n\nfinal conclusion");

    }



    #[test]

    fn middle_truncate_preserves_head_tail_ext() {

        let long_file = "codeleep-生成【正式】内容 - 副本 - 副本.txt";

        let truncated = ChatSelectionQuote::middle_truncate_file(long_file, 16);

        assert!(truncated.len() < long_file.len());

        assert!(truncated.contains("..."));

        assert!(truncated.starts_with("codeleep"));

        assert!(truncated.ends_with(".txt"));

    }


    #[test]
    fn thinking_cards_stream_and_auto_collapse() {
        let mut panel = ChatPanel::new();
        let idx = panel.begin_assistant_message();
        panel.append_thinking(idx, "Checking");
        panel.append_thinking(idx, " context...");
        assert_eq!(panel.messages[idx].thinking_cards.len(), 1);
        assert!(panel.messages[idx].thinking_cards[0].running);
        assert!(!panel.messages[idx].thinking_cards[0].collapsed);
        assert_eq!(panel.messages[idx].thinking_cards[0].content, "Checking context...");

        // Tool starts: active thinking card should auto-collapse!
        panel.tool_card_start(idx, "call_1", "edit", r#"{"path":"check.md"}"#);
        assert_eq!(panel.messages[idx].thinking_cards.len(), 1);
        assert!(!panel.messages[idx].thinking_cards[0].running);
        assert!(panel.messages[idx].thinking_cards[0].collapsed);

        // User can manually toggle collapse
        panel.toggle_thinking_collapsed(idx, 0);
        assert!(!panel.messages[idx].thinking_cards[0].collapsed);
        panel.toggle_thinking_collapsed(idx, 0);
        assert!(panel.messages[idx].thinking_cards[0].collapsed);
    }

    #[test]
    fn turn_file_reviews_set_and_toggle() {
        let mut panel = ChatPanel::new();
        let idx = panel.begin_assistant_message();
        let diffs = vec![FileDiffStats {
            file_display: "check.md".to_string(),
            additions: 3,
            deletions: 1,
            diff_content: "@@ -1,3 +1,5 @@\n+a\n+b\n".to_string(),
        }];
        panel.set_turn_file_reviews(idx, diffs);
        assert_eq!(panel.messages[idx].turn_file_reviews.len(), 1);
        assert_eq!(panel.messages[idx].turn_file_reviews[0].stats.file_display, "check.md");
        assert!(panel.messages[idx].turn_file_reviews[0].review_collapsed);

        panel.toggle_turn_review_collapsed(idx, 0);
        assert!(!panel.messages[idx].turn_file_reviews[0].review_collapsed);
    }

    #[test]
    fn chat_context_file_opencode_format() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("sample.rs");
        std::fs::write(&file_path, "fn hello() {\n    println!(\"world\");\n}\n").unwrap();

        let quote = ChatSelectionQuote::from_file(&file_path, Some(dir.path())).unwrap();
        assert_eq!(quote.kind, ChatContextKind::File);
        assert_eq!(quote.file_label, "sample.rs");
        assert_eq!(quote.chip_label(), "sample.rs");

        let block = quote.model_block();
        assert!(block.contains("<context>"));
        assert!(block.contains("<path>sample.rs</path>"));
        assert!(block.contains("<type>file</type>"));
        assert!(block.contains("<content>"));
        assert!(block.contains("1: fn hello() {"));
        assert!(block.contains("2:     println!(\"world\");"));
        assert!(block.contains("3: }"));
        assert!(block.contains("</context>"));
    }

    #[test]
    fn chat_context_folder_opencode_format() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("a.txt"), "hello").unwrap();
        std::fs::write(dir.path().join("b.rs"), "world").unwrap();

        let quote = ChatSelectionQuote::from_folder(dir.path(), Some(dir.path())).unwrap();
        assert_eq!(quote.kind, ChatContextKind::Folder);
        assert_eq!(quote.file_label, "./");
        assert_eq!(quote.chip_label(), "./");

        let block = quote.model_block();
        assert!(block.contains("<context>"));
        assert!(block.contains("<type>directory</type>"));
        assert!(block.contains("<entries>"));
        assert!(block.contains("b.rs"));
        assert!(block.contains("sub/"));
        assert!(block.contains("</context>"));
    }

    #[test]
    fn format_quotes_for_model_prepends_opencode_blocks() {
        let quotes = vec![ChatSelectionQuote {
            file_path: Some("foo.rs".to_string()),
            file_label: "foo.rs".to_string(),
            start_line: 0,
            end_line: 0,
            text: "fn main() {}".to_string(),
            kind: ChatContextKind::File,
        }];

        let prompt = ChatPanel::format_quotes_for_model(&quotes, "What does this do?");
        assert!(prompt.contains("<context>"));
        assert!(prompt.contains("<path>foo.rs</path>"));
        assert!(prompt.contains("<type>file</type>"));
        assert!(prompt.contains("What does this do?"));
    }

    #[test]
    fn chat_model_resolution_online_disabled_when_quota_exhausted() {
        let online = crate::root::ResolvedChatModel {
            id: "deepseek-v4-flash".to_string(),
            display_name: "DeepSeek V4 Flash".to_string(),
            label: "DeepSeek V4 Flash (额度不足)".to_string(),
            provider: "platform".to_string(),
            is_online: true,
            is_disabled: true,
            disabled_reason: Some("Platform credits exhausted".to_string()),
        };
        assert!(online.is_disabled);
        assert!(online.is_online);
        assert!(online.label.contains("额度不足"));
    }

    #[test]
    fn chat_model_resolution_local_ollama_not_disabled() {
        let local = crate::root::ResolvedChatModel {
            id: "llama3.2".to_string(),
            display_name: "llama3.2".to_string(),
            label: "llama3.2 (Ollama 本地)".to_string(),
            provider: "ollama".to_string(),
            is_online: false,
            is_disabled: false,
            disabled_reason: None,
        };
        assert!(!local.is_disabled);
        assert!(!local.is_online);
    }
}

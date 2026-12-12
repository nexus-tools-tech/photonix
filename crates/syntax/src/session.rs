//! Document highlight sessions (plan Kate §3.2).
//!
//! A session keeps the document's rope text and parse tree alive on the
//! worker so edits re-parse **only the edited region** via exact
//! `InputEdit`s captured by `Buffer::apply` — no viewport re-concatenation,
//! no zero-filled positions, and scrolling an already-parsed document costs
//! zero parse work. Sessions are capped at small documents (`HL_SESSION_MAX_BYTES`
//! on the caller side); larger documents keep the legacy viewport pipeline.

use std::collections::HashMap;
use std::sync::mpsc;

use photonix_core::{LanguageHint, TsInputEdit};
use ropey::Rope;

use crate::highlighter::{HighlightSpan, SyntaxDocumentCache, SyntaxEdit};

pub type SessionReply = (u64, u64, Vec<HighlightSpan>);

/// True when `language` has a built-in tree-sitter grammar and thus benefits
/// from persistent document sessions (plan Kate §3.2).
pub fn builtin_session_language(language: LanguageHint) -> bool {
    crate::highlighter::builtin_lang_assets(language).is_some()
}

/// Worker-bound session message.
pub enum SessionMsg {
    Attach {
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: Rope,
        version: u64,
        generation: u64,
        reply: mpsc::Sender<SessionReply>,
    },
    Apply {
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: Rope,
        /// Exact byte+point edits since the last applied job.
        edits: Vec<TsInputEdit>,
        /// True when the journal overflowed — full re-parse instead of incremental.
        full: bool,
        version: u64,
        generation: u64,
        reply: mpsc::Sender<SessionReply>,
    },
    Drop {
        doc: u64,
    },
}

struct DocSession {
    language: LanguageHint,
    cache: SyntaxDocumentCache,
    custom_keywords: Option<Vec<String>>,
    text: String,
    has_tree: bool,
    /// Spans from the most recent parse — returned verbatim when an apply
    /// carries no edits (styled-through guarantee, plan Kate §3.2).
    last_spans: Vec<HighlightSpan>,
}

impl DocSession {
    fn new(language: LanguageHint, custom_keywords: Option<Vec<String>>, rope: &Rope) -> Self {
        Self {
            language,
            cache: SyntaxDocumentCache::new(language),
            custom_keywords,
            text: rope.to_string(),
            has_tree: false,
            last_spans: Vec::new(),
        }
    }

    fn attach(&mut self, rope: &Rope) -> Vec<HighlightSpan> {
        self.text = rope.to_string();
        self.cache.parse_full(&self.text, self.cache.version.wrapping_add(1));
        self.has_tree = true;
        let spans = self.cache.highlight_range(
            &self.text,
            0..self.text.len(),
            self.custom_keywords.as_deref(),
        );
        self.last_spans = spans.clone();
        spans
    }

    fn apply(&mut self, rope: &Rope, edits: &[TsInputEdit], full: bool) -> Vec<HighlightSpan> {
        // Styled-through fast path: no edits since the last applied job means
        // the persisted tree and its spans are still exact — zero parse work
        // (`highlight_second_pass_zero_reparse` anchor, plan Kate §3.2).
        if !full && edits.is_empty() && self.has_tree {
            return self.last_spans.clone();
        }
        let new_text = rope.to_string();
        let next_ver = self.cache.version.wrapping_add(1);
        if full || !self.has_tree {
            self.text = new_text;
            self.cache.parse_full(&self.text, next_ver);
            self.has_tree = true;
        } else {
            for edit in edits {
                self.cache.apply_edit(&SyntaxEdit {
                    start_byte: edit.start_byte,
                    old_end_byte: edit.old_end_byte,
                    new_end_byte: edit.new_end_byte,
                    start_line: edit.start_point.row as usize,
                    start_col_byte: edit.start_point.col as usize,
                    old_end_line: edit.old_end_point.row as usize,
                    old_end_col_byte: edit.old_end_point.col as usize,
                    new_end_line: edit.new_end_point.row as usize,
                    new_end_col_byte: edit.new_end_point.col as usize,
                });
            }
            self.text = new_text;
            self.cache.reparse(&self.text, next_ver);
            self.has_tree = true;
        }
        let spans = self.cache.highlight_range(
            &self.text,
            0..self.text.len(),
            self.custom_keywords.as_deref(),
        );
        self.last_spans = spans.clone();
        spans
    }
}

/// Extend the shared worker with session handling.
pub(crate) struct SessionHub {
    pub(crate) tx: mpsc::Sender<SessionMsg>,
    _thread: std::thread::JoinHandle<()>,
}

impl SessionHub {
    pub(crate) fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<SessionMsg>();
        let thread = std::thread::Builder::new()
            .name("photonix-hl-session".into())
            .spawn(move || {
                let mut sessions: HashMap<u64, DocSession> = HashMap::new();
                while let Ok(msg) = rx.recv() {
                    match msg {
                        SessionMsg::Attach {
                            doc,
                            language,
                            custom_keywords,
                            rope,
                            version,
                            generation,
                            reply,
                        } => {
                            let mut state = DocSession::new(language, custom_keywords, &rope);
                            let spans = state.attach(&rope);
                            sessions.insert(doc, state);
                            let _ = reply.send((generation, version, spans));
                        }
                        SessionMsg::Apply {
                            doc,
                            language,
                            custom_keywords,
                            rope,
                            edits,
                            full,
                            version,
                            generation,
                            reply,
                        } => {
                            let mut spans = Vec::new();
                            let mut needs_attach = true;
                            if let Some(state) = sessions.get_mut(&doc) {
                                if state.language == language {
                                    spans = state.apply(&rope, &edits, full);
                                    needs_attach = false;
                                }
                            }
                            // Unknown doc / language switch: treat as attach.
                            if needs_attach {
                                let mut state = DocSession::new(language, custom_keywords, &rope);
                                spans = state.attach(&rope);
                                sessions.insert(doc, state);
                            }
                            let _ = reply.send((generation, version, spans));
                        }
                        SessionMsg::Drop { doc } => {
                            sessions.remove(&doc);
                        }
                    }
                }
            })
            .expect("spawn highlight session thread");
        Self {
            tx,
            _thread: thread,
        }
    }

    pub(crate) fn attach(
        &self,
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: Rope,
        version: u64,
        generation: u64,
    ) -> mpsc::Receiver<SessionReply> {
        let (reply_tx, reply_rx) = mpsc::channel();
        let _ = self.tx.send(SessionMsg::Attach {
            doc,
            language,
            custom_keywords,
            rope,
            version,
            generation,
            reply: reply_tx,
        });
        reply_rx
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &self,
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: Rope,
        edits: Vec<TsInputEdit>,
        full: bool,
        version: u64,
        generation: u64,
    ) -> mpsc::Receiver<SessionReply> {
        let (reply_tx, reply_rx) = mpsc::channel();
        let _ = self.tx.send(SessionMsg::Apply {
            doc,
            language,
            custom_keywords,
            rope,
            edits,
            full,
            version,
            generation,
            reply: reply_tx,
        });
        reply_rx
    }

    pub(crate) fn drop_session(&self, doc: u64) {
        let _ = self.tx.send(SessionMsg::Drop { doc });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::{LanguageHint, TsPoint};

    fn rust_code() -> String {
        let mut s = String::new();
        for i in 0..200 {
            s.push_str(&format!("fn f{i}() {{ let s = \"v{i}\"; }}\n"));
        }
        s
    }

    /// Oracle: incremental apply must produce identical spans to a fresh parse.
    #[test]
    fn incremental_apply_matches_fresh_parse() {
        let code = rust_code();
        let rope = Rope::from_str(&code);
        let mut state = DocSession::new(LanguageHint::Rust, None, &rope);
        let fresh = state.attach(&rope);
        assert!(!fresh.is_empty(), "rust session should highlight");

        // Insert a comment block in the middle (multi-byte-safe edit).
        let insert_byte = code.find("f100").expect("anchor");
        let mut edited = code.clone();
        edited.insert_str(insert_byte, "// inserted comment\n");
        let edited_rope = Rope::from_str(&edited);
        // Simulate Buffer::apply capture: points computed from pre/post ropes.
        let old_pt = {
            let row = rope.byte_to_line(insert_byte);
            let col = insert_byte - rope.line_to_byte(row);
            TsPoint {
                row: row as u32,
                col: col as u32,
            }
        };
        let new_end_byte = insert_byte + "// inserted comment\n".len();
        let new_pt = {
            let row = edited_rope.byte_to_line(new_end_byte);
            let col = new_end_byte - edited_rope.line_to_byte(row);
            TsPoint {
                row: row as u32,
                col: col as u32,
            }
        };
        let edits = vec![TsInputEdit {
            start_byte: insert_byte,
            old_end_byte: insert_byte,
            new_end_byte,
            start_point: old_pt,
            old_end_point: old_pt,
            new_end_point: new_pt,
        }];
        let incremental = state.apply(&edited_rope, &edits, false);

        // Fresh parse of the same final text must agree exactly.
        let mut oracle_state = DocSession::new(LanguageHint::Rust, None, &edited_rope);
        let oracle = oracle_state.attach(&edited_rope);
        assert_eq!(incremental.len(), oracle.len(), "span count mismatch");
        for (a, b) in incremental.iter().zip(oracle.iter()) {
            assert_eq!(a.start, b.start, "span start mismatch");
            assert_eq!(a.end, b.end, "span end mismatch");
            assert_eq!(a.capture, b.capture, "capture kind mismatch");
        }
    }

    /// Overflow (`full=true`) must equal a fresh attach too.
    #[test]
    fn full_reparse_matches_attach() {
        let code = rust_code();
        let rope = Rope::from_str(&code);
        let mut state = DocSession::new(LanguageHint::Rust, None, &rope);
        let _ = state.attach(&rope);
        let via_full = state.apply(&rope, &[], true);
        let mut oracle_state = DocSession::new(LanguageHint::Rust, None, &rope);
        let oracle = oracle_state.attach(&rope);
        assert_eq!(via_full.len(), oracle.len());
    }

    // NOTE: parse-counter contract tests (zero-reparse / single-incremental)
    // live in `tests/parse_counter_contract.rs` — global atomics would race
    // with the parallel in-crate unit tests that also parse.
}

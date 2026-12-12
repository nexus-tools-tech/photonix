//! Persistent highlight worker — single background thread reuses Highlighter.
//! Owns both the legacy job channel and the document-session hub (plan Kate §3.2).

use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use photonix_core::LanguageHint;

use crate::highlighter::{HighlightSpan, Highlighter};
use crate::session::{SessionHub, SessionReply};

pub struct HighlightWorker {
    tx: mpsc::Sender<HighlightJob>,
    sessions: SessionHub,
    _thread: JoinHandle<()>,
}

struct HighlightJob {
    text: String,
    language: LanguageHint,
    version: u64,
    generation: u64,
    custom_keywords: Option<Vec<String>>,
    reply: mpsc::Sender<(u64, u64, Vec<HighlightSpan>)>,
}

impl HighlightWorker {
    pub fn global() -> &'static HighlightWorker {
        static WORKER: std::sync::OnceLock<HighlightWorker> = std::sync::OnceLock::new();
        WORKER.get_or_init(HighlightWorker::spawn)
    }

    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<HighlightJob>();
        let thread = thread::spawn(move || {
            let mut highlighter = match Highlighter::new() {
                Ok(h) => Some(h),
                Err(err) => {
                    tracing::error!(
                        target: "syntax",
                        op = "syntax.highlight",
                        phase = "fail",
                        error = %err,
                        "highlighter init failed"
                    );
                    None
                }
            };
            while let Ok(job) = rx.recv() {
                let spans = highlighter
                    .as_mut()
                    .map(|hl| hl.highlight(&job.text, job.language, job.custom_keywords.as_deref()))
                    .unwrap_or_default();
                let _ = job.reply.send((job.generation, job.version, spans));
            }
        });
        Self {
            tx,
            sessions: SessionHub::spawn(),
            _thread: thread,
        }
    }

    pub fn request(
        &self,
        text: String,
        language: LanguageHint,
        version: u64,
        generation: u64,
        custom_keywords: Option<Vec<String>>,
    ) -> mpsc::Receiver<(u64, u64, Vec<HighlightSpan>)> {
        let (reply_tx, reply_rx) = mpsc::channel();
        let _ = self.tx.send(HighlightJob {
            text,
            language,
            version,
            generation,
            custom_keywords,
            reply: reply_tx,
        });
        reply_rx
    }

    // --- Document sessions (plan Kate §3.2) ---

    pub fn session_attach(
        &self,
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: ropey::Rope,
        version: u64,
        generation: u64,
    ) -> mpsc::Receiver<SessionReply> {
        self.sessions
            .attach(doc, language, custom_keywords, rope, version, generation)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn session_apply(
        &self,
        doc: u64,
        language: LanguageHint,
        custom_keywords: Option<Vec<String>>,
        rope: ropey::Rope,
        edits: Vec<photonix_core::TsInputEdit>,
        full: bool,
        version: u64,
        generation: u64,
    ) -> mpsc::Receiver<SessionReply> {
        self.sessions.apply(
            doc,
            language,
            custom_keywords,
            rope,
            edits,
            full,
            version,
            generation,
        )
    }

    pub fn session_drop(&self, doc: u64) {
        self.sessions.drop_session(doc);
    }
}

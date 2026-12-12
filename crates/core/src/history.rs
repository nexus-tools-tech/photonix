use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use parking_lot::Mutex;

use crate::edit_text::EditText;
use crate::transaction::{Transaction, TransactionKind};

const MAX_UNDO_ENTRIES: usize = 500;
const MAX_UNDO_ENTRIES_LARGE: usize = 250;
const MAX_UNDO_ENTRIES_HUGE: usize = 100;
const MAX_SINGLE_INVERSE_CHARS: usize = 64 * 1024;
const MAX_SINGLE_INVERSE_CHARS_LARGE: usize = 32 * 1024;
const MAX_SINGLE_INVERSE_CHARS_HUGE: usize = 8 * 1024;
const MAX_MERGED_TYPING_CHARS: usize = 256;
/// Typing-stream undo budget (plan §6 — continuous typing < 50MB).
pub const MAX_TYPING_UNDO_BYTES: usize = 50 * 1024 * 1024;
/// Single bulk inverse cap for replace_all (plan §6 — 100MB < 1.1× file).
pub const MAX_BULK_INVERSE_BYTES: usize = 110 * 1024 * 1024;
/// Total undo inverse bytes ceiling (plan §6 — alias for typing-stream budget).
pub const MAX_TOTAL_UNDO_BYTES: usize = MAX_TYPING_UNDO_BYTES;

#[derive(Debug, Default)]
pub struct History {
    undo: VecDeque<(Transaction, Transaction)>,
    redo: VecDeque<(Transaction, Transaction)>,
    total_inverse_bytes: usize,
    scale_limit: usize,
    single_inverse_char_limit: usize,
}

/// Shared undo history with lock-free status reads (plan Kate §4 / audit C):
/// `can_undo` / `can_redo` / inverse-bytes are mirrored into atomics after
/// every mutation, so per-keystroke status-bar queries never take the Mutex.
#[derive(Debug)]
pub struct SharedHistory {
    state: Mutex<History>,
    can_undo: AtomicBool,
    can_redo: AtomicBool,
    inverse_bytes: AtomicUsize,
}

impl Default for SharedHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedHistory {
    pub fn new() -> Self {
        let state = History::new();
        Self {
            can_undo: AtomicBool::new(state.can_undo()),
            can_redo: AtomicBool::new(state.can_redo()),
            inverse_bytes: AtomicUsize::new(state.total_inverse_bytes()),
            state: Mutex::new(state),
        }
    }

    fn publish_locked(&self, st: &History) {
        self.can_undo.store(st.can_undo(), Ordering::Relaxed);
        self.can_redo.store(st.can_redo(), Ordering::Relaxed);
        self.inverse_bytes
            .store(st.total_inverse_bytes(), Ordering::Relaxed);
    }

    pub fn push(&self, tx: Transaction, inverse: Transaction) {
        let mut st = self.state.lock();
        st.push(tx, inverse);
        self.publish_locked(&st);
    }

    pub fn pop_undo(&self) -> Option<Transaction> {
        let mut st = self.state.lock();
        let out = st.pop_undo();
        self.publish_locked(&st);
        out
    }

    pub fn pop_redo(&self) -> Option<Transaction> {
        let mut st = self.state.lock();
        let out = st.pop_redo();
        self.publish_locked(&st);
        out
    }

    pub fn clear(&self) {
        let mut st = self.state.lock();
        st.clear();
        self.publish_locked(&st);
    }

    pub fn set_scale_limit(&self, entries: usize) {
        let mut st = self.state.lock();
        st.set_scale_limit(entries);
        self.publish_locked(&st);
    }

    pub fn set_single_inverse_char_limit(&self, chars: usize) {
        self.state.lock().set_single_inverse_char_limit(chars);
    }

    /// Lock-free (plan Kate §4).
    pub fn can_undo(&self) -> bool {
        self.can_undo.load(Ordering::Relaxed)
    }

    /// Lock-free (plan Kate §4).
    pub fn can_redo(&self) -> bool {
        self.can_redo.load(Ordering::Relaxed)
    }

    /// Lock-free (plan Kate §4).
    pub fn total_inverse_bytes(&self) -> usize {
        self.inverse_bytes.load(Ordering::Relaxed)
    }
}

impl History {
    pub fn new() -> Self {
        Self {
            scale_limit: MAX_UNDO_ENTRIES,
            single_inverse_char_limit: MAX_SINGLE_INVERSE_CHARS,
            ..Self::default()
        }
    }

    pub fn set_single_inverse_char_limit(&mut self, chars: usize) {
        self.single_inverse_char_limit = chars.max(1024);
    }

    pub fn single_inverse_char_limit(&self) -> usize {
        self.single_inverse_char_limit
    }

    pub fn set_scale_limit(&mut self, entries: usize) {
        self.scale_limit = entries.clamp(50, MAX_UNDO_ENTRIES);
        self.enforce_limits();
    }

    pub fn total_inverse_bytes(&self) -> usize {
        self.total_inverse_bytes
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.total_inverse_bytes = 0;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn push(&mut self, tx: Transaction, mut inverse: Transaction) {
        normalize_inverse_for_push(&mut inverse);
        let inverse_bytes = inverse_byte_size(&inverse);
        if should_merge_typing(&tx, &inverse) {
            if let Some((last_tx, last_inv)) = self.undo.back_mut() {
                let contiguous = last_tx.edits.last().is_some_and(|e| {
                    e.range.start + e.new_text.char_count() == tx.edits[0].range.start
                });
                let merged_chars = last_tx
                    .edits
                    .last()
                    .map(|e| e.new_text.char_count())
                    .unwrap_or(0)
                    + tx.edits[0].new_text.char_count();
                if contiguous && merged_chars <= MAX_MERGED_TYPING_CHARS {
                    merge_typing_pair(last_tx, last_inv, &tx, &inverse);
                    self.redo.clear();
                    return;
                }
            }
        }
        self.undo.push_back((tx, inverse));
        self.total_inverse_bytes += inverse_bytes;
        self.enforce_limits();
        self.redo.clear();
    }

    fn enforce_limits(&mut self) {
        while self.undo.len() > self.scale_limit {
            if let Some((_, inv)) = self.undo.pop_front() {
                self.total_inverse_bytes = self
                    .total_inverse_bytes
                    .saturating_sub(inverse_byte_size(&inv));
            }
        }
        while self.total_inverse_bytes > MAX_TYPING_UNDO_BYTES {
            if self.undo.len() <= 1 {
                let last_bytes = self
                    .undo
                    .back()
                    .map(|(_, inv)| inverse_byte_size(inv))
                    .unwrap_or(0);
                if last_bytes <= MAX_BULK_INVERSE_BYTES {
                    break;
                }
            }
            if let Some((_, inv)) = self.undo.pop_front() {
                self.total_inverse_bytes = self
                    .total_inverse_bytes
                    .saturating_sub(inverse_byte_size(&inv));
            } else {
                break;
            }
        }
    }

    pub fn pop_undo(&mut self) -> Option<Transaction> {
        self.undo.pop_back().map(|(tx, inverse)| {
            self.total_inverse_bytes = self
                .total_inverse_bytes
                .saturating_sub(inverse_byte_size(&inverse));
            self.redo.push_back((inverse.clone(), tx));
            inverse
        })
    }

    pub fn pop_redo(&mut self) -> Option<Transaction> {
        self.redo.pop_back().map(|(tx, inverse)| {
            self.total_inverse_bytes += inverse_byte_size(&inverse);
            self.undo.push_back((inverse.clone(), tx.clone()));
            self.enforce_limits();
            inverse
        })
    }
}

fn inverse_byte_size(tx: &Transaction) -> usize {
    let bytes: usize = tx.edits.iter().map(|e| e.new_text.byte_len()).sum();
    bytes
}

fn normalize_inverse_for_push(inverse: &mut Transaction) {
    for edit in &mut inverse.edits {
        edit.new_text.ensure_chunked();
    }
}

pub fn undo_limit_for_scale(is_large: bool, is_huge: bool) -> usize {
    if is_huge {
        MAX_UNDO_ENTRIES_HUGE
    } else if is_large {
        MAX_UNDO_ENTRIES_LARGE
    } else {
        MAX_UNDO_ENTRIES
    }
}

pub fn single_inverse_char_limit_for_scale(is_large: bool, is_huge: bool) -> usize {
    if is_huge {
        MAX_SINGLE_INVERSE_CHARS_HUGE
    } else if is_large {
        MAX_SINGLE_INVERSE_CHARS_LARGE
    } else {
        MAX_SINGLE_INVERSE_CHARS
    }
}

fn should_merge_typing(tx: &Transaction, inverse: &Transaction) -> bool {
    tx.kind == TransactionKind::User
        && inverse.kind == TransactionKind::User
        && tx.edits.len() == 1
        && inverse.edits.len() == 1
        && tx.edits[0].new_text.char_count() <= 1
        && inverse.edits[0].new_text.is_empty()
}

fn merge_typing_pair(
    last_tx: &mut Transaction,
    last_inv: &mut Transaction,
    tx: &Transaction,
    inverse: &Transaction,
) {
    let last_edit = last_tx.edits.last_mut().expect("merge typing");
    let new_edit = &tx.edits[0];
    merge_edit_text(&mut last_edit.new_text, &new_edit.new_text);
    // Keep the forward range empty (start..start): it is a pure insertion, so
    // redo must not remove anything before re-inserting the merged text. The
    // old code advanced range.end each merge, making redo delete unrelated
    // characters between the two cursors.

    // The inverse of the merged insertion is one deletion spanning the whole
    // merged run: keep the original start and extend the end. The old code
    // moved the start forward each time, eventually producing a reversed
    // range (`new_start..old_end`) that panicked in ropey::Rope::remove when
    // undo was invoked.
    let inv_edit = &inverse.edits[0];
    last_inv.edits[0].range.end = inv_edit.range.end;
}

fn merge_edit_text(dst: &mut EditText, src: &EditText) {
    dst.append_edit(src);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::edit_text::EditText;
    use crate::transaction::{Edit, Transaction, TransactionKind};

    #[test]
    fn large_inverse_stored_as_chunk_and_undoable() {
        let mut history = History::new();
        history.set_single_inverse_char_limit(1500);
        let forward = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 0..2000,
                new_text: EditText::empty(),
            }],
        };
        let inverse = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 0..0,
                new_text: EditText::from_text(&"x".repeat(2000)),
            }],
        };
        history.push(forward, inverse);
        assert!(history.can_undo());
        let undo = history.pop_undo().expect("undo");
        assert!(undo.edits[0].new_text.byte_len() >= 2000);
    }

    #[test]
    fn allows_inverse_within_char_limit() {
        let mut history = History::new();
        history.set_single_inverse_char_limit(1500);
        let forward = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 0..20,
                new_text: EditText::empty(),
            }],
        };
        let inverse = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 0..0,
                new_text: EditText::from_text(&"x".repeat(20)),
            }],
        };
        history.push(forward, inverse);
        assert!(history.can_undo());
    }

    #[test]
    fn apply_large_delete_remains_undoable_via_chunk() {
        let mut buf = Buffer::from_text(&"x".repeat(2000));
        buf.set_single_inverse_char_limit(1500);
        let tx = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 0..2000,
                new_text: EditText::empty(),
            }],
        };
        buf.apply(tx).unwrap();
        assert!(buf.can_undo());
    }

    #[test]
    fn bulk_inverse_retained_under_110mb_cap() {
        let mut history = History::new();
        let forward = Transaction {
            kind: TransactionKind::User,
            label: Some("replace_all".into()),
            edits: vec![Edit {
                range: 0..100,
                new_text: EditText::empty(),
            }],
        };
        let inverse = Transaction {
            kind: TransactionKind::User,
            label: Some("inverse".into()),
            edits: vec![Edit {
                range: 0..0,
                new_text: EditText::from_text(&"x".repeat(55 * 1024 * 1024)),
            }],
        };
        history.push(forward, inverse);
        assert!(history.can_undo());
        assert!(history.total_inverse_bytes() <= 110 * 1024 * 1024);
    }
}

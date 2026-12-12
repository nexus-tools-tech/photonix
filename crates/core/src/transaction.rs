//! Line and text edit payloads.

use std::ops::Range;

use crate::edit_text::EditText;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionKind {
    User,
    Ai,
    Transform,
}

#[derive(Debug, Clone)]
pub struct Edit {
    pub range: Range<usize>,
    pub new_text: EditText,
}

#[derive(Debug, Clone)]
pub struct Transaction {
    pub kind: TransactionKind,
    pub label: Option<String>,
    pub edits: Vec<Edit>,
}

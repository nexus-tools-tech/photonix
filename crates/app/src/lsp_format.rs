//! Convert LSP `textDocument/formatting` edits into a buffer transaction.

use photonix_core::{
    diff_buffer_to_transaction, Buffer, Edit, EditText, Transaction, TransactionKind,
};
use photonix_lsp::LspFormatEdit;

pub fn transaction_from_format_edits(buffer: &Buffer, edits: &[LspFormatEdit]) -> Transaction {
    if edits.is_empty() {
        return Transaction {
            kind: TransactionKind::Transform,
            label: Some("lsp.format".into()),
            edits: Vec::new(),
        };
    }
    if edits.len() == 1 {
        let e = &edits[0];
        let whole = e.start_line == 0
            && e.start_character == 0
            && e.end_line >= buffer.line_count().saturating_sub(1);
        if whole {
            return diff_buffer_to_transaction(buffer, &e.new_text, "lsp.format");
        }
    }
    let mut mapped = Vec::with_capacity(edits.len());
    for e in edits.iter().rev() {
        let start = buffer.char_offset_for_lsp_position(e.start_line, e.start_character);
        let end = buffer.char_offset_for_lsp_position(e.end_line, e.end_character);
        let start = start.min(buffer.len());
        let end = end.min(buffer.len()).max(start);
        mapped.push(Edit {
            range: start..end,
            new_text: EditText::from_text(&e.new_text),
        });
    }
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("lsp.format".into()),
        edits: mapped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_document_uses_diff() {
        let buf = Buffer::from_text("a\nb\n");
        let tx = transaction_from_format_edits(
            &buf,
            &[LspFormatEdit {
                start_line: 0,
                start_character: 0,
                end_line: 2,
                end_character: 0,
                new_text: "a\nb\nc\n".into(),
            }],
        );
        assert!(!tx.edits.is_empty());
    }

    #[test]
    fn ranged_edits_map_to_char_offsets() {
        let buf = Buffer::from_text("hello world");
        let tx = transaction_from_format_edits(
            &buf,
            &[LspFormatEdit {
                start_line: 0,
                start_character: 6,
                end_line: 0,
                end_character: 11,
                new_text: "photonix".into(),
            }],
        );
        assert_eq!(tx.edits.len(), 1);
        assert_eq!(tx.edits[0].range.start, 6);
        assert_eq!(tx.edits[0].new_text.as_str(), "photonix");
    }
}

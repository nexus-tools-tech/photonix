//! Text buffer, selections, and transactions.

mod action_duration;
mod diff;
mod edit_text;
mod bracket;
mod buffer;
mod dirty_lines;
mod encoding;
mod hex_view;
mod history;
mod line_arc_cache;
mod line_meta_index;
mod line_ops;
mod selection;
mod transaction;
mod transform;

pub use action_duration::ActionDuration;
pub use bracket::{bracket_char_range, matching_bracket, select_between_brackets};
pub use dirty_lines::DirtyLineTracker;
pub use line_meta_index::{LineMeta, LineMetaIndex};
pub use diff::{
    diff_buffer_lines_to_transaction, diff_buffer_lines_to_transaction_refs,
    diff_buffer_to_transaction, diff_text_to_edits,
    diff_text_to_transaction,
};
pub use edit_text::EditText;
pub use buffer::{
    ApplyError, Buffer, BufferMeta, Eol, LanguageHint, LspTextEdit, PreparedTransaction,
    TsInputEdit, TsPoint,
};
pub use encoding::{
    decode_to_string, decode_with_encoding, detect, detect_with_confidence, encode,
    encode_without_bom, encoding_from_label, encoding_label, encoding_probe_sample,
    StreamDecoder, Encoding, EncodingConfidence, EncodingDetection, EncodingError,
};
pub use hex_view::{
    detect_utf16_without_bom, format_hex_dump_window, is_probably_binary,
    is_valid_utf16_text_sample, read_hex_bytes_from_path, HEX_VIEW_MAX_BYTES,
    HEX_VIEWPORT_WINDOW_LINES,
};
pub use history::{
    History, MAX_BULK_INVERSE_BYTES, MAX_TOTAL_UNDO_BYTES, MAX_TYPING_UNDO_BYTES,
    single_inverse_char_limit_for_scale, undo_limit_for_scale,
};
pub use line_ops::{
    delete_empty_lines, delete_empty_lines_on_buffer, delete_lines, delete_lines_on_buffer,
    duplicate_line, duplicate_line_on_buffer, extract_lines, extract_lines_from_buffer,
    merge_lines, merge_lines_on_buffer, move_line_down, move_line_down_on_buffer, move_line_up,
    move_line_up_on_buffer, split_at_selections, split_line, split_line_on_buffer,
};
pub use selection::{Selection, SelectionSet};
pub use transaction::{Edit, Transaction, TransactionKind};
pub use transform::{
    dedupe_lines, dedupe_lines_from_buffer, normalize_eol, normalize_eol_from_buffer, sort_lines,
    sort_lines_from_buffer, spaces_to_tabs, spaces_to_tabs_from_buffer, tabs_to_spaces,
    tabs_to_spaces_from_buffer, to_lowercase_range, to_titlecase_range, to_uppercase_range,
    transform_case, transform_case_from_buffer, trim_lines, trim_lines_from_buffer, CaseMode,
};

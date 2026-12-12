//! Buffer and workspace search.

mod buffer;
mod offset;
mod options;
mod session;
pub mod symbol_index;
mod workspace;

pub use buffer::{
    count_matches, count_matches_limited, find_all_line_matches, find_all_line_matches_limited,
    find_in_buffer, find_matches, find_matches_limited, find_next_match, replace_in_buffer,
    replace_in_text, replace_one_at, FindMatch, FindOptions, ReplaceMode,
};
pub use offset::{
    byte_to_char_offset, char_range_to_byte, char_to_byte_offset, line_column_at_byte,
};
pub use options::{
    effective_query, unescape_extended, SearchMode, SearchOptions, SearchScope, WorkspaceFileScope,
    MAX_QUERY_LEN,
};
pub use session::{
    FileMatchGroup, LineMatch, MatchId, MatchSource, SearchProgress, SearchSession, SearchSummary,
    SessionId,
};
pub use symbol_index::WorkspaceSymbolIndex;
pub use workspace::{
    collect_workspace_files, parse_glob_list, search_single_workspace_file, search_workspace_files,
    search_workspace_files_with_overrides, workspace_relative_path, DEFAULT_MAX_MATCHES,
    MAX_FILE_BYTES,
};

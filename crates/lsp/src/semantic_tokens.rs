//! Semantic tokens decoder conforming to the Language Server Protocol specification.
//!
//! LSP transmits semantic tokens as an integer stream of 5-tuples:
//! `[deltaLine, deltaStartChar, length, tokenType, tokenModifiers]`.
//! This module decodes the relative deltas into absolute document coordinates.

use serde::{Deserialize, Serialize};

/// Standard token types defined in the LSP specification.
pub const STANDARD_TOKEN_TYPES: &[&str] = &[
    "type",          // 0
    "class",         // 1
    "enum",          // 2
    "interface",     // 3
    "struct",        // 4
    "typeParameter", // 5
    "parameter",     // 6
    "variable",      // 7
    "property",      // 8
    "enumMember",    // 9
    "event",         // 10
    "function",      // 11
    "method",        // 12
    "macro",         // 13
    "keyword",       // 14
    "modifier",      // 15
    "comment",       // 16
    "string",        // 17
    "number",        // 18
    "regexp",        // 19
    "operator",      // 20
    "decorator",     // 21
];

/// Standard token modifiers defined in the LSP specification.
pub const MODIFIER_DECLARATION: u32 = 1 << 0;
pub const MODIFIER_DEFINITION: u32 = 1 << 1;
pub const MODIFIER_READONLY: u32 = 1 << 2;
pub const MODIFIER_STATIC: u32 = 1 << 3;
pub const MODIFIER_DEPRECATED: u32 = 1 << 4;
pub const MODIFIER_ABSTRACT: u32 = 1 << 5;
pub const MODIFIER_ASYNC: u32 = 1 << 6;
pub const MODIFIER_MODIFICATION: u32 = 1 << 7;
pub const MODIFIER_DOCUMENTATION: u32 = 1 << 8;
pub const MODIFIER_DEFAULT_LIBRARY: u32 = 1 << 9;

/// The semantic tokens legend describing token types and modifiers supported by the LSP server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticTokensLegend {
    pub token_types: Vec<String>,
    pub token_modifiers: Vec<String>,
}

/// A single decoded semantic token with absolute position coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedSemanticToken {
    /// 0-based document line.
    pub line: usize,
    /// 0-based UTF-16 character column offset in line.
    pub start_col: usize,
    /// Length in UTF-16 code units.
    pub length: usize,
    /// Index into token types legend.
    pub token_type_index: u32,
    /// Bitset of token modifiers.
    pub modifiers: u32,
}

impl DecodedSemanticToken {
    /// Check if this token carries the `deprecated` modifier.
    pub fn is_deprecated(&self) -> bool {
        (self.modifiers & MODIFIER_DEPRECATED) != 0
    }

    /// Check if this token carries the `readonly` modifier.
    pub fn is_readonly(&self) -> bool {
        (self.modifiers & MODIFIER_READONLY) != 0
    }

    /// Check if this token is a definition or declaration.
    pub fn is_definition(&self) -> bool {
        (self.modifiers & (MODIFIER_DECLARATION | MODIFIER_DEFINITION)) != 0
    }

    /// Return the standard token type name if within standard range.
    pub fn standard_type_name(&self) -> Option<&'static str> {
        STANDARD_TOKEN_TYPES.get(self.token_type_index as usize).copied()
    }
}

/// Decodes the 5-tuple integer stream from an LSP `textDocument/semanticTokens` response.
pub fn decode_semantic_tokens(data: &[u32]) -> Vec<DecodedSemanticToken> {
    let mut tokens = Vec::with_capacity(data.len() / 5);
    let mut current_line = 0usize;
    let mut current_char = 0usize;

    for chunk in data.chunks_exact(5) {
        let delta_line = chunk[0] as usize;
        let delta_start_char = chunk[1] as usize;
        let length = chunk[2] as usize;
        let token_type_index = chunk[3];
        let modifiers = chunk[4];

        if delta_line > 0 {
            current_line += delta_line;
            current_char = delta_start_char;
        } else {
            current_char += delta_start_char;
        }

        tokens.push(DecodedSemanticToken {
            line: current_line,
            start_col: current_char,
            length,
            token_type_index,
            modifiers,
        });
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_empty_tokens() {
        assert!(decode_semantic_tokens(&[]).is_empty());
    }

    #[test]
    fn test_decode_single_line_tokens() {
        // Line 2, col 5, len 3, type 11 (function), mod 0
        // Line 2, col 12 (+7), len 4, type 6 (parameter), mod 4 (readonly)
        let data = vec![
            2, 5, 3, 11, 0,
            0, 7, 4, 6, 4,
        ];
        let tokens = decode_semantic_tokens(&data);
        assert_eq!(tokens.len(), 2);

        assert_eq!(tokens[0].line, 2);
        assert_eq!(tokens[0].start_col, 5);
        assert_eq!(tokens[0].length, 3);
        assert_eq!(tokens[0].token_type_index, 11);
        assert_eq!(tokens[0].standard_type_name(), Some("function"));
        assert!(!tokens[0].is_readonly());

        assert_eq!(tokens[1].line, 2);
        assert_eq!(tokens[1].start_col, 12);
        assert_eq!(tokens[1].length, 4);
        assert_eq!(tokens[1].token_type_index, 6);
        assert_eq!(tokens[1].standard_type_name(), Some("parameter"));
        assert!(tokens[1].is_readonly());
    }

    #[test]
    fn test_decode_multi_line_tokens() {
        // Line 0, col 0, len 2, type 14 (keyword), mod 0
        // Line 1 (+1), col 4, len 5, type 11 (function), mod 16 (deprecated)
        let data = vec![
            0, 0, 2, 14, 0,
            1, 4, 5, 11, 16,
        ];
        let tokens = decode_semantic_tokens(&data);
        assert_eq!(tokens.len(), 2);

        assert_eq!(tokens[0].line, 0);
        assert_eq!(tokens[0].start_col, 0);

        assert_eq!(tokens[1].line, 1);
        assert_eq!(tokens[1].start_col, 4);
        assert_eq!(tokens[1].length, 5);
        assert!(tokens[1].is_deprecated());
    }
}

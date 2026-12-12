//! Serialize [`EditText`] into LSP JSON without an intermediate full `String` copy.

use std::fmt;

use photonix_core::EditText;
use serde::ser::{Serialize, Serializer};

/// Max payload per `textDocument/didChange` edit; larger inserts are split (see `lsp_panel`).
pub const LSP_SYNC_TEXT_CAP_BYTES: usize = 1024 * 1024;

pub struct LspEditText<'a>(pub &'a EditText);

impl Serialize for LspEditText<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self.0 {
            EditText::Inline(s) => serializer.serialize_str(s),
            EditText::Chunk(r) => {
                struct RopeDisplay<'a>(&'a ropey::Rope);
                impl fmt::Display for RopeDisplay<'_> {
                    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        for chunk in self.0.chunks() {
                            f.write_str(chunk)?;
                        }
                        Ok(())
                    }
                }
                serializer.collect_str(&RopeDisplay(r))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chunk_payload_serializes_without_append_to_string() {
        let payload = EditText::from_text(&"x".repeat(80_000));
        let value = json!({ "text": LspEditText(&payload) });
        let body = serde_json::to_string(&value).unwrap();
        assert!(body.contains(&"x".repeat(80_000)));
    }
}

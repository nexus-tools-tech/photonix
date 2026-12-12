#!/usr/bin/env bash
set -euo pipefail
file="crates/lsp/src/text_edit.rs"
awk '
  /^#\[cfg\(test\)\]/ { in_test=1; next }
  /^fn byte_offset_to_position/ {
    if (!in_test) { print "production byte_offset_to_position forbidden"; exit 1 }
  }
  /^mod tests/ { in_test=1 }
' "$file"
if rg 'byte_offset_to_position' crates/lsp/src -g '*.rs' --glob '!**/text_edit.rs' -q; then
  echo "byte_offset_to_position referenced outside text_edit.rs"
  exit 1
fi
echo "LSP dead-code guard OK"
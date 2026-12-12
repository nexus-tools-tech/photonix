#!/usr/bin/env bash
# Guard: chunks_to_string must not appear outside cfg(test) (plan Phase 2 / P3 cleanup).
set -euo pipefail
if rg 'chunks_to_string' crates --glob '*.rs' -g '!**/text_bridge.rs' -q; then
  echo "chunks_to_string referenced outside text_bridge.rs"
  rg 'chunks_to_string' crates --glob '*.rs' -g '!**/text_bridge.rs'
  exit 1
fi
if rg 'pub fn chunks_to_string' crates/app/src/editor/text_bridge.rs -q; then
  if ! rg '#\[cfg\(test\)\]' crates/app/src/editor/text_bridge.rs -A1 | rg -q 'chunks_to_string'; then
    echo "chunks_to_string must be cfg(test) only in text_bridge.rs"
    exit 1
  fi
fi
if rg 'chunks_to_string' crates/app/src/editor/mod.rs -q; then
  echo "chunks_to_string must not be re-exported from editor::mod"
  exit 1
fi
echo "chunks_to_string guard OK"

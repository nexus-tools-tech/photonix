#!/usr/bin/env bash
# Emit Phase 0 manual-table environment fields (paste into docs/性能基准.md).
set -euo pipefail

echo "=== Phase 0 environment (paste into 性能基准.md) ==="
echo "日期: $(date -Iseconds)"
echo "Git commit: $(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
echo "OS / CPU / RAM: $(uname -srmo 2>/dev/null || uname -a) / $(nproc 2>/dev/null || echo ?) cores"
echo "构建: cargo build -p photonix --release"
echo ""
echo "自动化代理（填「自动化代理」列）:"
echo "  ./scripts/run-phase0-sla-proxy.sh"
echo ""
echo "手工实测（填「手工实测」列）:"
echo "  1. cargo build -p photonix --release"
echo "  2. cargo run -p photonix --release"
echo "  3. 按 docs/性能基准.md 手工清单逐项记录 ms / 通过与否"

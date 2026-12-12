# Emit Phase 0 manual-table environment fields (paste into docs/性能基准.md).
$ErrorActionPreference = "Stop"

Write-Host "=== Phase 0 environment (paste into 性能基准.md) ==="
Write-Host "日期: $(Get-Date -Format o)"
try {
    $commit = git rev-parse --short HEAD 2>$null
} catch {
    $commit = "unknown"
}
Write-Host "Git commit: $commit"
Write-Host "OS / CPU / RAM: $($env:OS) $([Environment]::OSVersion.Version) / $env:PROCESSOR_IDENTIFIER"
Write-Host "构建: cargo build -p photonix --release"
Write-Host ""
Write-Host "自动化代理（填「自动化代理」列）:"
Write-Host "  ./scripts/run-phase0-sla-proxy.ps1"
Write-Host ""
Write-Host "手工实测（填「手工实测」列）:"
Write-Host "  1. cargo build -p photonix --release"
Write-Host "  2. cargo run -p photonix --release"
Write-Host "  3. 按 docs/性能基准.md 手工清单逐项记录 ms / 通过与否"

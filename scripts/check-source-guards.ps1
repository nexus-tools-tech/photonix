# Windows ports of the GitHub `bench` job source guards:
#   scripts/check-lsp-dead-code.sh
#   scripts/check-replace-all-text-guard.sh
#   scripts/check-chunks-to-string-guard.sh
$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
    $PSNativeCommandUseErrorActionPreference = $false
}
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

function Get-Matches {
    param(
        [string]$Pattern,
        [string]$Path,
        [string[]]$Include = @("*.rs"),
        [string[]]$Exclude = @()
    )
    $filter = if ($Include.Count -eq 1) { $Include[0] } else { "*.rs" }
    $files = Get-ChildItem -Path $Path -Recurse -File -Filter $filter -ErrorAction SilentlyContinue
    $hits = @()
    foreach ($file in $files) {
        $rel = $file.FullName.Substring($RepoRoot.Length).TrimStart('\', '/') -replace '\\', '/'
        $skip = $false
        foreach ($ex in $Exclude) {
            if ($rel -like $ex -or $file.Name -eq $ex -or $rel.EndsWith($ex)) {
                $skip = $true
                break
            }
        }
        if ($skip) { continue }
        if (Select-String -Path $file.FullName -Pattern $Pattern -Quiet) {
            $hits += $rel
        }
    }
    return $hits
}

# --- LSP dead-code: production byte_offset_to_position is forbidden ----------
$lspFile = Join-Path $RepoRoot "crates/lsp/src/text_edit.rs"
if (-not (Test-Path $lspFile)) {
    Write-Host "missing $lspFile"
    exit 1
}
$inTest = $false
foreach ($line in Get-Content -Path $lspFile -Encoding UTF8) {
    if ($line -match '^#\[cfg\(test\)\]') {
        $inTest = $true
        continue
    }
    if ($line -match '^mod tests') {
        $inTest = $true
    }
    if ($line -match '^fn byte_offset_to_position' -and -not $inTest) {
        Write-Host "production byte_offset_to_position forbidden"
        exit 1
    }
}
$lspHits = Get-Matches -Pattern 'byte_offset_to_position' -Path (Join-Path $RepoRoot "crates/lsp/src") -Exclude @("crates/lsp/src/text_edit.rs")
if ($lspHits.Count -gt 0) {
    Write-Host "byte_offset_to_position referenced outside text_edit.rs"
    $lspHits | ForEach-Object { Write-Host "  $_" }
    exit 1
}
Write-Host "LSP dead-code guard OK"

# --- replace_all_text must stay in buffer.rs and cfg(test) -------------------
$replaceHits = Get-Matches -Pattern 'replace_all_text' -Path (Join-Path $RepoRoot "crates") -Exclude @("crates/core/src/buffer.rs")
if ($replaceHits.Count -gt 0) {
    Write-Host "replace_all_text referenced outside buffer.rs"
    $replaceHits | ForEach-Object { Write-Host "  $_" }
    exit 1
}
$buffer = Join-Path $RepoRoot "crates/core/src/buffer.rs"
if (Select-String -Path $buffer -Pattern '^\s*pub fn replace_all_text' -Quiet) {
    $cfgAdjacent = $false
    $prev = $null
    foreach ($line in Get-Content -Path $buffer -Encoding UTF8) {
        if ($line -match 'replace_all_text' -and $prev -match '#\[cfg\(test\)\]') {
            $cfgAdjacent = $true
            break
        }
        $prev = $line
    }
    if (-not $cfgAdjacent) {
        Write-Host "replace_all_text must be cfg(test) only"
        exit 1
    }
}
Write-Host "replace_all_text guard OK"

# --- chunks_to_string must stay in text_bridge.rs and cfg(test) --------------
$chunkHits = Get-Matches -Pattern 'chunks_to_string' -Path (Join-Path $RepoRoot "crates") -Exclude @("crates/app/src/editor/text_bridge.rs")
if ($chunkHits.Count -gt 0) {
    Write-Host "chunks_to_string referenced outside text_bridge.rs"
    $chunkHits | ForEach-Object { Write-Host "  $_" }
    exit 1
}
$bridge = Join-Path $RepoRoot "crates/app/src/editor/text_bridge.rs"
if (Select-String -Path $bridge -Pattern 'pub fn chunks_to_string' -Quiet) {
    $cfgAdjacent = $false
    $prev = $null
    foreach ($line in Get-Content -Path $bridge -Encoding UTF8) {
        if ($line -match 'chunks_to_string' -and $prev -match '#\[cfg\(test\)\]') {
            $cfgAdjacent = $true
            break
        }
        $prev = $line
    }
    if (-not $cfgAdjacent) {
        Write-Host "chunks_to_string must be cfg(test) only in text_bridge.rs"
        exit 1
    }
}
$modRs = Join-Path $RepoRoot "crates/app/src/editor/mod.rs"
if (Test-Path $modRs) {
    if (Select-String -Path $modRs -Pattern 'chunks_to_string' -Quiet) {
        Write-Host "chunks_to_string must not be re-exported from editor::mod"
        exit 1
    }
}
Write-Host "chunks_to_string guard OK"
Write-Host "source guards passed."

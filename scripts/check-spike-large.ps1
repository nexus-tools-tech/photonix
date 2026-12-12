# Large-file SLA smoke (docs/性能基准.md). Requires PHOTONIX_SPIKE_LARGE=1.
$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
    $PSNativeCommandUseErrorActionPreference = $false
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

$env:PHOTONIX_SPIKE_LARGE = "1"
$env:PHOTONIX_BENCH_LARGE = "1"
$env:PHOTONIX_GPUI_SLA = "1"
# Same as GitHub Actions: 100MB full-load SLA is 5s on CI, 2s only for interactive local runs.
$env:CI = "true"
# Do not reuse target/criterion (or rust-cache) baselines. Relative
# "Performance has regressed" is not the SLA gate; the 5s ceiling is.
$criterionHome = Join-Path $env:TEMP ("photonix-criterion-" + [guid]::NewGuid().ToString("n"))
New-Item -ItemType Directory -Force -Path $criterionHome | Out-Null
$env:CRITERION_HOME = $criterionHome

function Invoke-Cargo {
    param([Parameter(Mandatory = $true)][string[]]$ArgumentList)
    & cargo @ArgumentList
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

# Cargo prints linker chatter on stderr. `2>&1` turns those records into
# terminating NativeCommandError under $ErrorActionPreference=Stop.
function Invoke-CargoLogged {
    param(
        [Parameter(Mandatory = $true)][string]$CommandLine,
        [Parameter(Mandatory = $true)][string]$LogPath
    )
    cmd /c "$CommandLine > `"$LogPath`" 2>&1"
    $code = $LASTEXITCODE
    if (Test-Path $LogPath) {
        Get-Content -Path $LogPath | ForEach-Object { Write-Host $_ }
    }
    if ($code -ne 0) {
        exit $code
    }
}

Write-Host "Running 100MB editor viewport RSS SLA..."
Invoke-Cargo -ArgumentList @(
    "test", "-p", "photonix-app", "--release", "--test", "sla_acceptance",
    "spike_large_editor_viewport_rss_under_2x", "--", "--nocapture", "--test-threads=1"
)

Write-Host "Running 100MB chunked load SLA tests..."
Invoke-Cargo -ArgumentList @(
    "test", "-p", "photonix-app", "--release", "--test", "sla_acceptance",
    "spike_large_100mb", "--", "--nocapture", "--test-threads=1"
)

Write-Host "Running 100MB replace_all undo SLA..."
Invoke-Cargo -ArgumentList @(
    "test", "-p", "photonix-app", "--release", "--test", "sla_acceptance",
    "replace_all_100mb_undo", "--", "--nocapture", "--test-threads=1"
)

Write-Host "Running short-line 100MB RSS SLA..."
Invoke-Cargo -ArgumentList @(
    "test", "-p", "photonix-app", "--release", "--test", "sla_acceptance",
    "spike_large_100mb_short_lines", "--", "--nocapture", "--test-threads=1"
)

Write-Host "Running GPUI viewport shape SLA (proxy)..."
Invoke-Cargo -ArgumentList @(
    "test", "-p", "photonix-app", "--release", "--test", "sla_acceptance",
    "gpui_viewport_shape_60_frames_proxy", "--", "--nocapture", "--test-threads=1"
)
Write-Host "Skipping gpui_cold_start_proxy on Windows (GPU first-window; 400ms is Linux/xvfb)."

Write-Host "Running 100MB bench proxy..."
$out = Join-Path $RepoRoot "bench-large.txt"
# Filter the Criterion function. Do not put `--` before the name — that
# forwards it to the harness and cargo also appends `--bench`, which fails
# with "unexpected argument found".
# 10 samples is enough for the 5s ceiling smoke (100 samples of a ~3s
# load is a 6+ minute hook with no extra SLA signal).
Invoke-CargoLogged -CommandLine "cargo bench -p photonix-app --bench editor_hotpath -- buffer_load_chunked_100mb --sample-size 10" -LogPath $out

$line = Select-String -Path $out -Pattern "^buffer_load_chunked_100mb$" -Context 0,2 |
    ForEach-Object { $_.Context.PostContext | Where-Object { $_ -match "time:" } | Select-Object -First 1 }
if (-not $line) {
    Write-Error "buffer_load_chunked_100mb — no Criterion timing line in $out"
}

$timeLine = [string]$line
if ($timeLine -notmatch '\[([^\]]+)\]') {
    Write-Error "buffer_load_chunked_100mb — no [low mid high] in: $timeLine"
}
$inner = $Matches[1].Trim()
if ($inner.Contains(',')) {
    $mid = $inner.Split(',')[1].Trim()
} else {
    $tokens = @($inner -split '\s+' | Where-Object { $_ })
    if ($tokens.Count -lt 4) {
        Write-Error "buffer_load_chunked_100mb — cannot parse median from: $inner"
    }
    $mid = "$($tokens[2]) $($tokens[3])"
}
$value, $unit = $mid -split '\s+', 2
$ns = switch ($unit) {
    "ns" { [int64][double]$value }
    "us" { [int64]([double]$value * 1000) }
    "µs" { [int64]([double]$value * 1000) }
    "ms" { [int64]([double]$value * 1000000) }
    "s"  { [int64]([double]$value * 1000000000) }
    default { Write-Error "buffer_load_chunked_100mb — unknown time unit: $unit" }
}
if ($ns -gt 5000000000) {
    Write-Error "buffer_load_chunked_100mb median $mid exceeds ceiling (5s)"
}
Write-Host "buffer_load_chunked_100mb: $mid (ceiling 5s) OK"

Write-Host "Large-file SLA smoke passed."

# Local mirror of .github/workflows/ci.yml quality gates.
# Git hooks no longer invoke this script — use only when you want a full local check.
#
# Profiles:
#   commit  — secret-scan, rust workspace tests, ui_smoke, source guards
#   push    — commit + Windows build-matrix + bench compile + 100MB SLA
#   full    — push + 500MB SLA (GitHub ubuntu bench-large; RAM-heavy)
#
# Linux-only / scheduled jobs are documented at the end and are not required
# to go green on a Windows workstation:
#   - criterion timing ceilings (ubuntu `bench` job)
#   - xvfb full sla_acceptance (covered by rust+phase0 on Windows)
#   - linux/macos cross builds
#   - typing-sla (schedule only)
#
# Skip hooks:  $env:PHOTONIX_SKIP_HOOKS = "1"
# Force rerun: $env:PHOTONIX_CI_FORCE = "1"

[CmdletBinding()]
param(
    [ValidateSet("commit", "push", "full")]
    [string]$Profile = "commit",
    [string]$TreeSha = ""
)

$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
    $PSNativeCommandUseErrorActionPreference = $false
}
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot
$HostExe = (Get-Process -Id $PID).Path

$env:CARGO_TERM_COLOR = "always"
# GitHub Actions always sets CI=true. SLA ceilings (e.g. 100MB load ≤5s) key off it.
$env:CI = "true"

function Get-GitDir {
    $dir = (git rev-parse --git-dir).Trim()
    if (-not [System.IO.Path]::IsPathRooted($dir)) {
        $dir = Join-Path $RepoRoot $dir
    }
    return $dir
}

function Get-TreeSha {
    if ($TreeSha) { return $TreeSha.Trim() }
    $sha = (git write-tree).Trim()
    return $sha
}

function Read-Stamp {
    $path = Join-Path (Get-GitDir) "photonix-ci-ok"
    if (-not (Test-Path $path)) { return $null }
    $map = @{}
    foreach ($line in Get-Content $path) {
        if ($line -match '^\s*([^#=]+)=(.*)$') {
            $map[$Matches[1].Trim()] = $Matches[2].Trim()
        }
    }
    return $map
}

function Write-Stamp {
    param([string]$DoneProfile, [string]$Sha)
    $path = Join-Path (Get-GitDir) "photonix-ci-ok"
    $lines = @(
        "profile=$DoneProfile"
        "tree=$Sha"
        "utc=$((Get-Date).ToUniversalTime().ToString('o'))"
    )
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText($path, (($lines -join "`n") + "`n"), $utf8)
}

function Profile-Rank {
    param([string]$Name)
    switch ($Name) {
        "commit" { 1 }
        "push" { 2 }
        "full" { 3 }
        default { 0 }
    }
}

function Invoke-Step {
    param(
        [Parameter(Position = 0)]
        [string]$Name,
        [Parameter(Position = 1)]
        [scriptblock]$Command,
        [Parameter(ValueFromRemainingArguments = $true)]
        [object[]]$ArgumentList
    )
    Write-Host ""
    Write-Host "=== $Name ===" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    if ($ArgumentList -and $ArgumentList.Count -gt 0) {
        & $Command @ArgumentList
    }
    else {
        & $Command
    }
    $code = $LASTEXITCODE
    if ($null -eq $code) { $code = 0 }
    if ($code -ne 0) {
        Write-Host "FAILED: $Name (exit $code)" -ForegroundColor Red
        exit $code
    }
    Write-Host "OK: $Name" -ForegroundColor Green
}

function Invoke-Script {
    param(
        [string]$Name,
        [string]$File,
        [hashtable]$EnvVars = @{}
    )
    $saved = @{}
    foreach ($key in $EnvVars.Keys) {
        $saved[$key] = Get-Item -Path "Env:$key" -ErrorAction SilentlyContinue | ForEach-Object { $_.Value }
        Set-Item -Path "Env:$key" -Value $EnvVars[$key]
    }
    try {
        $full = Join-Path $PSScriptRoot $File
        Invoke-Step $Name {
            param($Exe, $Path)
            & $Exe -NoProfile -ExecutionPolicy Bypass -File $Path
        } $HostExe $full
    }
    finally {
        foreach ($key in $EnvVars.Keys) {
            if ($null -eq $saved[$key]) {
                Remove-Item -Path "Env:$key" -ErrorAction SilentlyContinue
            }
            else {
                Set-Item -Path "Env:$key" -Value $saved[$key]
            }
        }
    }
}

function Assert-Command {
    param([string]$Name, [string]$Hint)
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        Write-Host "missing command: $Name — $Hint" -ForegroundColor Red
        exit 1
    }
}

function Invoke-SecretScan {
    Invoke-Step "secret-scan (GitHub oss-leak-guard)" {
        $pattern = 'execute-api|lambda-url|pbithxqiu7|ofhmsu3r|sentry\.io|ingest\.us\.sentry\.io|nexustools-website-static|s3\.us-east-2\.amazonaws\.com|994899741408|E2Q1NJKAR65EQA|1fced18bd39d|nexustools-sdk|NexusTools-shared|nexustools-commercial|platform_attest|app_attest|nexus_device_attestation|f3e1265c5051b29aaac294bfb2331a04|(TAURI_SIGNING_PRIVATE_KEY|PHOTONIX_UPDATE_SIGNING_KEY|NEXUSTOOLS_CONFIG_KEY)=[A-Za-z0-9+/=_-]{8,}|AKIA[0-9A-Z]{16}|BEGIN (RSA |OPENSSH )?PRIVATE KEY'
        git grep -n -E $pattern -- ':!*.example' ':!.githooks/*' ':!.github/workflows/*' ':!scripts/ci-local.ps1' ':!vendor'
        $code = $LASTEXITCODE
        if ($code -eq 0) {
            Write-Host "secret scan failed" -ForegroundColor Red
            $global:LASTEXITCODE = 1
            return
        }
        if ($code -eq 1) {
            $global:LASTEXITCODE = 0
            return
        }
        $global:LASTEXITCODE = $code
    }
}

function Invoke-CommitChecks {
    Assert-Command "git" "Git is required"
    Assert-Command "cargo" "Rust toolchain is required"

    Invoke-SecretScan
    Invoke-Script "source guards (GitHub bench job)" "check-source-guards.ps1"

    Invoke-Step "cargo fmt --all -- --check" {
        cargo fmt --all -- --check
    }
    Invoke-Step "cargo clippy --workspace --all-targets -D warnings" {
        cargo clippy --workspace --all-targets -- -D warnings
    }

    Invoke-Step "cargo build -p photonix-app --release" {
        cargo build -p photonix-app --release
    }
    Invoke-Step "cargo build -p photonix-update-helper (windows_portable_e2e)" {
        cargo build -p photonix-update-helper
    }
    Invoke-Step "cargo test -p photonix-net-proxy -p photonix-host-api -p photonix-ai -p photonix-logging -p photonix-settings -p photonix-update -p photonix-update-helper -p photonix-core -p photonix-theme -p photonix-search -p photonix-syntax -p photonix-workspace -p photonix-image -p photonix-lsp -p photonix-plugin-host -p photonix-pdf" {
        cargo test -p photonix-net-proxy -p photonix-host-api -p photonix-ai -p photonix-logging -p photonix-settings -p photonix-update -p photonix-update-helper -p photonix-core -p photonix-theme -p photonix-search -p photonix-syntax -p photonix-workspace -p photonix-image -p photonix-lsp -p photonix-plugin-host -p photonix-pdf
    }
    Invoke-Step "cargo test -p photonix-app (lib/bins/integration/ui_smoke)" {
        cargo test -p photonix-app --lib --bins --test integration --test ui_smoke
    }
    Invoke-Step "sla_acceptance (rust job skips)" {
        cargo test -p photonix-app --test sla_acceptance -- --test-threads=1 --skip spike_large --skip gpui_ --skip replace_all_100mb
    }

    Invoke-Script "Phase 0 SLA proxy (release)" "run-phase0-sla-proxy.ps1" @{ PHOTONIX_GPUI_SLA = "1" }

    Invoke-Step "first-screen SLA (release)" {
        cargo test -p photonix-app --release --test sla_acceptance first_screen_preview_within_300ms -- --test-threads=1
    }
    Invoke-Step "i18n parity (photonix-i18n)" {
        cargo test -p photonix-i18n -- --test-threads=1
    }
    Invoke-Script "i18n string scan" "check-i18n-strings.ps1"
}

function Invoke-PushChecks {
    Invoke-Step "cargo build -p photonix --release (build-matrix/windows)" {
        cargo build -p photonix --release
    }
    Invoke-Step "cargo bench -p photonix-core --no-run" {
        cargo bench -p photonix-core --no-run
    }
    Invoke-Step "cargo bench -p photonix-app --no-run" {
        cargo bench -p photonix-app --no-run
    }
    Invoke-Script "large-file SLA smoke (bench-large-windows)" "check-spike-large.ps1"
}

function Invoke-FullChecks {
    Write-Host "500MB SLA matches GitHub ubuntu bench-large — needs a lot of RAM." -ForegroundColor Yellow
    $bash = Get-Command bash -ErrorAction SilentlyContinue
    if (-not $bash) {
        Write-Host "bash not found; cannot run scripts/check-spike-500mb.sh" -ForegroundColor Red
        exit 1
    }
    $scriptPath = Join-Path $RepoRoot "scripts/check-spike-500mb.sh"
    Invoke-Step "500MB large-file SLA" {
        param($Path)
        $env:PHOTONIX_SPIKE_500MB = "1"
        & bash $Path
    } $scriptPath
}

$sha = Get-TreeSha
$wantRank = Profile-Rank $Profile
$stamp = Read-Stamp
$haveRank = 0
if ($env:PHOTONIX_CI_FORCE -ne "1" -and $stamp -and $stamp.tree -eq $sha) {
    $haveRank = Profile-Rank $stamp.profile
}

Write-Host ""
Write-Host "Photonix local CI  profile=$Profile  tree=$sha" -ForegroundColor White
Write-Host "Mirrors GitHub push/PR jobs that can run on this Windows machine." -ForegroundColor DarkGray
if ($haveRank -ge $wantRank) {
    Write-Host "Already passed $Profile for this tree (stamp $($stamp.profile)). Skip with PHOTONIX_CI_FORCE=1 to rerun." -ForegroundColor Green
    exit 0
}

$start = Get-Date
if ($wantRank -ge 1 -and $haveRank -lt 1) {
    Write-Host "Running commit profile (secret-scan + rust + smoke + guards). This can take 10–30+ minutes." -ForegroundColor Yellow
    Invoke-CommitChecks
    Write-Stamp "commit" $sha
}
if ($wantRank -ge 2 -and $haveRank -lt 2) {
    Write-Host "Running push extras (release photonix + bench compile + 100MB SLA)." -ForegroundColor Yellow
    Invoke-PushChecks
    Write-Stamp "push" $sha
}
if ($wantRank -ge 3 -and $haveRank -lt 3) {
    Invoke-FullChecks
    Write-Stamp "full" $sha
}

$elapsed = [int]((Get-Date) - $start).TotalSeconds
Write-Host ""
Write-Host "Local CI $Profile passed in ${elapsed}s." -ForegroundColor Green
Write-Host "Not run here (Linux/macOS or scheduled): criterion timing, xvfb SLA, cross-OS builds, typing-sla." -ForegroundColor DarkGray

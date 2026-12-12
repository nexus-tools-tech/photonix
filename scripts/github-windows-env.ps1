# Shared Windows packaging environment contract (local + GitHub Actions build-windows).
# Versions: scripts/packaging-contract.json (must match rust-toolchain.toml).

$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
    $PSNativeCommandUseErrorActionPreference = $false
}

. (Join-Path $PSScriptRoot "Load-PackagingContract.ps1")

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

$contract = Get-PackagingContract
$PinnedRustVersion = $contract.rustVersion
$PinnedNsisChocolateyVersion = $contract.nsisChocolateyVersion
$PinnedNsisMajor = $contract.nsisMajor
$PinnedRunnerLabel = $contract.githubWindowsRunner

if ($env:GITHUB_ACTIONS -eq "true") {
    if ($env:PHOTONIX_RUST_VERSION -and $env:PHOTONIX_RUST_VERSION -ne $PinnedRustVersion) {
        Write-Host "release.yml PHOTONIX_RUST_VERSION=$($env:PHOTONIX_RUST_VERSION) != packaging-contract.json $PinnedRustVersion" -ForegroundColor Red
        exit 1
    }
    if ($env:PHOTONIX_NSIS_CHOCO_VERSION -and $env:PHOTONIX_NSIS_CHOCO_VERSION -ne $PinnedNsisChocolateyVersion) {
        Write-Host "release.yml PHOTONIX_NSIS_CHOCO_VERSION=$($env:PHOTONIX_NSIS_CHOCO_VERSION) != packaging-contract.json $PinnedNsisChocolateyVersion" -ForegroundColor Red
        exit 1
    }
}

$env:CI = "true"
$env:CARGO_TERM_COLOR = "always"

function Assert-Command {
    param([string]$Name, [string]$Hint)
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        Write-Host "missing command: $Name — $Hint" -ForegroundColor Red
        exit 1
    }
}

Write-Host "Photonix GitHub Windows environment contract" -ForegroundColor Cyan
Write-Host "  SSOT: scripts/packaging-contract.json"
Write-Host "  runner label: $PinnedRunnerLabel"
Write-Host "  rust channel: $PinnedRustVersion"
Write-Host "  NSIS choco:   $PinnedNsisChocolateyVersion (major $PinnedNsisMajor)"

if ($env:PROCESSOR_ARCHITECTURE -notmatch '64$' -and $env:PROCESSOR_ARCHITEW6432 -notmatch '64$') {
    Write-Host "expected x64 Windows host" -ForegroundColor Red
    exit 1
}

Assert-Command "rustup" "Install rustup: https://rustup.rs"
Assert-Command "cargo" "Install Rust via rustup"

$installedToolchains = (& rustup toolchain list 2>&1 | Out-String)
if ($installedToolchains -notmatch [regex]::Escape($PinnedRustVersion)) {
    Write-Host "Ensuring rustup toolchain $PinnedRustVersion ..."
    & rustup toolchain install $PinnedRustVersion --component rustc,cargo,rustfmt,clippy
    if ($LASTEXITCODE -ne 0) {
        Write-Host "rustup toolchain install failed — fix rustup and retry:" -ForegroundColor Red
        Write-Host "  rustup toolchain install $PinnedRustVersion --component rustc,cargo,rustfmt,clippy" -ForegroundColor Yellow
        exit 1
    }
} else {
    Write-Host "Rust toolchain $PinnedRustVersion is already installed." -ForegroundColor DarkGray
}

$rustcLine = (& rustup run $PinnedRustVersion rustc -V 2>&1 | Out-String).Trim()
if (-not $rustcLine -or $rustcLine -notmatch "rustc $PinnedRustVersion ") {
    Write-Host "rustup run ${PinnedRustVersion} rustc -V failed or wrong version: $rustcLine" -ForegroundColor Red
    exit 1
}
Write-Host "  rustc: $rustcLine" -ForegroundColor DarkGray

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    Write-Host "vswhere not found — install Visual Studio 2022 Build Tools (MSVC)" -ForegroundColor Red
    exit 1
}
$vsInstall = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
if (-not $vsInstall) {
    Write-Host "Visual Studio 2022 MSVC toolset not found" -ForegroundColor Red
    exit 1
}
Write-Host "  MSVC: $vsInstall" -ForegroundColor DarkGray

$makensisExe = Get-MakensisExecutable
if (-not $makensisExe) {
    Write-Host "makensis not found — install NSIS $PinnedNsisChocolateyVersion (choco install nsis --version=$PinnedNsisChocolateyVersion -y)" -ForegroundColor Red
    exit 1
}

$nsisVersion = (& $makensisExe "/VERSION" 2>&1 | Out-String).Trim()
if ($nsisVersion -notmatch $PinnedNsisMajor) {
    Write-Host "makensis version mismatch (want major $PinnedNsisMajor): $nsisVersion" -ForegroundColor Red
    exit 1
}
Write-Host "  NSIS: $nsisVersion" -ForegroundColor DarkGray

$makeappxExe = Get-MakeAppxExecutable
if (-not $makeappxExe) {
    Write-Host "makeappx not found — install Windows 10/11 SDK" -ForegroundColor Red
    exit 1
}
Write-Host "  MakeAppx: $makeappxExe" -ForegroundColor DarkGray

Write-Host "OK: Windows packaging environment matches GitHub contract." -ForegroundColor Green

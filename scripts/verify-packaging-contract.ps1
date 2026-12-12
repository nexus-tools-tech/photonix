# Assert workflow env vars match scripts/packaging-contract.json (SSOT).
# Run in the release gate job before any platform builds.

$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
    $PSNativeCommandUseErrorActionPreference = $false
}

. (Join-Path $PSScriptRoot "Load-PackagingContract.ps1")

$contract = Get-PackagingContract

$rustEnv = $env:PHOTONIX_RUST_VERSION
$nsisEnv = $env:PHOTONIX_NSIS_CHOCO_VERSION

if (-not $rustEnv) {
    Write-Host "PHOTONIX_RUST_VERSION env var is required (set in release.yml from packaging-contract.json)" -ForegroundColor Red
    exit 1
}
if (-not $nsisEnv) {
    Write-Host "PHOTONIX_NSIS_CHOCO_VERSION env var is required (set in release.yml from packaging-contract.json)" -ForegroundColor Red
    exit 1
}

if ($rustEnv -ne $contract.rustVersion) {
    Write-Host "release.yml PHOTONIX_RUST_VERSION=$rustEnv != packaging-contract.json rustVersion=$($contract.rustVersion)" -ForegroundColor Red
    exit 1
}
if ($nsisEnv -ne $contract.nsisChocolateyVersion) {
    Write-Host "release.yml PHOTONIX_NSIS_CHOCO_VERSION=$nsisEnv != packaging-contract.json nsisChocolateyVersion=$($contract.nsisChocolateyVersion)" -ForegroundColor Red
    exit 1
}

Write-Host "OK: workflow env matches packaging-contract.json (rust=$rustEnv nsis=$nsisEnv runner=$($contract.githubWindowsRunner))." -ForegroundColor Green

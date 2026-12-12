# Package Windows portable zip for MVP distribution.

param(
    [string]$OutDir = "dist",
    [switch]$SkipBuild,
    [string]$SignScriptPath = $env:PHOTONIX_SIGN_SCRIPT
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $RepoRoot

Write-Host "Repo root: $RepoRoot"
if (-not $SkipBuild) {
    Write-Host "Building release..."
    cargo build -p photonix --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build -p photonix-update-helper --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "Skipping cargo build (-SkipBuild); packaging prebuilt binaries..." -ForegroundColor Yellow
}

$Version = (Select-String -Path (Join-Path $RepoRoot "Cargo.toml") -Pattern '^version = ' | Select-Object -First 1).Line -replace '.*"(.*)".*','$1'

$ExePath = Join-Path $RepoRoot "target\release\photonix.exe"
$HelperPath = Join-Path $RepoRoot "target\release\photonix-update-helper.exe"
if (-not (Test-Path $ExePath)) {
    throw "Missing release binary: $ExePath"
}
if (-not (Test-Path $HelperPath)) {
    throw "Missing update helper: $HelperPath"
}

$OutDirAbs = Join-Path $RepoRoot $OutDir
$root = Join-Path $OutDirAbs "Photonix-portable"
if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Path $root | Out-Null

Copy-Item $ExePath $root
Copy-Item $HelperPath $root
Copy-Item -Recurse (Join-Path $RepoRoot "themes") (Join-Path $root "themes")
& (Join-Path $RepoRoot "installer\scripts\copy-locales.ps1") -RepoRoot $RepoRoot -DestRoot $root
New-Item -ItemType Directory -Path (Join-Path $root "data") | Out-Null

if ($SignScriptPath -and (Test-Path $SignScriptPath)) {
    Write-Host "Signing portable Windows binaries..." -ForegroundColor Cyan
    & pwsh -NoProfile -ExecutionPolicy Bypass -File $SignScriptPath -Files @((Join-Path $root "photonix.exe"), (Join-Path $root "photonix-update-helper.exe")) -Description "Photonix"
    if ($LASTEXITCODE -ne 0) { throw "Portable binary signing failed ($LASTEXITCODE)" }
}

@'
@echo off
set PHOTONIX_PORTABLE=1
start "" "%~dp0photonix.exe" %*
'@ | Set-Content (Join-Path $root "Start-Photonix.cmd") -Encoding ASCII

@"
Photonix Portable
===============
Run Start-Photonix.cmd (sets PHOTONIX_PORTABLE=1) or:
  set PHOTONIX_PORTABLE=1
  photonix.exe

Settings and secrets live in data/ when portable mode is active.

BYOK API keys: data/secrets.toml
  deepseek_api_key = "your-key"
  openai_api_key = "your-key"
  anthropic_api_key = "your-key"
"@ | Set-Content (Join-Path $root "README-portable.txt")

$zip = Join-Path $OutDirAbs "Photonix-portable-win64.zip"
if (Test-Path $zip) { Remove-Item $zip }
# Flatten zip root: entries must be photonix.exe, themes/, etc. (not Photonix-portable/ wrapper).
$stagingZip = Join-Path $OutDirAbs "Photonix-portable-staging"
if (Test-Path $stagingZip) { Remove-Item -Recurse -Force $stagingZip }
New-Item -ItemType Directory -Path $stagingZip | Out-Null
Copy-Item (Join-Path $root "*") $stagingZip -Recurse -Force
Compress-Archive -Path (Join-Path $stagingZip "*") -DestinationPath $zip
Remove-Item -Recurse -Force $stagingZip
Write-Host "Created $zip"

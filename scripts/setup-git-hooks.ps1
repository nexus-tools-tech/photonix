# Install Photonix git hooks (run once per clone).
# Enables .githooks/pre-commit and .githooks/pre-push via core.hooksPath.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
git -C $root config core.hooksPath .githooks
Write-Host "Git hooks path set to .githooks"
Write-Host "  pre-commit: secret filename/content scan only (seconds)"
Write-Host "  pre-push:   blocks v* tag push until scripts/package-github-windows.ps1 passes"
Write-Host "              (PHOTONIX_SKIP_HOOKS ignored for v* tags; git push --no-verify skips hook — GitHub gate is backstop)"
Write-Host "Windows release pack:     powershell -File scripts/package-github-windows.ps1"
Write-Host "Optional full CI:       powershell -File scripts/ci-local.ps1 -Profile push"

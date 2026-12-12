# Validates photonix:// deep-link parsing without a full NSIS install.
# Usage: pwsh -File scripts/smoke-deeplink.ps1
# Optional: pwsh -File scripts/smoke-deeplink.ps1 -ExePath dist\photonix.exe

param(
    [string]$ExePath = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

Write-Host "`nPhotonix deeplink smoke`n"

$unit = Push-Location $root
try {
    cargo test -p photonix-app desktop_login::tests -- --nocapture
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$token = "smoke_deeplink_token_$(Get-Date -Format 'yyyyMMddHHmmss')"
$deeplink = "photonix://login-success?token=$token"

Write-Host "  ✓ unit tests: parse_deeplink_token / extract_deeplink_from_args"

if ($ExePath -and (Test-Path $ExePath)) {
    Write-Host "Launching $ExePath with deeplink argument …"
    $proc = Start-Process -FilePath $ExePath -ArgumentList $deeplink -PassThru -Wait -WindowStyle Hidden
    if ($proc.ExitCode -ne 0) {
        Write-Error "photonix exited with code $($proc.ExitCode)"
    }
    Write-Host "  ✓ portable/NSIS binary accepted photonix:// argument (exit 0)"
} else {
    Write-Host "  · skipped live binary test (pass -ExePath to a built photonix.exe after NSIS/portable packaging)"
    Write-Host "    Manual: install package → browser login → confirm photonix://login-success?token=… foregrounds app"
}

Write-Host "`nDeeplink smoke passed.`n"

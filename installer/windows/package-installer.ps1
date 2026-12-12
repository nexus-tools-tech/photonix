# Build Windows NSIS installer for Photonix MVP.

param(
    [string]$OutDir = "dist",
    [switch]$RequireNsis,
    [switch]$SkipBuild,
    [string]$SignScriptPath = $env:PHOTONIX_SIGN_SCRIPT,
    [string]$AppxSourceDir = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $RepoRoot

if (-not $SkipBuild) {
    Write-Host "Building release..."
    cargo build -p photonix --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build -p photonix-update-helper --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build -p photonix-explorer-command --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "Skipping cargo build (-SkipBuild); packaging prebuilt binaries..." -ForegroundColor Yellow
}

$Version = (Select-String -Path (Join-Path $RepoRoot "Cargo.toml") -Pattern '^version = ' | Select-Object -First 1).Line -replace '.*"(.*)".*','$1'

$ExePath = Join-Path $RepoRoot "target\release\photonix.exe"
$HelperPath = Join-Path $RepoRoot "target\release\photonix-update-helper.exe"
$ShellExtDllPath = Join-Path $RepoRoot "target\release\photonix_explorer_command.dll"
if (-not (Test-Path $ExePath)) {
    throw "Missing release binary: $ExePath"
}

$staging = Join-Path $RepoRoot "dist\installer-staging"
if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
New-Item -ItemType Directory -Path $staging | Out-Null

Copy-Item $ExePath $staging
Copy-Item $HelperPath $staging
Copy-Item -Recurse (Join-Path $RepoRoot "themes") (Join-Path $staging "themes")
& (Join-Path $RepoRoot "installer\scripts\copy-locales.ps1") -RepoRoot $RepoRoot -DestRoot $staging
New-Item -ItemType Directory -Path (Join-Path $staging "data") | Out-Null

# Stage Windows 11 AppX context menu package only when appx manifest assets are provided
$appxSource = if ($AppxSourceDir -and (Test-Path $AppxSourceDir)) {
    $AppxSourceDir
} else {
    Join-Path $RepoRoot "installer\windows\appx"
}
$appxManifest = Join-Path $appxSource "AppxManifest.xml"
$stagingAppx = Join-Path $staging "appx"
if ((Test-Path $appxManifest) -or (Test-Path (Join-Path $appxSource "photonix_explorer_command.appx"))) {
    New-Item -ItemType Directory -Path $stagingAppx | Out-Null
    if (Test-Path $ShellExtDllPath) {
        Copy-Item $ShellExtDllPath $stagingAppx
    }
    if (Test-Path $appxManifest) {
        Copy-Item $appxManifest $stagingAppx
    }
    if (Test-Path (Join-Path $appxSource "resources")) {
        Copy-Item -Recurse (Join-Path $appxSource "resources") (Join-Path $stagingAppx "resources")
    }

    $makeAppx = Get-Command makeappx.exe -ErrorAction SilentlyContinue
    if (-not $makeAppx) {
        $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
        if (Test-Path $kitsRoot) {
            $makeAppx = Get-ChildItem -Path $kitsRoot -Filter "makeappx.exe" -Recurse -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -like "*\x64\*" } |
                Sort-Object -Property FullName -Descending |
                Select-Object -First 1
        }
    }
    if ($makeAppx -and (Test-Path $appxManifest)) {
        $makeAppxExe = if ($makeAppx -is [System.IO.FileInfo]) { $makeAppx.FullName } else { $makeAppx.Source }
        $appxTarget = Join-Path $stagingAppx "photonix_explorer_command.appx"
        $sparsePackDir = Join-Path $RepoRoot "dist\installer-appx-pack"
        if (Test-Path $sparsePackDir) { Remove-Item -Recurse -Force $sparsePackDir }
        New-Item -ItemType Directory -Path $sparsePackDir | Out-Null
        Copy-Item (Join-Path $stagingAppx "AppxManifest.xml") $sparsePackDir
        if (Test-Path (Join-Path $stagingAppx "resources")) {
            Copy-Item -Recurse (Join-Path $stagingAppx "resources") (Join-Path $sparsePackDir "resources")
        }
        Write-Host "Packing Windows 11 context menu sparse package with $makeAppxExe..." -ForegroundColor Cyan
        & $makeAppxExe pack /d $sparsePackDir /p $appxTarget /nv
        Remove-Item -Recurse -Force $sparsePackDir
    } elseif (Test-Path (Join-Path $appxSource "photonix_explorer_command.appx")) {
        Copy-Item (Join-Path $appxSource "photonix_explorer_command.appx") $stagingAppx
    }
} elseif (Test-Path $ShellExtDllPath) {
    Copy-Item $ShellExtDllPath $staging
}

if ($SignScriptPath -and (Test-Path $SignScriptPath)) {
    Write-Host "Signing staged Windows binaries..." -ForegroundColor Cyan
    $filesToSign = @((Join-Path $staging "photonix.exe"), (Join-Path $staging "photonix-update-helper.exe"))
    $stagedDll = if (Test-Path (Join-Path $stagingAppx "photonix_explorer_command.dll")) { Join-Path $stagingAppx "photonix_explorer_command.dll" } else { Join-Path $staging "photonix_explorer_command.dll" }
    if (Test-Path $stagedDll) { $filesToSign += $stagedDll }
    $stagedAppx = Join-Path $stagingAppx "photonix_explorer_command.appx"
    if (Test-Path $stagedAppx) { $filesToSign += $stagedAppx }
    & pwsh -NoProfile -ExecutionPolicy Bypass -File $SignScriptPath -Files $filesToSign -Description "Photonix"
    if ($LASTEXITCODE -ne 0) { throw "Binary signing failed ($LASTEXITCODE)" }
}

$OutDirAbs = Join-Path $RepoRoot $OutDir
$nsi = Join-Path $PSScriptRoot "photonix.nsi"
. (Join-Path $RepoRoot "scripts\Load-PackagingContract.ps1")
$makensis = Get-MakensisExecutable
if (-not $makensis) {
    if ($RequireNsis) {
        Write-Error "makensis not found; install NSIS or add to PATH"
        exit 1
    }
    Write-Warning "makensis not found in PATH. Staging folder ready at $staging"
    Write-Warning "Install NSIS and run: makensis /DPRODUCT_VERSION=0.1.0 /DSTAGING_DIR=$staging /DOUT_DIR=$OutDirAbs $nsi"
    exit 0
}

& $makensis /INPUTCHARSET UTF8 "/DPRODUCT_VERSION=$Version" "/DSTAGING_DIR=$staging" "/DOUT_DIR=$OutDirAbs" $nsi
if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE"
}

$installerExe = Join-Path $OutDirAbs "Photonix-setup-$Version-win64.exe"
if ((Test-Path $installerExe) -and $SignScriptPath -and (Test-Path $SignScriptPath)) {
    Write-Host "Signing NSIS installer package..." -ForegroundColor Cyan
    & pwsh -NoProfile -ExecutionPolicy Bypass -File $SignScriptPath -Files $installerExe -Description "Photonix"
    if ($LASTEXITCODE -ne 0) { throw "NSIS installer signing failed ($LASTEXITCODE)" }
}
Write-Host "Installer created in $OutDirAbs"

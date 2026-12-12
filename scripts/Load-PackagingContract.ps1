# Single source of truth for pinned Windows release packaging versions.
# Keep rust-toolchain.toml channel in sync with rustVersion below.

function Get-PackagingContract {
    $path = Join-Path $PSScriptRoot "packaging-contract.json"
    if (-not (Test-Path $path)) {
        throw "Missing packaging contract: $path"
    }
    $contract = Get-Content -Raw -Path $path | ConvertFrom-Json
    if (-not $contract.rustVersion) {
        throw "packaging-contract.json missing rustVersion"
    }
    if (-not $contract.githubWindowsRunner) {
        throw "packaging-contract.json missing githubWindowsRunner"
    }
    if (-not $contract.nsisChocolateyVersion) {
        throw "packaging-contract.json missing nsisChocolateyVersion"
    }
    if (-not $contract.nsisMajor) {
        throw "packaging-contract.json missing nsisMajor"
    }

    $repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
    $toml = Join-Path $repoRoot "rust-toolchain.toml"
    if (-not (Test-Path $toml)) {
        throw "rust-toolchain.toml not found"
    }
    $tomlChannel = $null
    foreach ($line in Get-Content $toml) {
        if ($line -match '^\s*channel\s*=\s*"(.+)"\s*$') {
            $tomlChannel = $Matches[1].Trim()
            break
        }
    }
    if (-not $tomlChannel) {
        throw "channel not found in rust-toolchain.toml"
    }
    if ($tomlChannel -ne $contract.rustVersion) {
        throw "rust-toolchain.toml channel=$tomlChannel does not match packaging-contract.json rustVersion=$($contract.rustVersion)"
    }

    return $contract
}

function Get-MakensisExecutable {
    $makensis = Get-Command makensis -ErrorAction SilentlyContinue
    if ($makensis) {
        if ($makensis.Source) { return $makensis.Source }
        if ($makensis.Path) { return $makensis.Path }
    }
    $defaultNsis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
    if (Test-Path $defaultNsis) {
        return $defaultNsis
    }
    return $null
}

function Get-MakeAppxExecutable {
    $makeAppx = Get-Command makeappx.exe -ErrorAction SilentlyContinue
    if ($makeAppx) {
        if ($makeAppx.Source) { return $makeAppx.Source }
        if ($makeAppx.Path) { return $makeAppx.Path }
    }
    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (Test-Path $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Filter "makeappx.exe" -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -like "*\x64\*" } |
            Sort-Object -Property FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    return $null
}

# Copy shipped locale bundles (messages.json only; excludes _patches).
param(
    [Parameter(Mandatory = $true)][string]$RepoRoot,
    [Parameter(Mandatory = $true)][string]$DestRoot
)

$srcLocales = Join-Path $RepoRoot "locales"
$destLocales = Join-Path $DestRoot "locales"
New-Item -ItemType Directory -Path $destLocales -Force | Out-Null
Get-ChildItem $srcLocales -Directory | Where-Object { $_.Name -ne "_patches" } | ForEach-Object {
    $destDir = Join-Path $destLocales $_.Name
    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
    Copy-Item (Join-Path $_.FullName "messages.json") $destDir
}

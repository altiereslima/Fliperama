[CmdletBinding()]
param(
    [switch] $Offline
)

$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot 'target'
$release = Join-Path $target 'release'
$dist = Join-Path $PSScriptRoot 'dist'
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$contents = Join-Path $PSScriptRoot 'pack.toml'
$cargoOptions = @('--manifest-path', $manifest, '--target-dir', $target, '--locked')
if ($Offline) {
    $cargoOptions += '--offline'
}

& cargo build @cargoOptions --release --bins
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& (Join-Path $release 'pack-core.exe') $contents
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Path $dist -Force | Out-Null
& (Join-Path $release 'embed-core.exe') (Join-Path $release 'fliperama.exe') (Join-Path $target 'core.bin') (Join-Path $dist 'Fliperama.exe')
exit $LASTEXITCODE

[CmdletBinding()]
param(
  [ValidateSet('check', 'build', 'test', 'release')]
  [string]$Action = 'check',
  [string]$Filter
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$native = Join-Path $repo 'native'
$toolchainBin = Join-Path $env:USERPROFILE '.rustup/toolchains/1.100.1-x86_64-pc-windows-msvc/bin'
$cargo = Join-Path $toolchainBin 'cargo.exe'
$rustc = Join-Path $toolchainBin 'rustc.exe'
$measureLock = 'E:/DustlessTarget/.measuring'

if (-not (Test-Path -LiteralPath $native -PathType Container)) {
  throw "Native crate directory not found: $native"
}
if (-not (Test-Path -LiteralPath $cargo -PathType Leaf) -or -not (Test-Path -LiteralPath $rustc -PathType Leaf)) {
  throw "Rust 1.100.1 MSVC toolchain is missing: $toolchainBin"
}
if (Test-Path -LiteralPath $measureLock) {
  throw "Measurement lock exists. Wait until the measurement is finished: $measureLock"
}
if ($Filter -and $Action -ne 'test') {
  throw '-Filter is supported only with -Action test.'
}

$env:PATH = $toolchainBin + ';' + $env:PATH
$env:CARGO_TARGET_DIR = if ($Action -eq 'release') { 'D:\Wu\_build\tgt-rel' } else { 'D:\Wu\_build\tgt-dbg' }
Set-Location -LiteralPath $native

$arguments = switch ($Action) {
  'check'   { @('check', '--offline') }
  'build'   { @('build', '--offline') }
  'test'    { if ($Filter) { @('test', '--offline', $Filter, '--', '--test-threads=1') } else { @('test', '--offline', '--', '--test-threads=1') } }
  'release' { @('build', '--release', '--offline') }
}

Write-Host ("Running Rust 1.100.1 cargo {0} in {1} using {2}" -f ($arguments -join ' '), $native, $env:CARGO_TARGET_DIR)
& $cargo @arguments
$exitCode = $LASTEXITCODE
if ($exitCode -ne 0) {
  exit $exitCode
}
exit 0

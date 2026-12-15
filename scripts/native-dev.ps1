[CmdletBinding()]
param(
  [ValidateSet('check', 'build', 'test', 'release')]
  [string]$Action = 'check',
  [string]$Filter,
  [string]$SourceConfig = 'D:/Wu/_build/dustless-local-sources.toml'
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

# Serialize all worktrees through artifact copy/record and Cargo.lock restoration,
# beyond Cargo's own target lock, which ends as soon as cargo exits.
$buildMutex = [System.Threading.Mutex]::new($false, 'Local\Dustless.NativeBuild')
$ownsBuildMutex = $false
try {
  Write-Host 'Waiting for the Dustless native build slot...'
  try { $ownsBuildMutex = $buildMutex.WaitOne() }
  catch [System.Threading.AbandonedMutexException] { $ownsBuildMutex = $true }

# Preserve exact Cargo.lock bytes when the local cache patch changes source identities.
$lockPath = Join-Path $native 'Cargo.lock'
$lockBytes = [System.IO.File]::ReadAllBytes($lockPath)
$previousLocation = Get-Location
$previousPath = $env:PATH
$previousTarget = $env:CARGO_TARGET_DIR
$previousFlags = $env:RUSTFLAGS
$patched = $SourceConfig -and (Test-Path -LiteralPath $SourceConfig -PathType Leaf)
$sourceSnapshotUtc = [DateTime]::UtcNow.ToString('o')
$sourceCommit = (& git -C $repo rev-parse HEAD | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Cannot record the source Git commit.' }
$sourceBranch = (& git -C $repo rev-parse --abbrev-ref HEAD | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Cannot record the source Git branch.' }
$sourceStatus = (& git -C $repo status --porcelain=v1 --untracked-files=normal | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Cannot record the source Git status.' }
$exitCode = 1
try {
  $env:PATH = $toolchainBin + ';' + $env:PATH
  $env:CARGO_TARGET_DIR = if ($Action -eq 'release') { 'D:/Wu/_build/tgt-rel' } else { 'D:/Wu/_build/tgt-dbg' }
  Set-Location -LiteralPath $native
  $arguments = switch ($Action) {
    'check'   { @('check', '--offline') }
    'build'   { @('build', '--offline') }
    'test'    { @('test', '--offline') }
    'release' { @('build', '--release', '--offline') }
  }
  if ($patched) {
    $arguments += @('--config', $SourceConfig)
    $env:RUSTFLAGS = ($previousFlags + ' --cap-lints allow').Trim()
  }
  if ($Action -eq 'test') {
    if ($Filter) { $arguments += $Filter }
    $arguments += @('--', '--test-threads=1')
  }
  Write-Host ("Dustless native: cargo {0}" -f ($arguments -join ' '))
  & $cargo @arguments
  $exitCode = $LASTEXITCODE
  if ($exitCode -eq 0 -and $Action -in @('build', 'release')) {
    $profile = if ($Action -eq 'release') { 'release' } else { 'debug' }
    $artifact = Join-Path $env:CARGO_TARGET_DIR "$profile/omnisweep-native.exe"
    if ($Action -eq 'release') {
      $dustlessArtifact = Join-Path $env:CARGO_TARGET_DIR "$profile/Dustless.exe"
      Copy-Item -LiteralPath $artifact -Destination $dustlessArtifact -Force
      & (Join-Path $PSScriptRoot 'write-native-artifact.ps1') -Artifact $dustlessArtifact -SourceRoot $repo -SourceCommit $sourceCommit -SourceBranch $sourceBranch -SourceDirty ([bool]$sourceStatus) -SourceSnapshotUtc $sourceSnapshotUtc -Profile $profile
      Write-Host "Dustless GUI artifact: $dustlessArtifact"
    } else {
      & (Join-Path $PSScriptRoot 'write-native-artifact.ps1') -Artifact $artifact -SourceRoot $repo -SourceCommit $sourceCommit -SourceBranch $sourceBranch -SourceDirty ([bool]$sourceStatus) -SourceSnapshotUtc $sourceSnapshotUtc -Profile $profile
      Write-Host "Dustless debug artifact (console): $artifact"
    }
  }
}
finally {
  if ($patched) { [System.IO.File]::WriteAllBytes($lockPath, $lockBytes) }
  Set-Location -LiteralPath $previousLocation.Path
  $env:PATH = $previousPath
  $env:CARGO_TARGET_DIR = $previousTarget
  $env:RUSTFLAGS = $previousFlags
}
} finally {
  if ($ownsBuildMutex) { $buildMutex.ReleaseMutex() }
  $buildMutex.Dispose()
}
exit $exitCode

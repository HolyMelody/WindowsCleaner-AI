# Keep the executable and its exact source identity reviewable after a build.
[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Artifact,
  [Parameter(Mandatory)][string]$SourceRoot,
  [Parameter(Mandatory)][string]$SourceCommit,
  [Parameter(Mandatory)][string]$SourceBranch,
  [Parameter(Mandatory)][bool]$SourceDirty,
  [string]$SourceSnapshotUtc,
  [Parameter(Mandatory)][ValidateSet('debug', 'release', 'release-fast')][string]$Profile
)

$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Artifact
if ($file.PSIsContainer) { throw "Expected an executable file: $Artifact" }
$recordPath = [System.IO.Path]::ChangeExtension($file.FullName, '.build.json')
$record = [ordered]@{
  schema_version = 1
  product = 'Dustless'
  ui = 'Slint'
  profile = $Profile
  artifact = $file.FullName
  artifact_sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  artifact_bytes = $file.Length
  recorded_utc = [DateTime]::UtcNow.ToString('o')
  source_root = [System.IO.Path]::GetFullPath($SourceRoot)
  source_commit = $SourceCommit
  source_branch = $SourceBranch
  source_dirty = $SourceDirty
  source_snapshot_utc = $SourceSnapshotUtc
  source_identity_scope = 'before_build'
}
$temporaryPath = $recordPath + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
try {
  $json = $record | ConvertTo-Json -Depth 3
  [System.IO.File]::WriteAllText($temporaryPath, $json, [System.Text.UTF8Encoding]::new($false))
  [System.IO.File]::Move($temporaryPath, $recordPath, $true)
} finally {
  if (Test-Path -LiteralPath $temporaryPath) { Remove-Item -LiteralPath $temporaryPath -Force }
}
Write-Host "Dustless build record: $recordPath"

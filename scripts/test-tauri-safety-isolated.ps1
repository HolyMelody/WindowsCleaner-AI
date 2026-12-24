param([Parameter(Mandatory=$true)][string]$RepoRoot,[switch]$PrepareOnly,[string]$OutDir)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if(-not $IsWindows){throw 'Run on Windows; the source contains Windows-only APIs.'}
$RepoRoot=(Resolve-Path -LiteralPath $RepoRoot).Path
$src=Join-Path $RepoRoot 'src-tauri/src'
$files=@{}
foreach($name in 'recycle','analysis','advanced'){$p=Join-Path $src ($name+'.rs');if(!(Test-Path -LiteralPath $p -PathType Leaf)){throw "Missing source: $p"};$files[$name]=[IO.File]::ReadAllText($p)}
function Get-Item([string]$Text,[string]$Pattern,[string]$Label){$m=[regex]::Match($Text,$Pattern,[Text.RegularExpressions.RegexOptions]::Multiline);if(!$m.Success){throw "Missing $Label in current source; no harness generated."};$m.Value}
function Get-Fn([string]$Text,[string]$Name){Get-Item $Text "(?ms)^fn\s+$([regex]::Escape($Name))\b.*?^\}" "fn $Name"}
function Get-Tests([string]$Text,[string]$Name){Get-Item $Text "(?ms)^#\[cfg\(test\)\]\s*\r?\nmod $Name\s*\{.*?^\}" "test module $Name"}
$rt=Get-Tests $files.recycle 'tests';$at=Get-Tests $files.analysis 'tests';$ft=Get-Tests $files.advanced 'folder_move_safety_tests'
$counts=@([regex]::Matches($rt,'#\[test\]').Count,[regex]::Matches($at,'#\[test\]').Count,[regex]::Matches($ft,'#\[test\]').Count)
if($counts[0]-ne 3-or $counts[1]-ne 5-or $counts[2]-ne 7){throw "Expected production test counts 3/5/7, got $($counts-join'/'); no harness generated."}
$ri=@((Get-Fn $files.recycle 'delete_with_policy'),(Get-Fn $files.recycle 'shell_path_buffer'))-join ([Environment]::NewLine+[Environment]::NewLine)
$maxDepth=Get-Item $files.analysis '(?m)^const MAX_DEPTH: usize = [0-9_]+;' 'MAX_DEPTH constant'
$maxEntries=Get-Item $files.analysis '(?m)^const MAX_ENTRIES: usize = [0-9_]+;' 'MAX_ENTRIES constant'
$ai=@($maxDepth,$maxEntries,(Get-Fn $files.analysis 'is_link'),(Get-Fn $files.analysis 'walk_files'),(Get-Fn $files.analysis 'dir_size'),(Get-Fn $files.analysis 'contains_executable'),(Get-Fn $files.analysis 'delete_residue_under_roots'))-join ([Environment]::NewLine+[Environment]::NewLine)
$fi=@((Get-Item $files.advanced '(?ms)^#\[derive\(serde::Serialize, serde::Deserialize, Clone\)\]\s*\r?\n#\[serde\(rename_all = "camelCase"\)\]\s*\r?\npub struct FolderMoveRecord\b.*?^\}' 'FolderMoveRecord'),(Get-Fn $files.advanced 'read_folder_moves_at'),(Get-Fn $files.advanced 'write_folder_moves_at'),(Get-Fn $files.advanced 'clear_folder_move_at'),(Get-Fn $files.advanced 'folder_move_record_at'),(Get-Fn $files.advanced 'resolve_undo_original_path_at'),(Get-Fn $files.advanced 'try_folder_move_operation'),(Get-Fn $files.advanced 'validate_undo_current_path_at'),(Get-Item $files.advanced '(?ms)^enum MoveCommitFailure\b.*?^\}' 'MoveCommitFailure'),(Get-Fn $files.advanced 'commit_folder_move'),(Get-Fn $files.advanced 'ensure_undo_volumes_available'))-join ([Environment]::NewLine+[Environment]::NewLine)
if(!$OutDir){$OutDir=Join-Path ([IO.Path]::GetTempPath()) ('wc-safety-isolated-'+[guid]::NewGuid().ToString('N'))};$OutDir=[IO.Path]::GetFullPath($OutDir);if(Test-Path -LiteralPath $OutDir){throw "Refusing to overwrite: $OutDir"};New-Item -ItemType Directory -Path (Join-Path $OutDir 'src') -Force|Out-Null
$lib=@"
// Extracted production helpers and original unit tests. Helper evidence only; not Tauri/UI or Rust + Slint runtime evidence.
mod recycle { use std::io; use std::os::windows::ffi::OsStrExt; use std::path::Path; $ri $rt }
mod analysis { use std::path::{Path,PathBuf}; use std::time::{SystemTime,UNIX_EPOCH}; $ai $at }
mod advanced { use serde::{Deserialize,Serialize}; use std::io::ErrorKind; use std::path::PathBuf; $fi $ft }
"@
[IO.File]::WriteAllText((Join-Path $OutDir 'src/lib.rs'),$lib,[Text.UTF8Encoding]::new($false))
$toml=@'
[package]
name = "tauri-safety-isolated"
version = "0.1.0"
edition = "2021"
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
'@
[IO.File]::WriteAllText((Join-Path $OutDir 'Cargo.toml'),$toml,[Text.UTF8Encoding]::new($false))
$sourceHashes=@{}
foreach($name in 'recycle','analysis','advanced'){$sourceHashes[$name]= (Get-FileHash -LiteralPath (Join-Path $src ($name+'.rs')) -Algorithm SHA256).Hash.ToLowerInvariant()}
$manifest=[ordered]@{
    repo_root=$RepoRoot
    source_sha256=$sourceHashes
    extracted_test_counts=[ordered]@{recycle=$counts[0];analysis=$counts[1];advanced=$counts[2];total=[int](($counts|Measure-Object -Sum).Sum)}
    scope='Extracted Tauri helper logic and original unit tests with temporary fixtures only; excludes Tauri command/event integration and formal Rust + Slint Dustless runtime/UI evidence.'
}
$manifestJson=ConvertTo-Json -InputObject $manifest -Depth 5
[IO.File]::WriteAllText((Join-Path $OutDir 'source-manifest.json'),$manifestJson,[Text.UTF8Encoding]::new($false))
Write-Output "Generated 15 extracted helper tests at $OutDir"
Write-Output "Source manifest: $(Join-Path $OutDir 'source-manifest.json')"
Write-Output 'Fixtures use temporary files; no registry, recycle-bin API, APPDATA, or user folders are accessed.'
Write-Output 'Excludes Tauri command/event integration and formal Dustless/Slint UI behavior.'
if(!$PrepareOnly){& cargo test --offline --manifest-path (Join-Path $OutDir 'Cargo.toml') -- --test-threads=1;if($LASTEXITCODE){throw "Offline helper tests failed: $LASTEXITCODE"}}

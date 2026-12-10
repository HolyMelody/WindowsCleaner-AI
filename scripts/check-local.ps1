# 快速类型检查（不产出二进制，比全量 build 快）
# 用法: pwsh -File scripts\check-local.ps1 [-Extra "cargo test --lib -- --nocapture"]
param([string]$Extra = '')

$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
$msvc = Join-Path $env:TEMP 'msvc14'
$sdk  = 'C:\Program Files (x86)\Windows Kits\10'
$sdkv = '10.0.22621.0'

$env:INCLUDE = @(
  (Join-Path $msvc 'include'),
  (Join-Path $sdk "Include\$sdkv\ucrt"),
  (Join-Path $sdk "Include\$sdkv\um"),
  (Join-Path $sdk "Include\$sdkv\shared"),
  (Join-Path $sdk "Include\$sdkv\winrt")
) -join ';'

$env:LIB = @(
  (Join-Path $msvc 'lib\x64'),
  (Join-Path $sdk "Lib\$sdkv\ucrt\x64"),
  (Join-Path $sdk "Lib\$sdkv\um\x64")
) -join ';'

$env:PATH = @(
  (Join-Path $msvc 'bin\Hostx64\x64'),
  (Join-Path $sdk "bin\$sdkv\x64")
) -join ';' + ';' + $env:PATH

Set-Location (Join-Path $repo 'src-tauri')
cargo check --lib --bins --message-format short 2>&1 | Select-Object -Last 60
"EXIT=$LASTEXITCODE"
if ($Extra) { Invoke-Expression $Extra }
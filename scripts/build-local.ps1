# Dustless ships the native Rust + Slint desktop application.
param([switch]$LegacyTauri)
if (-not $LegacyTauri) {
  & (Join-Path $PSScriptRoot 'native-dev.ps1') -Action release
  exit $LASTEXITCODE
}
# Explicit compatibility build of the retained legacy Tauri application.
# 本地编译脚本
# 用 %TEMP%\msvc14 里的便携 MSVC（cl 19.44）+ 本机 Windows SDK 10.0.22621 提供链接环境，
# 依次执行 pnpm install → 前端 build → tauri build（--no-bundle，只出 exe 不出安装包）。
$ErrorActionPreference = 'Continue'

$repo = Split-Path -Parent $PSScriptRoot
$msvc = Join-Path $env:TEMP 'msvc14'
$sdk  = 'C:\Program Files (x86)\Windows Kits\10'
$sdkv = '10.0.22621.0'

if (-not (Test-Path (Join-Path $msvc 'bin\Hostx64\x64\link.exe'))) { throw "缺少 MSVC: $msvc" }
if (-not (Test-Path (Join-Path $sdk "Lib\$sdkv\um\x64\kernel32.lib"))) { throw "缺少 Windows SDK: $sdk\$sdkv" }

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

Set-Location $repo

Write-Host '[1/3] pnpm install'
pnpm install --allow-build=esbuild
if ($LASTEXITCODE -ne 0) { throw "pnpm install 失败: $LASTEXITCODE" }

Write-Host '[2/3] pnpm build'
pnpm build
if ($LASTEXITCODE -ne 0) { throw "前端构建失败: $LASTEXITCODE" }

Write-Host '[3/3] tauri build'
pnpm tauri build --no-bundle
if ($LASTEXITCODE -ne 0) { throw "tauri build 失败: $LASTEXITCODE" }

$exe = Join-Path $repo 'src-tauri\target\release\wc.exe'
if (Test-Path $exe) {
  $f = Get-Item $exe
  "BUILD OK -> {0} ({1:N1} MB)" -f $f.FullName, ($f.Length / 1MB)
  "SHA256: " + (Get-FileHash $exe -Algorithm SHA256).Hash
} else {
  'BUILD 结束但未找到 src-tauri\target\release\wc.exe'
}
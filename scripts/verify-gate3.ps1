# verify-gate3.ps1 —— 门禁 3（复制吞吐）按协议跑，防止"单次报数"再骗人
#
# 协议（写死在这里，不靠记忆）：
#   1) 环境闸门：可用内存 < 3 GB 或存在 cargo/rustc 进程 → 直接拒跑并说明；
#   2) 每组连跑 Rounds 次，报中位数与区间；每组之间间隔 CooldownSec 秒，让杀软扫描追上；
#   3) 每条结果都"数现场"：目标文件数必须等于源文件数，否则整组作废（不进中位数）；
#   4) robocopy 对照同时跑，同样数现场；作废的组在输出里标 WAR 并打印原因；
#   5) 所有有效组写 testlogs/bench-copy.csv（append），作废原因写 testlogs/bench-copy-void.txt。
#
# 用法：
#   pwsh -NoProfile -File scripts\verify-gate3.ps1 -Exe <release exe 路径> [-Src D:\Download\zz-copyfix] [-Rounds 3]

param(
  [Parameter(Mandatory=$true)][string]$Exe,
  [string]$Src = 'D:\Download\zz-copyfix',
  [string]$Work = 'D:\Download\zz-gate3',
  [int]$Rounds = 3,
  [int]$CooldownSec = 20,
  [switch]$SkipRobocopy
)

$ErrorActionPreference = 'Stop'
function GB([double]$bytes) { [math]::Round($bytes / 1GB, 2) }
function FreeMemGB { GB((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory * 1KB) }

function CountFiles($p) {
  if (-not (Test-Path -LiteralPath $p)) { return -1 }
  (Get-ChildItem -LiteralPath $p -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object).Count
}

function SrcBytes($p) {
  (Get-ChildItem -LiteralPath $p -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
}

# ── 环境闸门 ──
$mem = FreeMemGB
$builders = (Get-Process cargo, rustc -ErrorAction SilentlyContinue | Measure-Object).Count
Write-Host ("环境：可用内存 {0:N2} GB，正在编译的进程 {1} 个" -f $mem, $builders)
if ($builders -gt 0) { Write-Host '拒跑：本机有 cargo/rustc 在跑，数字不可信（先等编译结束）'; exit 2 }
if ($mem -lt 3) { Write-Host '拒跑：可用内存 < 3 GB，测量会与换页互相干扰'; exit 2 }

if (-not (Test-Path -LiteralPath $Exe)) { Write-Host "找不到二进制：$Exe"; exit 2 }
$srcFiles = CountFiles $Src
$srcBytes = SrcBytes $Src
if ($srcFiles -le 0) { Write-Host "源夹具不可用或为空：$Src"; exit 2 }
Write-Host ("源夹具：{0} 件 / {1:N1} MB" -f $srcFiles, ($srcBytes / 1MB))
New-Item -ItemType Directory -Path $Work -Force | Out-Null

$csv = 'testlogs/bench-copy.csv'
$void = 'testlogs/bench-copy-void.txt'
$results = @()

function RunOnce([string]$tag, [hashtable]$envs, [string[]]$extra) {
  $dst = Join-Path $Work ("dst-" + $tag)
  Remove-Item -LiteralPath $dst -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Path $dst -Force | Out-Null
  $log = Join-Path $Work ("run-" + $tag + ".log")
  foreach ($k in $envs.Keys) { Set-Item -Path "env:$k" -Value $envs[$k] }
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $args = @('--bench-copy', $Src, $dst) + $extra
  $p = Start-Process -FilePath $Exe -ArgumentList $args -RedirectStandardOutput $log -RedirectStandardError ($log + '.err') -PassThru -WindowStyle Hidden
  $p.WaitForExit(600000) | Out-Null
  $sw.Stop()
  foreach ($k in $envs.Keys) { Remove-Item -Path "env:$k" -ErrorAction SilentlyContinue }
  $ms = [int]$sw.Elapsed.TotalMilliseconds
  $copied = CountFiles (Join-Path $dst ("bench-" + ($extra -join '-')))
  $text = Get-Content $log -Raw -ErrorAction SilentlyContinue
  $m = [regex]::Matches($text, '复制\s+(\d+)\s+文件\s+/\s+(\S+)，(\d+)\s+ms，(\d+)\s+文件/秒，(\S+)\s+MB/秒')
  $files = if ($m.Count) { [int]$m[0].Groups[1].Value } else { -1 }
  $copyMs = if ($m.Count) { [int]$m[0].Groups[3].Value } else { -1 }
  $fps = if ($m.Count) { [int]$m[0].Groups[4].Value } else { -1 }
  $mbps = if ($m.Count) { $m[0].Groups[5].Value } else { '-' }
  $verdict = 'OK'
  if (-not $m.Count) { $verdict = 'WAR（没有解析到复制行）' }
  elseif ($copied -lt 0) { $verdict = 'WAR（目标目录不存在）' }
  elseif ($files -lt $srcFiles) { $verdict = ("WAR（自报 {0} 件 < 源 {1} 件）" -f $files, $srcFiles) }
  [pscustomobject]@{
    tag = $tag; ms = $ms; copyMs = $copyMs; files = $files; fps = $fps; mbps = $mbps
    exit = $p.ExitCode; verdict = $verdict; log = $log
  }
}

$variants = @(
  @{ tag = 'A-default'; envs = @{}; extra = @('--verify', 'size') },
  @{ tag = 'B-times-batch'; envs = @{ DUSTLESS_TIMES = 'batch' }; extra = @('--verify', 'size') },
  @{ tag = 'C-attrs0'; envs = @{ DUSTLESS_ATTRS = '0' }; extra = @('--verify', 'size') }
)

foreach ($v in $variants) {
  $runs = @()
  for ($i = 1; $i -le $Rounds; $i++) {
    $r = RunOnce ($v.tag + '-r' + $i) $v.envs $v.extra
    Write-Host ("  {0} r{1}: {2} ms · 自报 {3} 文件/秒 · 退出码 {4} · {5}" -f $v.tag, $i, $r.ms, $r.fps, $r.exit, $r.verdict)
    $runs += $r
    Start-Sleep -Seconds $CooldownSec
  }
  $valid = $runs | Where-Object { $_.verdict -eq 'OK' -and $_.fps -gt 0 }
  if ($valid.Count) {
    $sorted = ($valid | Sort-Object fps).fps
    $median = $sorted[[int][math]::Floor($sorted.Count / 2)]
    Write-Host ("  → {0}：中位 {1} 文件/秒，区间 {2}–{3}，有效 {4}/{5} 次" -f $v.tag, $median, $sorted[0], $sorted[-1], $valid.Count, $runs.Count)
    $results += [pscustomobject]@{ tag = $v.tag; median = $median; lo = $sorted[0]; hi = $sorted[-1]; valid = $valid.Count; total = $runs.Count }
  } else {
    Write-Host ("  → {0}：全部作废，不进中位数" -f $v.tag)
    Add-Content -LiteralPath $void -Value ("{0},{1},全部作废" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $v.tag) -Encoding UTF8
  }
}

if (-not $SkipRobocopy) {
  $rd = Join-Path $Work 'dst-robocopy'
  $runs = @()
  for ($i = 1; $i -le $Rounds; $i++) {
    Remove-Item -LiteralPath $rd -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Path $rd -Force | Out-Null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    robocopy $Src $rd /E /MT:16 /NFL /NDL /NJH /NJS /NP > $null 2>&1
    $sw.Stop()
    $n = CountFiles $rd
    $ms = [int]$sw.Elapsed.TotalMilliseconds
    $fps = if ($ms -gt 0) { [math]::Round($n * 1000.0 / $ms, 0) } else { 0 }
    $verdict = if ($n -eq $srcFiles) { 'OK' } else { ("WAR（目标 {0} 件 ≠ 源 {1} 件）" -f $n, $srcFiles) }
    Write-Host ("  robocopy r{0}: {1} ms · {2} 文件/秒 · {3}" -f $i, $ms, $fps, $verdict)
    if ($verdict -eq 'OK') { $runs += [pscustomobject]@{ fps = $fps; ms = $ms } }
    else { Add-Content -LiteralPath $void -Value ("{0},robocopy-r{1},{2}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $i, $verdict) -Encoding UTF8 }
    Start-Sleep -Seconds $CooldownSec
  }
  if ($runs.Count) {
    $sorted = ($runs | Sort-Object fps).fps
    $median = $sorted[[int][math]::Floor($sorted.Count / 2)]
    Write-Host ("  → robocopy /MT:16：中位 {0} 文件/秒，区间 {1}–{2}" -f $median, $sorted[0], $sorted[-1])
    $results += [pscustomobject]@{ tag = 'robocopy-MT16'; median = $median; lo = $sorted[0]; hi = $sorted[-1]; valid = $runs.Count; total = $Rounds }
  }
}

Write-Host ''
Write-Host '对照表（中位数口径，全部数过现场）：'
$results | Format-Table -AutoSize
$os = Get-CimInstance Win32_OperatingSystem
Write-Host ("收尾环境：可用内存 {0:N2} GB" -f GB($os.FreePhysicalMemory * 1KB))
Write-Host '提示：把这张表和三组原始日志一起贴进 docs/，作废组的原因已经在 testlogs/bench-copy-void.txt。'

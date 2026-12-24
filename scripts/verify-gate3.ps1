<# verify-gate3.ps1 -- Gate 3 (copy throughput) run strictly by protocol.

Protocol (fixed here, not from memory):
  1) Environment gate: free memory < 3 GB or any cargo/rustc running -> refuse and say why.
  2) Each variant runs Rounds times; report median and range; CooldownSec between runs.
  3) Every run must be grounded: engine exit code must be 0, and the file count it
     reports must equal the source file count. Otherwise the run is void (not in median).
  4) robocopy /MT:16 control runs the same fixture; its on-disk count is checked after it
     finishes (robocopy does not delete the destination, the engine does -- that is why
     the engine side cannot be counted after the fact).
  5) Valid runs stay in testlogs/bench-copy.csv (the engine appends its own row; we read
     it back), void reasons go to testlogs/bench-copy-void.txt.

Why the CSV is the source of truth: the engine writes one CSV row per run with ASCII
numbers only, so parsing never depends on console encoding.

Usage:
  pwsh -NoProfile -File scripts\verify-gate3.ps1 -Exe <release exe> [-Src D:\Download\zz-copyfix] [-Rounds 3]
#>

param(
  [Parameter(Mandatory=$true)][string]$Exe,
  [string]$Src = 'D:\Download\zz-copyfix',
  [string]$Work = 'D:\Download\zz-gate3',
  [int]$Rounds = 3,
  [int]$CooldownSec = 20,
  [switch]$SkipRobocopy
)

$ErrorActionPreference = 'Stop'

function FreeMemGB { [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory * 1KB / 1GB, 2) }

function CountFiles([string]$p) {
  if (-not (Test-Path -LiteralPath $p)) { return -1 }
  try { return (Get-ChildItem -LiteralPath $p -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object).Count }
  catch { return -1 }
}

function SrcBytes([string]$p) {
  (Get-ChildItem -LiteralPath $p -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
}

# last CSV row whose dst equals $dst (engine appends one row per run)
function RowFor([string]$csv, [string]$dst) {
  if (-not (Test-Path -LiteralPath $csv)) { return $null }
  $rows = Get-Content -LiteralPath $csv -Encoding UTF8 | Where-Object { $_ -like "*$dst*" }
  if (-not $rows) { return $null }
  $f = $rows[-1].Split(',')
  if ($f.Count -lt 16) { return $null }
  return [pscustomobject]@{
    files   = [int]$f[7]
    bytes   = [long]$f[8]
    copyMs  = [int]$f[11]
    totalMs = [int]$f[13]
    fps     = [double]$f[14]
    mbps    = [double]$f[15]
  }
}

$mem = FreeMemGB
$builders = (Get-Process cargo,rustc -ErrorAction SilentlyContinue | Measure-Object).Count
Write-Host ("env: free {0:N2} GB, builder processes {1}" -f $mem, $builders)
if ($builders -gt 0) { Write-Host 'REFUSE: cargo/rustc running, numbers not trustworthy'; exit 2 }
if ($mem -lt 3) { Write-Host 'REFUSE: free memory < 3 GB'; exit 2 }
if (-not (Test-Path -LiteralPath $Exe)) { Write-Host "REFUSE: exe not found: $Exe"; exit 2 }

$srcFiles = CountFiles $Src
$srcBytes = SrcBytes $Src
if ($srcFiles -le 0) { Write-Host "REFUSE: fixture empty/unavailable: $Src"; exit 2 }
Write-Host ("fixture: {0} files / {1:N1} MB" -f $srcFiles, ($srcBytes / 1MB))
New-Item -ItemType Directory -Path $Work -Force | Out-Null

$csv  = 'testlogs/bench-copy.csv'
$void = 'testlogs/bench-copy-void.txt'
$results = @()

function RunOnce([string]$tag, [hashtable]$envs, [string[]]$extra) {
  $dst = Join-Path $Work ("dst-" + $tag)
  Remove-Item -LiteralPath $dst -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Path $dst -Force | Out-Null
  $log = Join-Path $Work ("run-" + $tag + ".log")
  foreach ($k in $envs.Keys) { Set-Item -Path "env:$k" -Value $envs[$k] }
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $a = @('--bench-copy', $Src, $dst) + $extra
  $p = Start-Process -FilePath $Exe -ArgumentList $a -RedirectStandardOutput $log -RedirectStandardError ($log + '.err') -PassThru -WindowStyle Hidden
  $p.WaitForExit(600000) | Out-Null
  $sw.Stop()
  foreach ($k in $envs.Keys) { Remove-Item -Path "env:$k" -ErrorAction SilentlyContinue }
  $wallMs = [int]$sw.Elapsed.TotalMilliseconds
  $row = RowFor $csv $dst
  $verdict = 'OK'
  if (-not $row) { $verdict = 'VOID: no CSV row for this dst' }
  elseif ($p.ExitCode -ne 0) { $verdict = ("VOID: exit code {0}" -f $p.ExitCode) }
  elseif ($row.files -ne $srcFiles) { $verdict = ("VOID: engine reports {0} files, source has {1}" -f $row.files, $srcFiles) }
  elseif ($row.fps -le 0) { $verdict = 'VOID: fps zero' }
  [pscustomobject]@{
    tag = $tag; wallMs = $wallMs
    copyMs = if ($row) { $row.copyMs } else { -1 }
    files = if ($row) { $row.files } else { -1 }
    fps = if ($row) { $row.fps } else { -1 }
    mbps = if ($row) { $row.mbps } else { -1 }
    exit = $p.ExitCode; verdict = $verdict; log = $log
  }
}

$variants = @(
  @{ tag = 'A-default';      envs = @{};                          extra = @('--verify','size') },
  @{ tag = 'B-times-batch';  envs = @{ DUSTLESS_TIMES = 'batch' }; extra = @('--verify','size') },
  @{ tag = 'C-attrs0';       envs = @{ DUSTLESS_ATTRS = '0' };     extra = @('--verify','size') }
)

foreach ($v in $variants) {
  $runs = @()
  for ($i = 1; $i -le $Rounds; $i++) {
    $r = RunOnce ($v.tag + '-r' + $i) $v.envs $v.extra
    Write-Host ("  {0} r{1}: wall {2} ms, engine copy {3} ms, {4} files, {5} files/s, {6} MB/s, exit {7}, {8}" -f `
      $v.tag, $i, $r.wallMs, $r.copyMs, $r.files, $r.fps, $r.mbps, $r.exit, $r.verdict)
    $runs += $r
    if ($r.verdict -ne 'OK') { Add-Content -LiteralPath $void -Value ("{0},{1},{2}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $r.tag, $r.verdict) -Encoding UTF8 }
    Start-Sleep -Seconds $CooldownSec
  }
  $valid = $runs | Where-Object { $_.verdict -eq 'OK' }
  if ($valid.Count) {
    $sorted = ($valid | Sort-Object fps).fps
    $median = $sorted[[int][math]::Floor($sorted.Count / 2)]
    Write-Host ("  => {0}: median {1} files/s, range {2}-{3}, valid {4}/{5}" -f $v.tag, $median, $sorted[0], $sorted[-1], $valid.Count, $runs.Count)
    $results += [pscustomobject]@{ tag = $v.tag; median = $median; lo = $sorted[0]; hi = $sorted[-1]; valid = $valid.Count; total = $runs.Count }
  } else {
    Write-Host ("  => {0}: all runs void, excluded from median" -f $v.tag)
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
    $verdict = if ($n -eq $srcFiles) { 'OK' } else { ("VOID: on disk {0} != source {1}" -f $n, $srcFiles) }
    Write-Host ("  robocopy r{0}: {1} ms, {2} files/s, {3}" -f $i, $ms, $fps, $verdict)
    if ($verdict -eq 'OK') { $runs += [pscustomobject]@{ fps = $fps; ms = $ms } }
    else { Add-Content -LiteralPath $void -Value ("{0},robocopy-r{1},{2}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $i, $verdict) -Encoding UTF8 }
    Start-Sleep -Seconds $CooldownSec
  }
  if ($runs.Count) {
    $sorted = ($runs | Sort-Object fps).fps
    $median = $sorted[[int][math]::Floor($sorted.Count / 2)]
    Write-Host ("  => robocopy /MT:16: median {0} files/s, range {1}-{2}" -f $median, $sorted[0], $sorted[-1])
    $results += [pscustomobject]@{ tag = 'robocopy-MT16'; median = $median; lo = $sorted[0]; hi = $sorted[-1]; valid = $runs.Count; total = $Rounds }
  }
}

Write-Host ''
Write-Host 'summary (median, every run grounded on its own CSV row):'
$results | Format-Table -AutoSize
Write-Host ("closing env: free {0:N2} GB" -f (FreeMemGB))
Write-Host 'note: paste this table plus the per-run logs into docs/. Void reasons are in testlogs/bench-copy-void.txt.'

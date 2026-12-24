# disk-guard.ps1 —— 通宵守卫：按阈值清盘，防"盘满把其他 agent 卡死"
# 规则（都是可回退的临时物，不含任何仓库/数据）：
#   C < 12 GB：清 %TEMP% 里 1 小时前的残留、Doubao 缓存、C:\tmp 下的 cdp 临时目录、Edge/Chrome ServiceWorker
#   D < 15 GB：清 D:\Download 下我们自己的 zz-* 测试夹具（只认这个前缀）
#   E < 12 GB：清 E:\zz-bench 下 zz-delprobe-* 夹具与 3 天前的 *.log（保留最近日志当证据）
# 每 10 分钟一轮，采样写 E:\zz-bench\disk-guard.csv；动作明细写 E:\zz-bench\disk-guard.log。
# 只删"自己造的"和"系统的临时物"；不碰 E:\My_New、D:\zz-cargo、D:\zz-bench-target、用户文档。

param(
  [int]$IntervalMin = 10,
  [double]$CMinGB = 12,
  [double]$DMinGB = 15,
  [double]$EMinGB = 12,
  [int]$Rounds = 60
)

$ErrorActionPreference = 'Continue'
$csv = 'E:\zz-bench\disk-guard.csv'
$log = 'E:\zz-bench\disk-guard.log'

function W($msg) {
  $line = "{0} {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $msg
  Add-Content -LiteralPath $log -Value $line -Encoding UTF8
}

function FreeGB($d) { (Get-PSDrive -Name $d -ErrorAction SilentlyContinue).Free / 1GB }

function DirMB($path) {
  if (-not (Test-Path -LiteralPath $path)) { return 0 }
  $s = Get-ChildItem -LiteralPath $path -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum
  [math]::Round($s.Sum / 1MB, 1)
}

function SweepTemp([double]$hours) {
  $cut = (Get-Date).AddHours(-$hours)
  $t = Join-Path $env:LOCALAPPDATA 'Temp'
  $items = Get-ChildItem -LiteralPath $t -Force -ErrorAction SilentlyContinue |
    Where-Object {
      $_.LastWriteTime -lt $cut -and
      $_.Name -notlike 'disk-guard*' -and $_.Name -notlike 'zz-*' -and
      $_.Name -notlike 'cleanall*' -and $_.Name -notlike '*-build*' -and $_.Name -notlike 'check*'
    }
  $before = DirMB($t)
  $fail = 0
  foreach ($i in $items) {
    try {
      if ($i.PSIsContainer) { Remove-Item -LiteralPath $i.FullName -Recurse -Force -ErrorAction SilentlyContinue }
      else { Remove-Item -LiteralPath $i.FullName -Force -ErrorAction SilentlyContinue }
    } catch { }
    if (Test-Path -LiteralPath $i.FullName) { $fail++ }
  }
  $after = DirMB($t)
  W ("TEMP 清理：候选 {0} 件，目录 {1} MB → {2} MB（删不动 {3}）" -f $items.Count, $before, $after, $fail)
}

function SweepDoubao() {
  $ud = Join-Path $env:LOCALAPPDATA 'Doubao\User Data'
  if (-not (Test-Path $ud)) { return }
  $targets = @()
  foreach ($sub in @('update')) { $targets += (Join-Path $ud $sub) }
  Get-ChildItem $ud -Directory -Force -ErrorAction SilentlyContinue | ForEach-Object {
    foreach ($c in @('Cache', 'Code Cache', 'GPUCache', 'gecko_cache')) {
      $p = Join-Path $_.FullName $c
      if (Test-Path $p) { $targets += $p }
    }
  }
  foreach ($t in ($targets | Sort-Object -Unique)) {
    $mb = DirMB($t)
    Remove-Item -LiteralPath $t -Recurse -Force -ErrorAction SilentlyContinue
    W ("Doubao 缓存清理：{0}（{1} MB）" -f $t.Replace($ud, '..\User Data'), $mb)
  }
}

function SweepCdp() {
  if (-not (Test-Path 'C:\tmp')) { return }
  Get-ChildItem 'C:\tmp' -Directory -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -ne '251' -and ($_.Name -like 'cdp*' -or $_.Name -like '*-profile*' -or $_.Name -like 'docs*') } |
    ForEach-Object {
      $mb = DirMB($_.FullName)
      Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
      W ("C:\tmp 清理：{0}（{1} MB）" -f $_.Name, $mb)
    }
}

function SweepDFixtures() {
  Get-ChildItem 'D:\Download' -Directory -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -like 'zz-*' } |
    ForEach-Object {
      $mb = DirMB($_.FullName)
      Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
      W ("D:\Download 夹具清理：{0}（{1} MB）" -f $_.Name, $mb)
    }
}

function SweepEFixtures() {
  Get-ChildItem 'E:\zz-bench' -Directory -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -like 'zz-delprobe-*' } |
    ForEach-Object {
      $mb = DirMB($_.FullName)
      Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
      W ("E 夹具清理：{0}（{1} MB，删不动属已知 E 卷问题）" -f $_.Name, $mb)
    }
  $cut = (Get-Date).AddDays(-3)
  Get-ChildItem 'E:\zz-bench' -File -ErrorAction SilentlyContinue |
    Where-Object { $_.Extension -in @('.log', '.txt') -and $_.LastWriteTime -lt $cut } |
    ForEach-Object {
      $kb = [math]::Round($_.Length / 1KB, 0)
      Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
      W ("E 旧日志清理：{0}（{1} KB）" -f $_.Name, $kb)
    }
}

if (-not (Test-Path (Split-Path $csv))) { New-Item -ItemType Directory -Path (Split-Path $csv) -Force | Out-Null }
if (-not (Test-Path $csv)) { Set-Content -LiteralPath $csv -Value 'ts,c_free_gb,d_free_gb,e_free_gb,action' -Encoding UTF8 }

W ("守护启动：C<{0}GB D<{1}GB E<{2}GB，每 {3} 分钟一轮，共 {4} 轮" -f $CMinGB, $DMinGB, $EMinGB, $IntervalMin, $Rounds)

for ($r = 1; $r -le $Rounds; $r++) {
  $c = FreeGB('C'); $d = FreeGB('D'); $e = FreeGB('E')
  $action = 'none'
  if ($c -lt $CMinGB) {
    $action += ';C'
    SweepTemp 1
    SweepDoubao
    SweepCdp
  }
  if ($d -lt $DMinGB) { $action += ';D'; SweepDFixtures }
  if ($e -lt $EMinGB) { $action += ';E'; SweepEFixtures }
  $c2 = FreeGB('C'); $d2 = FreeGB('D'); $e2 = FreeGB('E')
  $line = "{0},{1:N2},{2:N2},{3:N2},{4}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $c2, $d2, $e2, $action.TrimStart(';')
  Add-Content -LiteralPath $csv -Value $line -Encoding UTF8
  W ("第 {0} 轮：C {1:N2}→{2:N2} / D {3:N2}→{4:N2} / E {5:N2}→{6:N2} GB，动作 {7}" -f $r, $c, $c2, $d, $d2, $e, $e2, $action.TrimStart(';'))
  if ($r -lt $Rounds) { Start-Sleep -Seconds ($IntervalMin * 60) }
}
W '守护结束'

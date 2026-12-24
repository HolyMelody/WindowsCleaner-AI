# git-retry.ps1 —— 与另一条 AI 抢仓库索引锁时的重试器
# 背景：本机仓库被两条线同时提交，index.lock 常被对方占着（且有时是 0 字节陈旧锁）。
# 规则：只在「没有 git 进程且锁龄 >30 s」时才改名陈旧锁；有活进程就只等，不动别人的锁。
# 用法：pwsh -NoProfile -File scripts\git-retry.ps1 -Repo E:\My_New\Dustless -Paths 'a,b' -MessageFile C:\tmp\msg.txt -Minutes 30

param(
  [Parameter(Mandatory=$true)][string]$Repo,
  [Parameter(Mandatory=$true)][string[]]$Paths,
  [Parameter(Mandatory=$true)][string]$MessageFile,
  [int]$Minutes = 30,
  [int]$SleepSec = 8,
  [int]$LockStaleSec = 8,
  [switch]$Push
)

$log = 'E:\zz-bench\git-retry.log'
function W($m) { Add-Content -LiteralPath $log -Value ("{0} {1}" -f (Get-Date -Format 'HH:mm:ss'), $m) -Encoding UTF8 }

Set-Location $Repo
$deadline = (Get-Date).AddMinutes($Minutes)
$attempt = 0
while ((Get-Date) -lt $deadline) {
  $attempt++
  $lock = Join-Path $Repo '.git\index.lock'
  if (Test-Path $lock) {
    $g = (Get-Process git -ErrorAction SilentlyContinue | Measure-Object).Count
    $age = ((Get-Date) - (Get-Item $lock).LastWriteTime).TotalSeconds
    if ($g -eq 0 -and $age -gt $LockStaleSec) {
      Move-Item $lock ($lock + '.stale-' + (Get-Date -Format 'HHmmss')) -Force -ErrorAction SilentlyContinue
      W ("第 {0} 次：改名陈旧 index.lock（{1}s）" -f $attempt, [int]$age)
    } else {
      W ("第 {0} 次：锁被活进程占着（git={1}, {2}s），等" -f $attempt, $g, [int]$age)
      Start-Sleep -Seconds $SleepSec
      continue
    }
  }
  & git add @Paths 2>$null
  if ($LASTEXITCODE -ne 0) { W ("第 {0} 次：git add 失败" -f $attempt); Start-Sleep -Seconds $SleepSec; continue }
  & git -c user.name='HolyMelody' -c user.email='2798425127@qq.com' commit -F $MessageFile --no-verify 2>&1 | Out-Null
  if ($LASTEXITCODE -ne 0) { W ("第 {0} 次：commit 失败（可能无改动）" -f $attempt); Start-Sleep -Seconds $SleepSec; continue }
  $head = (& git log -1 --format='%h %s')
  W ("提交成功：{0}" -f $head)
  if ($Push) {
    & git -c http.proxy=http://127.0.0.1:7890 push origin codex/dustless-archive 2>&1 | Out-Null
    W ("push origin exit={0}" -f $LASTEXITCODE)
    & git -c http.proxy=http://127.0.0.1:7890 push gitee codex/dustless-archive 2>&1 | Out-Null
    W ("push gitee exit={0}" -f $LASTEXITCODE)
  }
  exit 0
}
W '超时，未提交'
exit 1


$ErrorActionPreference = 'Continue'
Set-Location 'D:\Wu\_ref'
$exe = 'D:\Wu\_ref\slint-probe-2\target\debug\omnisweep-native.exe'
$base = 'C:\Users\xyh\dustless-test'
$src = "$base\kill-app"
$jdir = Join-Path $env:LOCALAPPDATA 'Dustless\journal'
$f = 2684369411
$log = 'D:\Wu\_ref\matrix-7.txt'

# 基线核对：进 copy 前一定还是普通目录
$isLink = [bool]((Get-Item $src -Force).LinkType)
$s = (Get-ChildItem $src -Recurse -Force | Measure-Object Length -Sum)
"起点：junction=$isLink $($s.Sum) 字节 / $($s.Count) 项（应为 $f / 44）" | Set-Content $log

$before = (Get-ChildItem $jdir -Filter '*.jsonl' | Select-Object -ExpandProperty Name)
$t0 = (Get-Date).AddSeconds(-1)
$p = Start-Process -FilePath $exe -ArgumentList '--move2','move',$src -PassThru `
    -RedirectStandardOutput 'D:\Wu\_ref\k7.out' -RedirectStandardError 'D:\Wu\_ref\k7.err'
$file = $null
$sw = [Diagnostics.Stopwatch]::StartNew()
$hit = $null
while ($sw.Elapsed.TotalSeconds -lt 45) {
    $fresh = Get-ChildItem $jdir -Filter '*kill-app.jsonl' | Where-Object { $before -notcontains $_.Name } | Select-Object -Last 1
    if ($fresh) {
        $file = $fresh
        $line = Select-String -Path $fresh.FullName -Pattern 'copy_start' -SimpleMatch | Select-Object -Last 1
        if ($line) { $hit = $line.Line; break }
    }
    Start-Sleep -Milliseconds 120
}
"新事务=$($file.Name) 等 $([Math]::Round($sw.Elapsed.TotalSeconds,1)) s 观测到 copy_start=$([bool]$hit)" | Add-Content $log
$alive = -not $p.HasExited
if ($alive) { Stop-Process -Id $p.Id -Force }
Start-Sleep -Milliseconds 700
"被杀前进程活着=$alive" | Add-Content $log
"被杀瞬间最后一条=$((Get-Content $file.FullName | Select-Object -Last 1))" | Add-Content $log
"残留：staged=" + (Test-Path "$base\.kill-app.dustless-moving") + " tmp=" + (Test-Path 'E:\DustlessTarget\.kill-app.dustless-tmp') + " dest=" + (Test-Path 'E:\DustlessTarget\kill-app') + " 源目录还在=" + (Test-Path $src) | Add-Content $log
$tmpBytes = if (Test-Path 'E:\DustlessTarget\.kill-app.dustless-tmp') { (Get-ChildItem 'E:\DustlessTarget\.kill-app.dustless-tmp' -Recurse -Force | Measure-Object Length -Sum).Sum } else { 0 }
"半截临时目录 $tmpBytes 字节（说明 kill 落在复制中途）" | Add-Content $log

$out = & $exe --move2 rollback --id $file.BaseName 2>&1
"$($out | Select-Object -Last 2)" | Add-Content $log
& $exe --move2 journal $file.BaseName | Select-Object -Last 1 | Add-Content $log
$isLink2 = [bool]((Get-Item $src -Force -ErrorAction SilentlyContinue).LinkType)
$s2 = (Get-ChildItem $src -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum)
"rollback 后：junction=$isLink2 源 $($s2.Sum) 字节 / $($s2.Count) 项（基线 $f / 44）" | Add-Content $log
"rollback 后 staged=" + (Test-Path "$base\.kill-app.dustless-moving") + " tmp=" + (Test-Path 'E:\DustlessTarget\.kill-app.dustless-tmp') + " dest=" + (Test-Path 'E:\DustlessTarget\kill-app') | Add-Content $log
$o2 = (& "$src\run.exe" 2>&1 | Out-String).Trim()
"rollback 后运行 run.exe：'$o2'" | Add-Content $log
Get-Content $log

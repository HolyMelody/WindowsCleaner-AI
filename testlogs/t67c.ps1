$ErrorActionPreference = 'Continue'
Set-Location 'D:\Wu\_ref'
$exe = 'D:\Wu\_ref\slint-probe-2\target\debug\omnisweep-native.exe'
$log = 'D:\Wu\_ref\matrix-67.txt'
$jdir = Join-Path $env:LOCALAPPDATA 'Dustless\journal'
$base = 'C:\Users\xyh\dustless-test'
$src = "$base\kill-app"
$f = 2684369411
$n = 42

function Fixture {
    if (Test-Path $src) {
        $lt = (Get-Item $src -Force).LinkType
        if ($lt) { cmd /c rmdir "$src" | Out-Null }
        else { Get-ChildItem $src -Recurse -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.Attributes = 'Normal' }; Remove-Item $src -Recurse -Force -ErrorAction SilentlyContinue }
    }
    Remove-Item 'E:\DustlessTarget\kill-app' -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item "$base\.kill-app.dustless-moving" -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Path "$src\d1\d2" -Force | Out-Null
    1..40 | ForEach-Object { fsutil file createnew ("$src\d1\d2\f{0}.bin" -f $_) 67108864 | Out-Null }
    Copy-Item 'C:\Windows\System32\hostname.exe' "$src\run.exe"
    'x' | Set-Content "$src\d1\note.txt"
}

function JournalFile([datetime]$t0, [string]$name) {
    Get-ChildItem $jdir -Filter '*.jsonl' |
        Where-Object { $_.BaseName -like "*$name*" -and $_.LastWriteTime -gt $t0 } |
        Sort-Object LastWriteTime | Select-Object -Last 1
}

function KillAtCopy([string]$tag) {
    $t0 = (Get-Date).AddSeconds(-1)
    $p = Start-Process -FilePath $exe -ArgumentList '--move2','move',$src -PassThru `
        -RedirectStandardOutput "D:\Wu\_ref\$tag.out" -RedirectStandardError "D:\Wu\_ref\$tag.err"
    $seen = ''
    $file = $null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 45) {
        $file = JournalFile $t0 'kill-app'
        if ($file) {
            $line = Select-String -Path $file.FullName -Pattern 'copy_start' -SimpleMatch | Select-Object -Last 1
            if ($line) {
                $seen = ($line.Line.Substring(0, [Math]::Min(90, $line.Line.Length)))
                break
            }
        }
        Start-Sleep -Milliseconds 150
    }
    $aliveBefore = -not $p.HasExited
    if ($aliveBefore) { Stop-Process -Id $p.Id -Force }
    Start-Sleep -Milliseconds 700
    $stage = if ($file) { (Get-Content $file.FullName | Select-Object -Last 1) } else { 'no-journal' }
    [pscustomobject]@{
        Id          = if ($file) { $file.BaseName } else { '' }
        AliveBefore = $aliveBefore
        CopyStart   = $seen
        StageAtKill = $stage
        Staged      = Test-Path "$base\.kill-app.dustless-moving"
        Tmp         = Test-Path 'E:\DustlessTarget\.kill-app.dustless-tmp'
        Dest        = Test-Path 'E:\DustlessTarget\kill-app'
        SrcBytes    = (Get-ChildItem $src -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
        Watch       = [Math]::Round($sw.Elapsed.TotalSeconds, 1)
    }
}

"=== 测试 6/7（$((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))）；基线：$f 字节 / $n 项 ===" | Set-Content $log

Fixture
"夹具已建：$((Get-ChildItem $src -Recurse -Force | Measure-Object Length -Sum).Sum) 字节 / $((Get-ChildItem $src -Recurse -Force).Count) 项" | Add-Content $log

"--- 6a 搬进 copy 阶段后强杀 ---" | Add-Content $log
$k = KillAtCopy 'k1'
"事务=$($k.Id) 被杀前进程活着=$($k.AliveBefore) 观测到 copy_start=$([bool]$k.CopyStart) 等了 $($k.Watch) s" | Add-Content $log
"被杀瞬间最后一条=$($k.StageAtKill)" | Add-Content $log
"残留：staged=$($k.Staged) tmp=$($k.Tmp) dest=$($k.Dest)；源目录现存 $($k.SrcBytes) 字节" | Add-Content $log

"--- 6b resume ---" | Add-Content $log
$out = & $exe --move2 resume --id $k.Id 2>&1
"$($out | Select-Object -Last 2)" | Add-Content $log
& $exe --move2 journal $k.Id | Select-Object -Last 1 | Add-Content $log
$isLink = [bool]((Get-Item $src -Force -ErrorAction SilentlyContinue).LinkType)
$s = (Get-ChildItem $src -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum)
"resume 后：junction=$isLink 可见 $($s.Sum) 字节 / $($s.Count) 项" | Add-Content $log
$o = (& "$src\run.exe" 2>&1 | Out-String).Trim()
"resume 后运行 run.exe：'$o'" | Add-Content $log

"--- 6c 搬回（复原到 C 盘）---" | Add-Content $log
$b = & $exe --move2 back $src 2>&1
"$($b | Select-Object -Last 1)" | Add-Content $log
$isLink2 = [bool]((Get-Item $src -Force -ErrorAction SilentlyContinue).LinkType)
$s2 = (Get-ChildItem $src -Recurse -Force | Measure-Object Length -Sum)
"搬回后：junction=$isLink2 $($s2.Sum) 字节 / $($s2.Count) 项（基线 $f / $n）" | Add-Content $log

"--- 7a 再搬一次，copy 阶段强杀 ---" | Add-Content $log
$k2 = KillAtCopy 'k2'
"事务=$($k2.Id) 被杀前进程活着=$($k2.AliveBefore) 观测到 copy_start=$([bool]$k2.CopyStart) 等了 $($k2.Watch) s" | Add-Content $log
"被杀瞬间最后一条=$($k2.StageAtKill)" | Add-Content $log
"残留：staged=$($k2.Staged) tmp=$($k2.Tmp) dest=$($k2.Dest)；源目录现存 $($k2.SrcBytes) 字节" | Add-Content $log

"--- 7b rollback ---" | Add-Content $log
$out2 = & $exe --move2 rollback --id $k2.Id 2>&1
"$($out2 | Select-Object -Last 2)" | Add-Content $log
& $exe --move2 journal $k2.Id | Select-Object -Last 1 | Add-Content $log
$isLink3 = [bool]((Get-Item $src -Force -ErrorAction SilentlyContinue).LinkType)
$s3 = (Get-ChildItem $src -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum)
"rollback 后：junction=$isLink3 源 $($s3.Sum) 字节 / $($s3.Count) 项（基线 $f / $n）" | Add-Content $log
"rollback 后 staged=" + (Test-Path "$base\.kill-app.dustless-moving") + " tmp=" + (Test-Path 'E:\DustlessTarget\.kill-app.dustless-tmp') + " dest=" + (Test-Path 'E:\DustlessTarget\kill-app') | Add-Content $log
$o2 = (& "$src\run.exe" 2>&1 | Out-String).Trim()
"rollback 后运行 run.exe：'$o2'" | Add-Content $log
Get-Content $log

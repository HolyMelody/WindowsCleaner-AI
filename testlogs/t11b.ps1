$ErrorActionPreference = 'Continue'
Set-Location 'D:\Wu\_ref'
$exe = 'D:\Wu\_ref\slint-probe-2\target\debug\omnisweep-native.exe'
$log = 'D:\Wu\_ref\matrix-11.txt'
$lnk = Join-Path $env:USERPROFILE 'Desktop\dustless-broken.lnk'
$victim = 'C:\Users\xyh\dustless-test\ghost-target.exe'
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\dustless-test-zombie'
$taskName = 'DustlessHealthProbe'

('=== 测试 11 复查：失效快捷方式 / 僵尸卸载项 / 计划任务（' + (Get-Date).ToString('HH:mm:ss') + '）===') | Set-Content $log

# 基线：先扫一次拿到当前僵尸总数与 HKCU 分布
& $exe --health --fresh 2>&1 | Out-Null
Remove-Item 'D:\Wu\_ref\hx4' -Recurse -Force -ErrorAction SilentlyContinue
& $exe --health-export 'D:\Wu\_ref\hx4' 2>&1 | Out-Null
$base = Get-Content 'D:\Wu\_ref\hx4\health.json' -Raw | ConvertFrom-Json
$zbase = @($base.items | Where-Object { $_.id -eq 'apps.uninstall_zombie.more' })[0]
('基线：' + $zbase.detail + ' | ' + (@($zbase.evidence)[0].detail)) | Add-Content $log

# 1) 失效快捷方式：先指向真实存在的文件，再把目标删掉
Copy-Item 'C:\Windows\System32\hostname.exe' $victim -Force
$wsh = New-Object -ComObject WScript.Shell
$sc = $wsh.CreateShortcut($lnk)
$sc.TargetPath = $victim
$sc.Save()
('快捷方式先指向存在的 ' + $victim + '，文件长度=' + (Get-Item $lnk).Length) | Add-Content $log
Remove-Item $victim -Force
('然后删掉目标，目标存在=' + (Test-Path $victim)) | Add-Content $log

# 2) 僵尸卸载项（HKCU，只剩 InstallLocation 指向不存在目录）
New-Item $uninstKey -Force | Out-Null
Set-ItemProperty $uninstKey -Name DisplayName -Value 'Dustless 测试残留'
Set-ItemProperty $uninstKey -Name InstallLocation -Value 'D:\no-such-zombie-app'
Set-ItemProperty $uninstKey -Name DisplayVersion -Value '0.0.1'

# 3) 计划任务指向不存在的程序（ONCE 不需要管理员）
schtasks /Create /TN $taskName /TR '"D:\no-such-task\missing.exe"' /SC ONCE /ST 23:59 /F 2>&1 | Add-Content $log

& $exe --health --fresh 2>&1 | Out-Null
Remove-Item 'D:\Wu\_ref\hx5' -Recurse -Force -ErrorAction SilentlyContinue
& $exe --health-export 'D:\Wu\_ref\hx5' 2>&1 | Out-Null
$j = Get-Content 'D:\Wu\_ref\hx5\health.json' -Raw | ConvertFrom-Json

function Find-Hit([string]$pattern) {
    return @($j.items | Where-Object {
        ($_.id -like $pattern) -or ((($_.evidence | ForEach-Object { $_.target + ' ' + $_.detail }) -join ' ') -like $pattern)
    })
}

foreach ($case in @(
    @{ label = '失效的快捷方式'; pattern = '*dustless-broken.lnk*' },
    @{ label = '卸载表僵尸项'; pattern = '*dustless-test-zombie*' },
    @{ label = '计划任务指向不存在程序'; pattern = '*DustlessHealthProbe*' }
)) {
    $hits = Find-Hit $case.pattern
    if ($hits.Count -eq 0) { ('[未检出] ' + $case.label) | Add-Content $log; continue }
    $h = $hits[0]
    ('[检出] ' + $case.label + ' → id=' + $h.id + ' risk=' + $h.risk + ' status=' + $h.status) | Add-Content $log
    ('        detail=' + $h.detail) | Add-Content $log
    ('        evidence[0]=' + (@($h.evidence)[0].kind) + ' :: ' + (@($h.evidence)[0].target) + ' :: ' + (@($h.evidence)[0].detail)) | Add-Content $log
}

$z = @($j.items | Where-Object { $_.id -eq 'apps.uninstall_zombie.more' })[0]
('注入后：' + $z.detail + ' | ' + (@($z.evidence)[0].detail)) | Add-Content $log

# 还原
Remove-Item $lnk -Force -ErrorAction SilentlyContinue
Remove-Item $uninstKey -Recurse -Force -ErrorAction SilentlyContinue
schtasks /Delete /TN $taskName /F 2>&1 | Add-Content $log
('还原：快捷方式已删=' + (-not (Test-Path $lnk)) + ' 卸载键已删=' + (-not (Test-Path $uninstKey))) | Add-Content $log
Get-Content $log


$ErrorActionPreference = 'Continue'
Set-Location 'D:\Wu\_ref'
$exe = 'D:\Wu\_ref\slint-probe-2\target\debug\omnisweep-native.exe'
$log = 'D:\Wu\_ref\matrix-1214.txt'
('=== 测试 12/13/14（' + (Get-Date).ToString('HH:mm:ss') + '）===') | Set-Content $log

# ── 12：Never / Confirm 项不能被设成 Auto ──────────────────────────────
'--- 测试 12：策略上限' | Add-Content $log
& $exe --health --fresh 2>&1 | Out-Null
$list = & $exe --health-policy-list 2>&1
$neverIds = @($list | Select-String 'never' | ForEach-Object { ($_.Line -split '\s+')[0] } | Select-Object -Unique)
('never 项数量=' + $neverIds.Count + ' 示例=' + (($neverIds | Select-Object -First 3) -join ', ')) | Add-Content $log
foreach ($id in ($neverIds | Select-Object -First 3)) {
    ('设置 ' + $id + '=auto → ' + ((& $exe --health-policy "$id=auto" 2>&1) -join ' / ')) | Add-Content $log
    ('设置 ' + $id + '=ask  → ' + ((& $exe --health-policy "$id=ask" 2>&1) -join ' / ')) | Add-Content $log
}
$confirmId = 'apps.task'
('设置 Confirm 项 ' + $confirmId + '=auto → ' + ((& $exe --health-policy "$confirmId=auto" 2>&1) -join ' / ')) | Add-Content $log
('设置 Confirm 项 ' + $confirmId + '=ask → ' + ((& $exe --health-policy "$confirmId=ask" 2>&1) -join ' / ')) | Add-Content $log
$safeId = 'disk.shortcut'
('设置 Safe 项 ' + $safeId + '=auto → ' + ((& $exe --health-policy "$safeId=auto" 2>&1) -join ' / ')) | Add-Content $log
('设置 Safe 项 ' + $safeId + '=off → ' + ((& $exe --health-policy "$safeId=off" 2>&1) -join ' / ')) | Add-Content $log
& $exe --health-policy "$neverIds[0]=ask" 2>&1 | Out-Null
& $exe --health-policy "$confirmId=ask" 2>&1 | Out-Null
& $exe --health-policy "$safeId=auto" 2>&1 | Out-Null
'--- 设置后 policy-list（截取 never 项）' | Add-Content $log
$after = & $exe --health-policy-list 2>&1
@($after | Select-String 'never') | Select-Object -First 4 | ForEach-Object { $_.Line } | Add-Content $log

# ── 13：导出可解析、evidence 非空 ───────────────────────────────────
'--- 测试 13：导出结构' | Add-Content $log
Remove-Item 'D:\Wu\_ref\hx6' -Recurse -Force -ErrorAction SilentlyContinue
& $exe --health-export 'D:\Wu\_ref\hx6' 2>&1 | Out-Null
$node = 'C:\Users\xyh\AppData\Local\Doubao\User Data\sandbox_runtime\bases\ca52cca8393ceb2a8741a52854fa7fa0\node\node.exe'
$check = @'
const fs=require('fs');
const j=JSON.parse(fs.readFileSync('D:/Wu/_ref/hx6/health.json','utf8'));
const items=j.items||[];
const empty=items.filter(i=>!i.evidence||i.evidence.length===0);
const noId=items.filter(i=>!i.id||!i.name||!i.risk||!i.status||typeof i.detail!=='string');
const badEv=items.filter(i=>(i.evidence||[]).some(e=>!e.kind||!e.target||!e.detail));
console.log('JSON.parse=ok items='+items.length+' empty_evidence='+empty.length+' missing_fields='+noId.length+' bad_evidence='+badEv.length);
console.log('meta='+JSON.stringify(j.meta||j.generated_at||Object.keys(j).slice(0,6)));
if(empty.length||noId.length||badEv.length){console.log('first_bad='+JSON.stringify((empty[0]||noId[0]||badEv[0]).id));process.exit(1)}
'@
Set-Content 'D:\Wu\_ref\check13.js' $check -Encoding UTF8
(& $node 'D:\Wu\_ref\check13.js' 2>&1) | Add-Content $log
('tsv 行数=' + ((Get-Content 'D:\Wu\_ref\hx6\health.tsv').Count) + '（含表头）') | Add-Content $log
('md 中 risk 分组标题：' + ((Select-String -Path 'D:\Wu\_ref\hx6\health.md' -Pattern '^## ').Line -join ' | ')) | Add-Content $log

# ── 14：非管理员 ─────────────────────────────────────────────────────
'--- 测试 14：非管理员' | Add-Content $log
('IsInRole(Administrator)=' + ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) | Add-Content $log
$sw = [Diagnostics.Stopwatch]::StartNew()
& $exe --health --fresh 2>&1 | Out-Null
$code = $LASTEXITCODE
$sw.Stop()
('扫描 exit=' + $code + ' 耗时=' + [math]::Round($sw.Elapsed.TotalSeconds,1) + 's') | Add-Content $log
Remove-Item 'D:\Wu\_ref\hx7' -Recurse -Force -ErrorAction SilentlyContinue
& $exe --health-export 'D:\Wu\_ref\hx7' 2>&1 | Out-Null
$j7 = Get-Content 'D:\Wu\_ref\hx7\health.json' -Raw | ConvertFrom-Json
$unk = @($j7.items | Where-Object { $_.status -eq 'unknown' })
('unknown=' + $unk.Count + '：' + (($unk | ForEach-Object { $_.id + '（' + $_.detail.Substring(0, [Math]::Min(40, $_.detail.Length)) + '）' }) -join ' / ')) | Add-Content $log
('bad=' + @($j7.items | Where-Object { $_.status -eq 'bad' }).Count + ' warn=' + @($j7.items | Where-Object { $_.status -eq 'warn' }).Count + ' ok=' + @($j7.items | Where-Object { $_.status -eq 'ok' }).Count) | Add-Content $log
Get-Content $log

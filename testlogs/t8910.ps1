$ErrorActionPreference = 'Continue'
Set-Location 'D:\Wu\_ref'
$exe = 'D:\Wu\_ref\slint-probe-2\target\debug\omnisweep-native.exe'
$base = 'C:\Users\xyh\dustless-test'
$jdir = Join-Path $env:LOCALAPPDATA 'Dustless\journal'
$log = 'D:\Wu\_ref\matrix-89.txt'

"=== 测试 8 空间不足 ===" | Set-Content $log
$sp = "$base\huge-app"
if (Test-Path $sp) { Remove-Item $sp -Recurse -Force }
New-Item -ItemType Directory -Path $sp -Force | Out-Null
'hello' | Set-Content "$sp\readme.txt"
# 30 GB 逻辑大小、稀疏标志，不真实占盘（只为触发空间预判，不写 30 GB 数据）
fsutil file createnew "$sp\blob 30g.bin" 0 | Out-Null
fsutil sparse setflag "$sp\blob 30g.bin" | Out-Null
$fs = [System.IO.File]::Open("$sp\blob 30g.bin", 'Open', 'ReadWrite')
$fs.SetLength(30GB)
$fs.Dispose()
$before = (Get-PSDrive C).Free
$seen = (Get-Item "$sp\blob 30g.bin").Length
$used = (Get-ChildItem $sp -Recurse -Force | Measure-Object Length -Sum).Sum
"夹具：文件报告 $([math]::Round($seen/1GB,2)) GB，C 盘实际只占用 $([math]::Round(($before-(Get-PSDrive C).Free)/1MB,1)) MB（未落盘）" | Add-Content $log
"E 盘剩余 $([math]::Round((Get-PSDrive E).Free/1GB,2)) GB < 30 GB，应当提前拒绝" | Add-Content $log
$beforeIds = (Get-ChildItem $jdir -Filter '*.jsonl' | Select-Object -ExpandProperty Name)
$out = & $exe --move2 move $sp --to 'E:\DustlessTarget' 2>&1
"输出：$(($out | Out-String).Trim())" | Add-Content $log
"事务目录新增：$((Get-ChildItem $jdir -Filter '*.jsonl' | Select-Object -ExpandProperty Name | Where-Object { $beforeIds -notcontains $_ }) -join ',')" | Add-Content $log
"源目录还在=" + (Test-Path "$sp\blob 30g.bin") + " 暂存=" + (Test-Path "$base\.huge-app.dustless-moving") + " 目标有残留=" + (Test-Path 'E:\DustlessTarget\huge-app') + " 目标临时=" + (Test-Path 'E:\DustlessTarget\.huge-app.dustless-tmp') | Add-Content $log
"源目录树 $((Get-ChildItem $sp -Recurse -Force | Measure-Object Length -Sum).Count) 项未动" | Add-Content $log

"=== 测试 9 进程占用 ===" | Add-Content $log
$bp = "$base\ping-app"
if (Test-Path $bp) {
    if ((Get-Item $bp -Force).LinkType) { cmd /c rmdir "$bp" | Out-Null } else { Remove-Item $bp -Recurse -Force }
}
New-Item -ItemType Directory -Path $bp -Force | Out-Null
Copy-Item 'C:\Windows\System32\ping.exe' "$bp\ping.exe"
'payload' | Set-Content "$bp\data.txt"
$proc = Start-Process -FilePath "$bp\ping.exe" -ArgumentList '-t','127.0.0.1' -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 900
"远程进程活着=$(-not $proc.HasExited) pid=$($proc.Id)" | Add-Content $log
$out9 = & $exe --move2 move $bp --to 'E:\DustlessTarget' 2>&1
($out9 | Out-String).Trim() | Add-Content $log
"拒绝后：源还在=" + (Test-Path "$bp\ping.exe") + " 暂存=" + (Test-Path "$base\.ping-app.dustless-moving") + " 目标=" + (Test-Path 'E:\DustlessTarget\ping-app') | Add-Content $log
"进程还在跑=" + (-not $proc.HasExited) + "（说明没被杀）" | Add-Content $log
Stop-Process -Id $proc.Id -Force
Start-Sleep -Milliseconds 400

"=== 测试 10 浏览器 User Data ===" | Add-Content $log
$ud = "$base\fake-chrome\User Data"
if (Test-Path "$base\fake-chrome") { Remove-Item "$base\fake-chrome" -Recurse -Force }
New-Item -ItemType Directory -Path "$ud\Default\Cache" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\Default\Code Cache\js" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\Default\GPUCache" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\Default\Service Worker\CacheStorage" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\Default\ShaderCache" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\GrShaderCache" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\DawnCache" -Force | Out-Null
New-Item -ItemType Directory -Path "$ud\Default\Extensions\abcdefgh" -Force | Out-Null
'{"os_crypt":{"encrypted_key":"RFBBUEk..."}}' | Set-Content "$ud\Local State"
'SQLite format 3' | Set-Content "$ud\Default\Login Data"
'SQLite format 3' | Set-Content "$ud\Default\Cookies"
'HolyMelody-PC' | Set-Content "$ud\SingletonLock"
1..3 | ForEach-Object { ('c' * 400000) | Set-Content "$ud\Default\Cache\f$_.bin" }
1..2 | ForEach-Object { ('j' * 300000) | Set-Content "$ud\Default\Code Cache\js\c$_.bin" }
('g' * 500000) | Set-Content "$ud\Default\GPUCache\data_0"
('s' * 200000) | Set-Content "$ud\Default\ShaderCache\gpu.bin"
"User Data 夹具 $((Get-ChildItem $ud -Recurse -Force | Measure-Object Length -Sum).Count) 项 / $((Get-ChildItem $ud -Recurse -Force | Measure-Object Length -Sum).Sum) 字节" | Add-Content $log

$out10 = & $exe --move2 check "$ud" 2>&1
"check 整目录：" | Add-Content $log
($out10 | Out-String).Trim() | Add-Content $log
$out10b = & $exe --move2 move "$ud" --to 'E:\DustlessTarget' 2>&1
"move 整目录：$(($out10b | Out-String).Trim())" | Add-Content $log

$cache = "$ud\Default\Code Cache"
$out10c = & $exe --move2 check "$cache" 2>&1
"check 单个缓存子目录：" | Add-Content $log
($out10c | Out-String).Trim() | Add-Content $log

"browser-cache 白名单：" | Add-Content $log
(& $exe --move2 browser-cache "$ud" 2>&1 | Out-String).Trim() | Add-Content $log

$out10d = & $exe --move2 move "$cache" --to 'E:\DustlessTarget' 2>&1
"搬 Code Cache：$(($out10d | Out-String).Trim())" | Add-Content $log
"搬后：Code Cache 是链接=" + [bool]((Get-Item $cache -Force -ErrorAction SilentlyContinue).LinkType) + "；Local State 还在=" + (Test-Path "$ud\Local State") + " Login Data=" + (Test-Path "$ud\Default\Login Data") + " Cookies=" + (Test-Path "$ud\Default\Cookies") + " SingletonLock=" + (Test-Path "$ud\SingletonLock") + " Extensions=" + (Test-Path "$ud\Default\Extensions\abcdefgh") | Add-Content $log
$b = & $exe --move2 back "$cache" 2>&1
"搬回：$(($b | Out-String).Trim())" | Add-Content $log
"搬回后 Code Cache 文件 $((Get-ChildItem $cache -Recurse -Force | Measure-Object Length -Sum).Count) 项" | Add-Content $log
Get-Content $log

<#
AI 缓存清理
清单与环境无关：目录不存在就跳过，文件被占用也跳过，任何 Windows 机器可直接跑。
只清缓存 / 日志 / 临时文件 / 更新包，不碰会话、项目、插件和登录态。

用法：.\AI缓存清理.ps1          # 预览 → 确认后执行
      .\AI缓存清理.ps1 -DryRun  # 只看
      .\AI缓存清理.ps1 -Yes     # 不确认直接清
#>
[CmdletBinding()]
param([switch]$DryRun, [switch]$Yes, [switch]$Residue)

$ErrorActionPreference = 'Continue'

# 工具名, 环境变量, 相对路径
$rules = @(
  @('豆包',        'LOCALAPPDATA', 'Doubao\User Data\Default\Cache'),
  @('豆包',        'LOCALAPPDATA', 'Doubao\User Data\Default\Code Cache'),
  @('豆包',        'LOCALAPPDATA', 'Doubao\User Data\Default\GPUCache'),
  @('豆包',        'LOCALAPPDATA', 'Doubao\User Data\sdk_storage\log'),
  @('豆包',        'LOCALAPPDATA', 'Doubao\User Data\sandbox_runtime\.cache'),
  @('豆包工作',    'LOCALAPPDATA', 'DoubaoWork\User Data\Default\Cache'),
  @('豆包工作',    'LOCALAPPDATA', 'DoubaoWork\User Data\Default\Code Cache'),
  @('豆包工作',    'LOCALAPPDATA', 'DoubaoWork\User Data\Default\GPUCache'),
  @('豆包工作',    'LOCALAPPDATA', 'DoubaoWork\User Data\sdk_storage\log'),
  @('豆包工作',    'LOCALAPPDATA', 'DoubaoWork\User Data\sandbox_runtime\.cache'),
  @('WorkBuddy',   'USERPROFILE',  '.workbuddy-ai\logs'),
  @('WorkBuddy',   'USERPROFILE',  '.workbuddy-ai\traces'),
  @('WorkBuddy',   'USERPROFILE',  '.workbuddy-ai\cache'),
  @('WorkBuddy',   'USERPROFILE',  '.workbuddy\logs'),
  @('WorkBuddy',   'USERPROFILE',  '.workbuddy\cache'),
  @('WorkBuddy',   'LOCALAPPDATA', 'WorkBuddy\logs'),
  @('WorkBuddy',   'LOCALAPPDATA', '@genieworkbuddy-desktop-updater'),
  @('Devin',       'APPDATA',      'Devin\Cache'),
  @('Devin',       'APPDATA',      'Devin\CachedData'),
  @('Devin',       'APPDATA',      'Devin\Code Cache'),
  @('Devin',       'APPDATA',      'Devin\GPUCache'),
  @('Devin',       'APPDATA',      'Devin\Crashpad'),
  @('Devin',       'APPDATA',      'Devin\logs'),
  @('Codex',       'USERPROFILE',  '.codex\.tmp'),
  @('Codex',       'USERPROFILE',  '.codex\cache'),
  @('Codex',       'USERPROFILE',  '.codex\tmp'),
  @('Codex',       'LOCALAPPDATA', 'Codex\Logs'),
  @('Codex',       'LOCALAPPDATA', 'codex-ui-updater'),
  @('Claude',      'USERPROFILE',  '.claude\cache'),
  @('Claude',      'USERPROFILE',  '.claude\logs'),
  @('Claude',      'USERPROFILE',  '.claude\tmp'),
  @('Claude',      'APPDATA',      'Claude\Cache'),
  @('Claude',      'APPDATA',      'Claude\Code Cache'),
  @('Claude',      'APPDATA',      'Claude\GPUCache'),
  @('Claude',      'APPDATA',      'Claude\logs'),
  @('Qwen',        'USERPROFILE',  '.qwenworkcn\cache'),
  @('Qwen',        'USERPROFILE',  '.qwenworkcn\logs'),
  @('Qwen',        'USERPROFILE',  '.qwenworkcn\tmp'),
  @('Qwen',        'LOCALAPPDATA', 'qwen-work-cn-updater'),
  @('Trae',        'APPDATA',      'Trae\Cache'),
  @('Trae',        'APPDATA',      'Trae\Code Cache'),
  @('Trae',        'APPDATA',      'Trae\CachedData'),
  @('Trae',        'APPDATA',      'Trae\GPUCache'),
  @('Trae',        'APPDATA',      'Trae\CachedExtensionVSIXs'),
  @('Trae',        'APPDATA',      'Trae\Crashpad'),
  @('Trae',        'APPDATA',      'Trae\logs'),
  @('Kiro',        'APPDATA',      'Kiro\Cache'),
  @('Kiro',        'APPDATA',      'Kiro\CachedData'),
  @('Kiro',        'APPDATA',      'Kiro\GPUCache'),
  @('Kiro',        'APPDATA',      'Kiro\GrShaderCache'),
  @('Kiro',        'APPDATA',      'Kiro\ShaderCache'),
  @('Kiro',        'APPDATA',      'Kiro\logs'),
  @('Kimi',        'APPDATA',      'Kimi\Cache'),
  @('Kimi',        'APPDATA',      'Kimi\Code Cache'),
  @('Kimi',        'APPDATA',      'Kimi\GPUCache'),
  @('Kimi',        'APPDATA',      'Kimi\logs'),
  @('Kimi',        'USERPROFILE',  '.kimi\cache'),
  @('Kimi',        'USERPROFILE',  '.kimi\logs'),
  @('Pi',          'APPDATA',      'Pi\Cache'),
  @('Pi',          'APPDATA',      'Pi\logs'),
  @('Pi',          'USERPROFILE',  '.pi\cache'),
  @('Pi',          'USERPROFILE',  '.pi\logs'),
  @('ZCode',       'APPDATA',      'ZCode\Cache'),
  @('ZCode',       'APPDATA',      'ZCode\GPUCache'),
  @('ZCode',       'APPDATA',      'ZCode\logs'),
  @('ZCode',       'USERPROFILE',  '.zcode\cache'),
  @('ZCode',       'USERPROFILE',  '.zcode\logs'),
  @('Cursor',      'APPDATA',      'Cursor\Cache'),
  @('Cursor',      'APPDATA',      'Cursor\Code Cache'),
  @('Cursor',      'APPDATA',      'Cursor\CachedData'),
  @('Cursor',      'APPDATA',      'Cursor\CachedExtensionVSIXs'),
  @('Cursor',      'APPDATA',      'Cursor\GPUCache'),
  @('Cursor',      'APPDATA',      'Cursor\logs'),
  @('Cursor',      'LOCALAPPDATA', 'cursor-updater'),
  @('Windsurf',    'APPDATA',      'Windsurf\Cache'),
  @('Windsurf',    'APPDATA',      'Windsurf\Code Cache'),
  @('Windsurf',    'APPDATA',      'Windsurf\CachedData'),
  @('Windsurf',    'APPDATA',      'Windsurf\GPUCache'),
  @('Windsurf',    'APPDATA',      'xinghuowindsurf\Cache'),
  @('Windsurf',    'APPDATA',      'xinghuowindsurf\Code Cache'),
  @('Windsurf',    'APPDATA',      'xinghuowindsurf\CachedData'),
  @('Windsurf',    'APPDATA',      'xinghuowindsurf\GPUCache'),
  @('Windsurf',    'LOCALAPPDATA', 'xinghuowindsurf-updater'),
  @('Gemini',      'APPDATA',      'gemini\Cache'),
  @('Gemini',      'APPDATA',      'gemini\Code Cache'),
  @('Gemini',      'APPDATA',      'gemini\GPUCache'),
  @('Gemini',      'APPDATA',      'gemini\logs'),
  @('Chatbox',     'APPDATA',      'xyz.chatboxapp.app\Cache'),
  @('Chatbox',     'APPDATA',      'xyz.chatboxapp.app\DawnCache'),
  @('Chatbox',     'APPDATA',      'xyz.chatboxapp.app\GPUCache'),
  @('Chatbox',     'LOCALAPPDATA', 'xyz.chatboxapp.app-updater'),
  @('Cherry Studio','APPDATA',     'CherryStudio\Cache'),
  @('Cherry Studio','APPDATA',     'CherryStudio\Code Cache'),
  @('Cherry Studio','APPDATA',     'CherryStudio\GPUCache'),
  @('Cherry Studio','APPDATA',     'CherryStudio\logs'),
  @('Copilot',     'USERPROFILE',  '.copilot\cache'),
  @('Copilot',     'USERPROFILE',  '.copilot\logs')
)

$rows = foreach ($r in $rules) {
  $base = [Environment]::GetEnvironmentVariable($r[1])
  if (-not $base) { continue }
  $p = Join-Path $base $r[2]
  if (-not (Test-Path -LiteralPath $p)) { continue }
  $files = @(Get-ChildItem -LiteralPath $p -Recurse -File -Force -ErrorAction SilentlyContinue)
  [pscustomobject]@{
    Tool   = $r[0]
    SizeMB = [math]::Round((($files | Measure-Object Length -Sum).Sum) / 1MB, 1)
    Files  = $files.Count
    Path   = $p
    _files = $files
  }
}

if (-not $rows) { '没有发现任何 AI 工具缓存目录。'; return }

# ---- 卸载残留（-Residue 才启用）----
# 只在「程序确实不在了」时才整目录处理；会话/项目/工作成果所在子目录永远保留。
$keepNames = @('sessions', 'projects', 'blobs', 'file-history', 'User', '.doubao', 'skills', 'artifacts')

# 三重证据都指向「不在了」才算残留：没有进程、没有主程序、数据 90 天没动过。
function Test-ToolGone {
  param([string]$Name, [string]$Dir)
  if (Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like "*$Name*" }) { return $false }
  foreach ($base in @(
      (Join-Path $env:LOCALAPPDATA "Programs\$Name"),
      (Join-Path $env:LOCALAPPDATA $Name),
      (Join-Path $env:ProgramFiles $Name),
      (Join-Path ${env:ProgramFiles(x86)} $Name))) {
    if ((Test-Path -LiteralPath $base) -and
        (Get-ChildItem -LiteralPath $base -Recurse -Depth 2 -Filter *.exe -ErrorAction SilentlyContinue)) { return $false }
  }
  if ((Get-Item -LiteralPath $Dir).LastWriteTime -gt (Get-Date).AddDays(-90)) { return $false }
  return $true
}

$residueRows = @()
if ($Residue) {
  $candidates = @(
    @{ Tool = 'Trae';          Name = 'Trae';          Dir = "$env:APPDATA\Trae" },
    @{ Tool = 'Kiro';          Name = 'Kiro';          Dir = "$env:APPDATA\Kiro" },
    @{ Tool = 'Cursor';        Name = 'Cursor';        Dir = "$env:APPDATA\Cursor" },
    @{ Tool = 'Windsurf';      Name = 'Windsurf';      Dir = "$env:APPDATA\Windsurf" },
    @{ Tool = 'Windsurf(星火)'; Name = 'xinghuo-windsurf';          Dir = "$env:APPDATA\xinghuowindsurf" },
    @{ Tool = 'Gemini';        Name = 'Gemini';        Dir = "$env:APPDATA\gemini" },
    @{ Tool = 'Chatbox';       Name = 'xyz.chatboxapp.app';       Dir = "$env:APPDATA\xyz.chatboxapp.app" },
    @{ Tool = 'Cherry Studio'; Name = 'CherryStudio'; Dir = "$env:APPDATA\CherryStudio" },
    @{ Tool = 'Claude';        Name = 'Claude';        Dir = "$env:APPDATA\Claude" },
    @{ Tool = 'Devin';         Name = 'Devin';         Dir = "$env:APPDATA\Devin" },
    @{ Tool = 'Codex';         Name = 'Codex';         Dir = "$env:LOCALAPPDATA\Codex" },
    @{ Tool = '豆包';           Name = 'Doubao';          Dir = "$env:LOCALAPPDATA\Doubao" },
    @{ Tool = '豆包工作';       Name = 'Doubao';          Dir = "$env:LOCALAPPDATA\DoubaoWork" }
  )
  foreach ($c in $candidates) {
    if (-not (Test-Path -LiteralPath $c.Dir)) { continue }
    if (-not (Test-ToolGone -Name $c.Name -Dir $c.Dir)) { continue }
    $files = @(Get-ChildItem -LiteralPath $c.Dir -Recurse -File -Force -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -notmatch ('\\(' + ($keepNames -join '|') + ')\\') })
    if ($files.Count -eq 0) { continue }
    $residueRows += [pscustomobject]@{
      Tool   = $c.Tool + '(已卸载残留)'
      SizeMB = [math]::Round((($files | Measure-Object Length -Sum).Sum) / 1MB, 1)
      Files  = $files.Count
      Path   = $c.Dir
      _files = $files
    }
  }
}

# ---- 微信 / QQ（数据目录常被移到别的盘，运行时解析）----
function Get-AbsTargets {
  $list = @()
  function AddAbs($tool, $path) {
    if ($path -and (Test-Path -LiteralPath $path)) { $script:__hit += [pscustomobject]@{ Tool = $tool; Path = $path } }
  }
  $script:__hit = @()

  $tencent = Join-Path $env:APPDATA 'Tencent'
  AddAbs '微信' (Join-Path $tencent 'xwechat\xplugin\Plugins')
  AddAbs '微信' (Join-Path $tencent 'xwechat\radium\cache')
  AddAbs '微信' (Join-Path $tencent 'xwechat\radium\crashpad')
  AddAbs 'QQ'   (Join-Path $tencent 'QQ\libcef')
  AddAbs 'QQ'   (Join-Path $tencent 'QQ\webkitex_cache')
  AddAbs 'QQ'   (Join-Path $tencent 'QQTempSys')
  AddAbs '腾讯会议' (Join-Path $tencent 'WeMeet\Global')
  AddAbs '腾讯会议' (Join-Path $tencent 'WeMeet\Logs')

  $roots = @()
  $cfg = Join-Path $tencent 'xwechat\config'
  if (Test-Path -LiteralPath $cfg) {
    Get-ChildItem -LiteralPath $cfg -Filter *.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | ForEach-Object {
      Get-Content -LiteralPath $_.FullName -ErrorAction SilentlyContinue | Where-Object { $_ -match 'xwechat_files' } | ForEach-Object {
        $v = ($_ -split '=', 2)[1]
        if ($v) { $roots += $v.Trim().Trim('"') }
      }
    }
  }
  foreach ($name in 'xwechat_files', 'WeChat Files') {
    $d = Join-Path $env:USERPROFILE "Documents\$name"
    if (Test-Path -LiteralPath $d) { $roots += $d }
  }
  foreach ($drive in (Get-PSDrive -PSProvider FileSystem -ErrorAction SilentlyContinue | Where-Object { $_.Free -ne $null })) {
    $base = $drive.Root
    foreach ($name in 'xwechat_files', 'WeChat Files') {
      Get-ChildItem -LiteralPath $base -Directory -Depth 1 -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -ieq $name } | ForEach-Object { $roots += $_.FullName }
    }
  }
  $roots = $roots | Where-Object { $_ } | Select-Object -Unique

  foreach ($root in $roots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    Get-ChildItem -LiteralPath $root -Directory -ErrorAction SilentlyContinue | Where-Object {
      (Test-Path -LiteralPath (Join-Path $_.FullName 'db_storage')) -or (Test-Path -LiteralPath (Join-Path $_.FullName 'msg'))
    } | ForEach-Object {
      AddAbs '微信' (Join-Path $_.FullName 'cache')
      AddAbs '微信' (Join-Path $_.FullName 'temp')
      AddAbs '微信' (Join-Path $_.FullName 'business\xweb')
    }
    AddAbs '微信' (Join-Path $root 'Applet')
    AddAbs '微信' (Join-Path $root 'All Users\Applet')
  }
  return $script:__hit
}

$absRows = foreach ($t in (Get-AbsTargets)) {
  $files = @(Get-ChildItem -LiteralPath $t.Path -Recurse -File -Force -ErrorAction SilentlyContinue)
  [pscustomobject]@{
    Tool   = $t.Tool
    SizeMB = [math]::Round((($files | Measure-Object Length -Sum).Sum) / 1MB, 1)
    Files  = $files.Count
    Path   = $t.Path
    _files = $files
  }
}
$rows = @($rows) + @($absRows)

$summary = $rows | Group-Object Tool |
  ForEach-Object { [pscustomobject]@{ Tool = $_.Name; SizeMB = [math]::Round((($_.Group | Measure-Object SizeMB -Sum).Sum), 1) } } |
  Sort-Object SizeMB -Descending
$summary | Format-Table -AutoSize
"合计约 {0:N1} MB，{1} 个缓存目录" -f (($rows | Measure-Object SizeMB -Sum).Sum), $rows.Count

if ($residueRows) {
  '---- 卸载残留 ----'
  $residueRows | Select-Object Tool, SizeMB, Path | Format-Table -AutoSize
  "额外可释放 {0:N1} MB（保留 sessions / projects / blobs / file-history / User）" -f (($residueRows | Measure-Object SizeMB -Sum).Sum)
}

if ($DryRun) { '（预览模式，未删除任何文件）'; return }
if (-not $Yes) {
  if ((Read-Host '确认清理？(y/N)') -notmatch '^(y|yes)$') { '已取消。'; return }
}

$freed = 0; $deleted = 0; $skipped = 0
foreach ($r in ($rows + $residueRows)) {
  foreach ($f in $r._files) {
    try {
      $len = $f.Length
      Remove-Item -LiteralPath $f.FullName -Force -ErrorAction Stop
      $freed += $len; $deleted++
    } catch { $skipped++ }
  }
}
"已删除 {0} 个文件，释放 {1:N1} MB；{2} 个文件被占用或无权访问，已跳过。" -f $deleted, ($freed / 1MB), $skipped



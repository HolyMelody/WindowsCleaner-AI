# 还原清理
# 读取清理清单（%APPDATA%\wc.dyblog.online\last-clean.tsv），
# 在当前用户的回收站记录里按原始路径反查，把对应 $R 文件复制回原处。
#
# 只扫描最近一段时间记录（默认 24 小时），因为回收站可能积累几十万条，
# 全量扫描会非常慢。
#
# 用法：
#   .\恢复清理.ps1 -DryRun            # 只列出能还原什么
#   .\恢复清理.ps1                    # 还原清单里记录的路径
#   .\恢复清理.ps1 -Hours 72          # 扩大时间窗
#   .\恢复清理.ps1 -RestoreAll        # 还原时间窗内全部条目（慎用）
[CmdletBinding()]
param(
  [switch]$DryRun,
  [switch]$RestoreAll,
  [int]$Hours = 24
)

$ErrorActionPreference = 'Continue'
$manifest = Join-Path $env:APPDATA 'wc.dyblog.online\last-clean.tsv'
$cutoff = (Get-Date).AddHours(-$Hours)
if ((Test-Path -LiteralPath $manifest) -and -not $RestoreAll) {
  # 清单写入时间就是清理时间，用它收窄时间窗，避免扫描几十万条历史记录
  $manifestTime = (Get-Item -LiteralPath $manifest).LastWriteTime.AddMinutes(-10)
  if ($manifestTime -gt $cutoff) { $cutoff = $manifestTime }
}

$targets = @{}
if (-not $RestoreAll) {
  if (-not (Test-Path -LiteralPath $manifest)) {
    "没有找到清理清单：$manifest"
    "如需还原时间窗内的全部条目，加 -RestoreAll。"
    return
  }
  Get-Content -LiteralPath $manifest -ErrorAction SilentlyContinue | ForEach-Object {
    # 清单是三列「字节 \t 来源 \t 路径」（旧版两列「字节 \t 路径」）。路径必须取最后一列：
    # 早先按「第二列之后全切」取，拿到的头一段是来源标签，整份清单一条都匹配不上。
    $parts = $_ -split "`t"
    if ($parts.Count -ge 2) {
      $p = $parts[-1].Trim()
      if (-not $p) { return }
      # 老清单记的是 verbatim 路径（`\\?\c:\users\…`），回收站 $I 里是 `C:\Users\…`；
      # 两边先统一形态再进字典，否则老记录一条都匹配不上。
      if ($p -match '^\\\\\?\\UNC\\(.*)$') { $p = '\\' + $matches[1] }
      elseif ($p -match '^\\\\\?\\(.*)$') { $p = $matches[1] }
      $targets[$p.ToLower()] = $true
    }
  }
  if ($targets.Count -eq 0) { "清理清单为空。"; return }
  "清单条目：$($targets.Count)，时间窗：最近 $Hours 小时"
}

function Read-RecycleRecord {
  param([string]$Path)
  $bytes = [IO.File]::ReadAllBytes($Path)
  if ($bytes.Length -lt 28) { return $null }
  $version = $bytes[0]
  $size = [BitConverter]::ToInt64($bytes, 8)
  if ($version -eq 2) { $chars = [BitConverter]::ToInt32($bytes, 24); $offset = 28 }
  else { $chars = 260; $offset = 24 }
  if ($chars -le 0) { return $null }
  $byteCount = $chars * 2
  if ($offset + $byteCount -gt $bytes.Length) { $byteCount = $bytes.Length - $offset }
  $original = [Text.Encoding]::Unicode.GetString($bytes, $offset, $byteCount).TrimEnd([char]0)
  if (-not $original) { return $null }
  [pscustomobject]@{ Original = $original; Size = $size }
}

$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$restored = 0; $restoredBytes = 0; $skipped = 0; $scanned = 0

foreach ($drive in (Get-PSDrive -PSProvider FileSystem -ErrorAction SilentlyContinue | Where-Object { $_.Free -ne $null })) {
  $sidDir = Join-Path (Join-Path $drive.Root '$Recycle.Bin') $sid
  if (-not (Test-Path -LiteralPath $sidDir)) { continue }

  # 只取时间窗内的 $I 记录，避免逐条读几十万个文件。
  # 回收站目录本身可能读不了（本机 E 卷实测：SID 子目录 ACL 拒绝普通用户，枚举直接抛
  # UnauthorizedAccessException，整份脚本当场崩掉）。这种情况只跳过这个盘的回收站，
  # 不能让一次枚举失败断掉其它盘的可还原条目。
  $records = @()
  try {
    $records = @([IO.Directory]::EnumerateFiles($sidDir, '$I*'))
  } catch {
    "  [跳过] $($drive.Name): 回收站目录不可读：$($_.Exception.Message.Split([Environment]::NewLine)[0])"
    continue
  }
  foreach ($info in $records) {
    try {
      $fileInfo = [IO.FileInfo]::new($info)
      if ($fileInfo.LastWriteTime -lt $cutoff) { continue }
      $scanned++
      if (-not $RestoreAll -and $restored -ge $targets.Count) { break }
      $record = Read-RecycleRecord -Path $info
      if (-not $record) { continue }
      if (-not $RestoreAll -and -not $targets.ContainsKey($record.Original.ToLower())) { continue }

      $payload = [IO.Path]::Combine($sidDir, '$R' + [IO.Path]::GetFileName($info).Substring(2))
      if (-not [IO.File]::Exists($payload) -and -not [IO.Directory]::Exists($payload)) { $skipped++; continue }

      $dest = $record.Original
      if ([IO.File]::Exists($dest) -or [IO.Directory]::Exists($dest)) { $dest = "$dest (restored)" }
      $parent = Split-Path -Path $dest -Parent

      if ($DryRun) {
        "可还原 {0,10:N1} MB  {1}" -f ($record.Size / 1MB), $record.Original
        $restored++; $restoredBytes += $record.Size
        continue
      }
      try {
        if ($parent -and -not [IO.Directory]::Exists($parent)) { [void][IO.Directory]::CreateDirectory($parent) }
        Copy-Item -LiteralPath $payload -Destination $dest -Recurse -Force -ErrorAction Stop
        Remove-Item -LiteralPath $payload -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $info -Force -ErrorAction SilentlyContinue
        $restored++; $restoredBytes += $record.Size
      } catch { $skipped++ }
    } catch { $skipped++ }
  }
}

if ($DryRun) {
  "扫描 {0} 条记录，可还原 {1} 项，共 {2:N1} MB（预览模式，未改动任何文件）" -f $scanned, $restored, ($restoredBytes / 1MB)
} else {
  "扫描 {0} 条记录，已还原 {1} 项，{2:N1} MB；{3} 项跳过。" -f $scanned, $restored, ($restoredBytes / 1MB), $skipped
}

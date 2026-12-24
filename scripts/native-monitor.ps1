# native-monitor.ps1 —— Windows 原生监控原语实测（1060 次采样，零外部依赖）
# 判据：能不能用 Windows 自带计数把「删不掉 / 卡在 IO / 抖内存」讲清楚，
#       并且开销小到能 1 秒级常驻。
# 用法：pwsh -NoProfile -File scripts\native-monitor.ps1 -ProcessId <pid> -Seconds 60 [-Drive C]
# 输出：一行表头 + 每秒一行 CSV，末尾给出统计（交给 testlogs/ 记账）

param(
  [Parameter(Mandatory=$true)][int]$ProcessId,
  [int]$Seconds = 60,
  [string]$Drive = 'C',
  [string]$OutCsv = ''
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Diagnostics.PerformanceCounter -ErrorAction SilentlyContinue
$asm = @'
using System;
using System.Runtime.InteropServices;
public static class NativeMon {
  [StructLayout(LayoutKind.Sequential)]
  public struct IO_COUNTERS { public ulong ReadOperationCount, WriteOperationCount, OtherOperationCount, ReadTransferCount, WriteTransferCount, OtherTransferCount; }
  [StructLayout(LayoutKind.Sequential)]
  public struct PROCESS_MEMORY_COUNTERS_EX {
    public uint cb; public uint PageFaultCount; public UIntPtr PeakWorkingSetSize; public UIntPtr WorkingSetSize;
    public UIntPtr QuotaPeakPagedPoolUsage; public UIntPtr QuotaPagedPoolUsage; public UIntPtr QuotaPeakNonPagedPoolUsage;
    public UIntPtr QuotaNonPagedPoolUsage; public UIntPtr PagefileUsage; public UIntPtr PeakPagefileUsage; public UIntPtr PrivateUsage; public UIntPtr Reserved; }
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GetProcessIoCounters(IntPtr h, out IO_COUNTERS c);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool CloseHandle(IntPtr h);
  [DllImport("psapi.dll", SetLastError=true)] public static extern bool GetProcessMemoryInfo(IntPtr h, out PROCESS_MEMORY_COUNTERS_EX c, uint cb);
}
'@
if (-not ('NativeMon' -as [type])) { Add-Type -TypeDefinition $asm }

$h = [NativeMon]::OpenProcess(0x1000 -bor 0x0400, $false, $ProcessId)   # QUERY_LIMITED_INFORMATION | QUERY_INFORMATION
if ($h -eq [IntPtr]::Zero) { throw "OpenProcess 失败 pid=$ProcessId 错误码=$([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }

$prev = New-Object NativeMon+IO_COUNTERS
[void][NativeMon]::GetProcessIoCounters($h, [ref]$prev)
$prevCpuMs = -1
$pc = $null
try { $pc = New-Object System.Diagnostics.PerformanceCounter("Process", "IO Data Bytes/sec", (Get-Process -Id $ProcessId).ProcessName, $true) } catch { }

$rows = @()
$samples = 0
while ($samples -lt $Seconds) {
  Start-Sleep -Milliseconds 1000
  $now = New-Object NativeMon+IO_COUNTERS
  $okIo = [NativeMon]::GetProcessIoCounters($h, [ref]$now)
  $mem = New-Object NativeMon+PROCESS_MEMORY_COUNTERS_EX
  $mem.cb = [uint32][Runtime.InteropServices.Marshal]::SizeOf($mem)
  $okMem = [NativeMon]::GetProcessMemoryInfo($h, [ref]$mem, $mem.cb)
  $free = (Get-PSDrive -Name $Drive).Free
  $samples++
  $procObj = $null; try { $procObj = Get-Process -Id $ProcessId } catch { }
  # cpu 用增量算：上一秒到这一秒的 CPU 毫秒增量 / 1000 = 占单核百分比
  $cpuMs = if ($procObj) { try { $procObj.TotalProcessorTime.TotalMilliseconds } catch { -1 } } else { -1 }
  $cpuPctCore = if ($cpuMs -ge 0 -and $prevCpuMs -ge 0) { [math]::Round(($cpuMs - $prevCpuMs)/10,1) } else { -1 }
  $prevCpuMs = $cpuMs
  $obj = [pscustomobject]@{
    t = $samples
    ioRead = [int64]($now.ReadTransferCount - $prev.ReadTransferCount)      # 字节/秒，来自 IO 计数器
    ioWrite = [int64]($now.WriteTransferCount - $prev.WriteTransferCount)
    ioReadOps = [int64]($now.ReadOperationCount - $prev.ReadOperationCount)  # 次/秒
    ioWriteOps = [int64]($now.WriteOperationCount - $prev.WriteOperationCount)
    perfIo = if ($pc) { try { [int64]$pc.NextValue() } catch { -1 } } else { -1 }
    wsMB = if ($okMem) { [math]::Round([double]$mem.WorkingSetSize.ToUInt64()/1MB,1) } else { -1 }
    privMB = if ($okMem) { [math]::Round([double]$mem.PrivateUsage.ToUInt64()/1MB,1) } else { -1 }
    pageFaults = if ($okMem) { [int64]$mem.PageFaultCount } else { -1 }
    cpuPctCore = $cpuPctCore
    diskFreeGB = [math]::Round([double]$free/1GB,2)
  }
  $rows += $obj
  if ($OutCsv) { $obj | Export-Csv -LiteralPath $OutCsv -NoTypeInformation -Append -Encoding UTF8 }
  $prev = $now
}
[void][NativeMon]::CloseHandle($h)

$rows | Format-Table -AutoSize
[pscustomobject]@{
  samples = $rows.Count
  ioReadMB = [math]::Round(($rows | Measure-Object ioRead -Sum).Sum/1MB,2)
  ioWriteMB = [math]::Round(($rows | Measure-Object ioWrite -Sum).Sum/1MB,2)
  ioOpsSum = ($rows | Measure-Object ioReadOps -Sum).Sum + ($rows | Measure-Object ioWriteOps -Sum).Sum
  wsDeltaMB = [math]::Round(($rows[-1].wsMB - $rows[0].wsMB),1)
  perfIoMismatchRows = ($rows | Where-Object { $_.perfIo -gt 0 -and [math]::Abs($_.perfIo - ($_.ioRead + $_.ioWrite)) -gt 200000 }).Count
} | Format-List


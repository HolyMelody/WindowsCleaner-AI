<# capture-preview.ps1 -- launch a Dustless read-only preview, photograph the window, close it.

Why: the readiness report only says "READY_FOR_MANUAL_GUI_REVIEW"; a human/AI review needs
pixels, not a self-report. This script never scans, cleans, or writes to journals -- it only
starts a --*-preview mode, screenshots that one window, and terminates it.

Usage:
  pwsh -NoProfile -File scripts\capture-preview.ps1 -Exe <exe> -Mode home|rules|disk -Out <png>
  optional: -Extra @('--preview-busy')  -WaitSeconds 8

Output: writes the PNG and prints the window rect + file size.
#>

param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][ValidateSet('home','rules','disk')][string]$Mode,
  [Parameter(Mandatory)][string]$Out,
  [string[]]$Extra = @(),
  [int]$WaitSeconds = 8
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class WinShot {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
}
'@

# 150% DPI 的机器上，不声明 DPI 感知的话 GetWindowRect 返回逻辑坐标、CopyFromScreen 用物理
# 像素，截图会整体偏移并裁掉右/下边（第一版就踩了这个：截到 1200x800 却露出别的窗口）。
[WinShot]::SetProcessDPIAware() | Out-Null

switch ($Mode) {
  'home'  { $flag = '--home-preview' }
  'rules' { $flag = '--rules-preview' }
  'disk'  { $flag = '--disk-preview' }
}

$args = @($flag) + $Extra
$p = Start-Process -FilePath $Exe -ArgumentList $args -PassThru
Start-Sleep -Seconds $WaitSeconds
$p.Refresh()
if ($p.HasExited) {
  Write-Host ("process exited early, exit code {0}" -f $p.ExitCode)
  exit 3
}

[WinShot]::ShowWindow($p.MainWindowHandle, 9) | Out-Null   # SW_RESTORE
[WinShot]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
Start-Sleep -Seconds 2

$rect = New-Object WinShot+RECT
if (-not [WinShot]::GetWindowRect($p.MainWindowHandle, [ref]$rect)) { throw 'GetWindowRect failed' }
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
if ($w -le 0 -or $h -le 0) { throw "bad window rect: ${w}x${h}" }
Write-Host ("window {0}x{1} at ({2},{3})" -f $w, $h, $rect.Left, $rect.Top)

# 用客户区（去掉标题栏与边框）截图：按整窗矩形截会把内容整体下移，底边被裁掉几十像素，
# 会被误读成"按钮被裁"这种假缺陷（本脚本第一版就这么误判过一次）。
$client = New-Object WinShot+RECT
[WinShot]::GetClientRect($p.MainWindowHandle, [ref]$client) | Out-Null
$pt = New-Object WinShot+POINT
$pt.X = 0; $pt.Y = 0
[WinShot]::ClientToScreen($p.MainWindowHandle, [ref]$pt) | Out-Null
$cw = $client.Right - $client.Left
$ch = $client.Bottom - $client.Top
Write-Host ("client {0}x{1} at ({2},{3})" -f $cw, $ch, $pt.X, $pt.Y)

$bmp = New-Object System.Drawing.Bitmap $cw, $ch
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($pt.X, $pt.Y, 0, 0, $bmp.Size)
$dir = Split-Path -Parent $Out
if ($dir -and -not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()

Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Write-Host ("saved {0} ({1:N0} B)" -f $Out, (Get-Item -LiteralPath $Out).Length)

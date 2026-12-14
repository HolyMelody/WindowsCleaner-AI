# Isolated D2 validation. Never clears the recycle bin. Leaves fixtures and evidence intact.
# powershell.exe -NoProfile -File scripts\test-restore-native.ps1 -Exe D:\Wu\_build\tgt-dbg\debug\omnisweep-native.exe -Out native\testlogs\restore-d2-2026-12-14.ndjson
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Out
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Get-D2BinState {
    $count = 0L
    $errors = [Collections.Generic.List[string]]::new()
    try {
        foreach ($directory in [IO.Directory]::EnumerateDirectories('E:\$Recycle.Bin')) {
            try {
                foreach ($entry in [IO.Directory]::EnumerateFileSystemEntries($directory)) { $count++ }
            } catch { $errors.Add($_.Exception.Message) }
        }
    } catch { $errors.Add($_.Exception.Message) }
    [ordered]@{ count = $count; errors = @($errors.ToArray()); scope = 'accessible E recycle-bin entries' }
}

function Get-D2MachineState {
    $cpu = $null
    $cpuError = $null
    try {
        $loads = @(Get-CimInstance -ClassName Win32_Processor | ForEach-Object { $_.LoadPercentage })
        if ($loads.Count -gt 0) { $cpu = ($loads | Measure-Object -Average).Average }
    } catch { $cpuError = $_.Exception.Message }
    [ordered]@{ timestamp = [DateTimeOffset]::Now.ToString('o'); bin = Get-D2BinState; free_bytes = (Get-PSDrive -Name E).Free; cpu_load_percent = $cpu; cpu_error = $cpuError }
}

function Get-D2IPaths {
    $paths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    if ([IO.Directory]::Exists($script:sidBin)) {
        foreach ($path in [IO.Directory]::EnumerateFiles($script:sidBin, '$I*')) { [void]$paths.Add($path) }
    }
    return ,$paths
}

function Find-D2Record {
    param([string]$Original, [Collections.Generic.HashSet[string]]$Before)
    $found = [Collections.Generic.List[object]]::new()
    foreach ($path in [IO.Directory]::EnumerateFiles($script:sidBin, '$I*')) {
        if ($Before.Contains($path)) { continue }
        try {
            $data = [IO.File]::ReadAllBytes($path)
            if ($data.Length -lt 28) { continue }
            $version = [BitConverter]::ToUInt64($data, 0)
            $offset = 24
            $chars = 260L
            if ($version -eq 2) { $offset = 28; $chars = [BitConverter]::ToUInt32($data, 24) }
            if ($version -ne 1 -and $version -ne 2) { continue }
            $length = [Math]::Min($chars * 2, $data.Length - $offset)
            if ($length -lt 2) { continue }
            $decoded = [Text.Encoding]::Unicode.GetString($data, $offset, [int]$length).Split([char]0)[0]
            if ([string]::Equals($decoded, $Original, [StringComparison]::OrdinalIgnoreCase)) {
                $found.Add([ordered]@{ i = $path; r = Join-Path $script:sidBin ('$R' + [IO.Path]::GetFileName($path).Substring(2)); original = $decoded; bytes = [BitConverter]::ToUInt64($data, 8); i_base64 = [Convert]::ToBase64String($data) })
            }
        } catch { continue }
    }
    if ($found.Count -ne 1) { throw "Expected one exact fixture recycle record, found $($found.Count) for $Original" }
    return $found[0]
}

function Get-D2Content {
    param([string]$Path)
    if ([IO.File]::Exists($Path)) {
        return ,@([ordered]@{ kind = 'file'; relative = ''; bytes = (Get-Item -LiteralPath $Path).Length; sha256 = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash })
    }
    if (-not [IO.Directory]::Exists($Path)) { return ,@() }
    $entries = [Collections.Generic.List[object]]::new()
    $entries.Add([ordered]@{ kind = 'directory'; relative = ''; bytes = 0; sha256 = $null })
    foreach ($entry in @(Get-ChildItem -LiteralPath $Path -Recurse -Force | Sort-Object -Property FullName)) {
        $relative = $entry.FullName.Substring($Path.TrimEnd('\').Length + 1)
        if ($entry.PSIsContainer) {
            $entries.Add([ordered]@{ kind = 'directory'; relative = $relative; bytes = 0; sha256 = $null })
        } else {
            $entries.Add([ordered]@{ kind = 'file'; relative = $relative; bytes = $entry.Length; sha256 = (Get-FileHash -LiteralPath $entry.FullName -Algorithm SHA256).Hash })
        }
    }
    return ,$entries.ToArray()
}

function Test-D2ContentEqual {
    param([object[]]$Left, [object[]]$Right)
    return (($Left | ConvertTo-Json -Depth 8 -Compress) -ceq ($Right | ConvertTo-Json -Depth 8 -Compress))
}

function Invoke-D2Restore {
    param([string]$IPath)
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $script:exePath
    $start.Arguments = '--restore-i "' + $IPath + '"'
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [Text.Encoding]::UTF8
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $start
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        [void]$process.Start()
        $stdoutTask = $process.StandardOutput.ReadToEndAsync()
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $timedOut = -not $process.WaitForExit(60000)
        if ($timedOut) { $process.Kill(); $process.WaitForExit() }
        $clock.Stop()
        return [ordered]@{ stdout = $stdoutTask.GetAwaiter().GetResult(); stderr = $stderrTask.GetAwaiter().GetResult(); exit_code = $process.ExitCode; timed_out = $timedOut; sys_ms = $clock.Elapsed.TotalMilliseconds }
    } finally { $process.Dispose() }
}

function Get-D2RestoreEvent {
    param([string]$Stdout)
    $events = @(
        foreach ($line in ($Stdout -split '\r?\n')) {
            if ([string]::IsNullOrWhiteSpace($line)) { continue }
            try {
                $item = $line | ConvertFrom-Json
                if ($item.PSObject.Properties['event'] -and $item.event -eq 'restore') { $item }
            } catch { continue }
        }
    )
    if ($events.Count -ne 1) { throw "Expected exactly one restore JSON event, found $($events.Count)" }
    return $events[0]
}

$exePath = (Resolve-Path -LiteralPath $Exe).Path
if (-not [IO.File]::Exists($exePath)) { throw 'Exe must name an existing executable file' }
$outPath = [IO.Path]::GetFullPath($Out)
if (-not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($outPath))) { throw 'Out parent directory must already exist' }
if (Test-Path -LiteralPath $outPath) { throw 'Out already exists. Choose a new evidence filename' }
if (-not [IO.Directory]::Exists('E:\DustlessTarget')) { [void][IO.Directory]::CreateDirectory('E:\DustlessTarget') }
$fixtureRoot = Join-Path 'E:\DustlessTarget' ('d2-' + [Guid]::NewGuid().ToString('N'))
if (Test-Path -LiteralPath $fixtureRoot) { throw 'Fixture path unexpectedly exists' }
[void][IO.Directory]::CreateDirectory($fixtureRoot)
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$sidBin = Join-Path 'E:\$Recycle.Bin' $sid
$exeInfo = Get-Item -LiteralPath $exePath
$profile = 'unknown'
if ($exePath -match '\\debug\\') { $profile = 'debug' }
if ($exePath -match '\\release\\') { $profile = 'release' }
$build = [ordered]@{ profile = $profile; exe = $exePath; sha256 = (Get-FileHash -LiteralPath $exePath -Algorithm SHA256).Hash; bytes = $exeInfo.Length; last_write_utc = $exeInfo.LastWriteTimeUtc.ToString('o'); file_version = $exeInfo.VersionInfo.FileVersion }
$hostInfo = [ordered]@{ powershell = $PSVersionTable.PSVersion.ToString(); process_id = $PID; user = [Security.Principal.WindowsIdentity]::GetCurrent().Name; sid = $sid; working_directory = (Get-Location).Path }
$lock = $null
$writer = $null
$failed = 0
try {
    # DeleteOnClose releases only this script's exclusively held lock, including on failure.
    $lock = [IO.FileStream]::new('E:\DustlessTarget\.measuring', [IO.FileMode]::CreateNew, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 4096, [IO.FileOptions]::DeleteOnClose)
    $lockText = [Text.Encoding]::UTF8.GetBytes("D2 fixture=$fixtureRoot pid=$PID")
    $lock.Write($lockText, 0, $lockText.Length)
    $lock.Flush()
    $outputStream = [IO.FileStream]::new($outPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
    $writer = [IO.StreamWriter]::new($outputStream, [Text.UTF8Encoding]::new($false))
    $writer.AutoFlush = $true
    Add-Type -AssemblyName Microsoft.VisualBasic

    # Probe this PowerShell process. Explicit SendToRecycleBin is not a context probe.
    $probeRoot = Join-Path $fixtureRoot 'probe-ctx'
    [void][IO.Directory]::CreateDirectory($probeRoot)
    1..40 | ForEach-Object { [IO.File]::WriteAllBytes((Join-Path $probeRoot "p$_.tmp"), [byte[]]::new(1024)) }
    $probeBefore = Get-D2MachineState
    $probeClock = [Diagnostics.Stopwatch]::StartNew()
    $probeOk = 0
    $probeErrors = [Collections.Generic.List[string]]::new()
    1..40 | ForEach-Object {
        try { [IO.File]::Delete((Join-Path $probeRoot "p$_.tmp")); $probeOk++ }
        catch { $probeErrors.Add($_.Exception.Message) }
    }
    $probeClock.Stop()
    $probeAfter = Get-D2MachineState
    $probeDelta = $probeAfter.bin['count'] - $probeBefore.bin['count']
    $ctx = 'ctx=unclassified'
    if ($probeOk -eq 40 -and $probeBefore.bin.errors.Count -eq 0 -and $probeAfter.bin.errors.Count -eq 0) {
        if ($probeDelta -eq 80) { $ctx = 'ctx=bin' }
        if ($probeDelta -eq 0) { $ctx = 'ctx=perm' }
    }
    $probePerItem = $null
    if ($probeOk -gt 0) { $probePerItem = $probeClock.Elapsed.TotalMilliseconds / $probeOk }
    $probe = [ordered]@{ ctx = $ctx; scope = 'this PowerShell process only; restore child process context not inferred'; api = 'System.IO.File.Delete'; item_count = 40; ok = $probeOk; sys_ms = $probeClock.Elapsed.TotalMilliseconds; per_item_ms = $probePerItem; bin_delta = $probeDelta; before = $probeBefore; after = $probeAfter; errors = @($probeErrors.ToArray()); path = $probeRoot }
    [IO.File]::WriteAllText((Join-Path $fixtureRoot 'probe-ctx.ndjson'), (($probe | ConvertTo-Json -Depth 12 -Compress) + [Environment]::NewLine), [Text.UTF8Encoding]::new($false))
    Write-Host "Probe $ctx, bin delta $probeDelta. Evidence root $fixtureRoot"

    foreach ($case in @('file', 'file-conflict', 'directory-conflict')) {
        $source = Join-Path $fixtureRoot ($case + '.fixture')
        $directory = $case -eq 'directory-conflict'
        if ($directory) {
            [void][IO.Directory]::CreateDirectory((Join-Path $source 'nested'))
            [void][IO.Directory]::CreateDirectory((Join-Path $source 'empty'))
            [IO.File]::WriteAllText((Join-Path $source 'nested\data.txt'), "payload $case $fixtureRoot", [Text.UTF8Encoding]::new($false))
        } else { [IO.File]::WriteAllText($source, "payload $case $fixtureRoot", [Text.UTF8Encoding]::new($false)) }
        $expected = Get-D2Content $source
        $beforeI = Get-D2IPaths
        $before = Get-D2MachineState
        $record = $null
        $afterRecycle = $null
        $processResult = $null
        $event = $null
        $actual = $null
        $actualContent = @()
        $payloadContent = @()
        $owners = [Collections.Generic.List[object]]::new()
        $errors = [Collections.Generic.List[string]]::new()
        $success = $false
        $fallback = $false
        try {
            if ($directory) {
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($source, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
            } else {
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($source, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
            }
            if (Test-Path -LiteralPath $source) { throw 'Fixture still exists after SendToRecycleBin' }
            $record = Find-D2Record -Original $source -Before $beforeI
            if (-not (Test-Path -LiteralPath $record.r)) { throw 'Exact recycle record has no payload' }
            $afterRecycle = Get-D2MachineState
            if ($case -ne 'file') {
                foreach ($ownerPath in @($source, ($source + ' (restored)'))) {
                    if ($directory) {
                        [void][IO.Directory]::CreateDirectory($ownerPath)
                        [IO.File]::WriteAllText((Join-Path $ownerPath 'owner.txt'), "owner $ownerPath", [Text.UTF8Encoding]::new($false))
                    } else { [IO.File]::WriteAllText($ownerPath, "owner $ownerPath", [Text.UTF8Encoding]::new($false)) }
                    $owners.Add([ordered]@{ path = $ownerPath; before = Get-D2Content $ownerPath; after = @(); unchanged = $false })
                }
            }
            $processResult = Invoke-D2Restore -IPath $record.i
            $event = Get-D2RestoreEvent -Stdout $processResult.stdout
            if (-not $event.PSObject.Properties['ok'] -or -not $event.ok) { throw 'Restore JSON reports failure' }
            if (-not $event.PSObject.Properties['path'] -or [string]::IsNullOrWhiteSpace($event.path)) { throw 'Restore JSON has no actual path' }
            $actual = [IO.Path]::GetFullPath([string]$event.path)
            if (-not $actual.StartsWith(($fixtureRoot + '\'), [StringComparison]::OrdinalIgnoreCase)) { throw 'Reported restore path is outside this fixture. It was not read' }
            $actualContent = Get-D2Content $actual
            if (-not (Test-D2ContentEqual $expected $actualContent)) { throw 'Restored bytes or directory structure differ from fixture' }
            if ($case -eq 'file' -and -not [string]::Equals($actual, $source, [StringComparison]::OrdinalIgnoreCase)) { throw 'Nonconflicting restore did not return to original path' }
            if ($processResult.timed_out -or $processResult.exit_code -ne 0) { throw 'Restore process failed or timed out' }
            if ((Test-Path -LiteralPath $record.r) -or (Test-Path -LiteralPath $record.i)) {
                $fallback = Test-Path -LiteralPath $record.r
                throw 'COM restore not accepted. Recycle payload or record remains, possibly copy fallback'
            }
            $success = $true
        } catch { $errors.Add($_.Exception.Message) }
        finally {
            foreach ($owner in $owners) {
                try {
                    $owner.after = Get-D2Content $owner.path
                    $owner.unchanged = Test-D2ContentEqual $owner.before $owner.after
                    if (-not $owner.unchanged) { $success = $false; $errors.Add("Owner content changed at $($owner.path)") }
                } catch { $success = $false; $errors.Add($_.Exception.Message) }
            }
            if ($record -and (Test-Path -LiteralPath $record.r)) {
                try { $payloadContent = Get-D2Content $record.r } catch { $errors.Add($_.Exception.Message) }
            }
            $after = Get-D2MachineState
            $sysMs = $null
            if ($processResult) { $sysMs = $processResult.sys_ms }
            $iExists = $null
            $rExists = $null
            if ($record) { $iExists = Test-Path -LiteralPath $record.i; $rExists = Test-Path -LiteralPath $record.r }
            $row = [ordered]@{ ctx = $ctx; ctx_scope = 'fixture PowerShell probe only'; restore_child_ctx = 'unprobed; restore does not establish delete context'; task = 'D2'; case = $case; timestamp = [DateTimeOffset]::Now.ToString('o'); item_count = 1; ok = $success; sys_ms = $sysMs; per_item_ms = $sysMs; bin_delta = ($after.bin['count'] - $before.bin['count']); measurement = 'functional restore validation, CLI wall time only'; build = $build; host = $hostInfo; fixture_root = $fixtureRoot; source = $source; expected = $expected; actual = $actual; actual_content = $actualContent; owners = @($owners.ToArray()); recycle_record = $record; i_exists_after = $iExists; r_exists_after = $rExists; payload_content_after = $payloadContent; copy_fallback_observed = $fallback; process = $processResult; restore_event = $event; before = $before; after_recycle = $afterRecycle; after = $after; context_probe = $probe; errors = @($errors.ToArray()) }
            $writer.WriteLine(($row | ConvertTo-Json -Depth 20 -Compress))
            Write-Host "$case accepted=$success fallback=$fallback"
            if (-not $success) { $failed++ }
        }
    }
} finally {
    if ($writer) { $writer.Dispose() }
    if ($lock) { $lock.Dispose() }
}
Write-Host "Saved 3 case records to $outPath. Fixtures and recycle evidence are retained at $fixtureRoot"
if ($failed -gt 0) { exit 3 }
exit 0

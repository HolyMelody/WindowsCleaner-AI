param(
    [Parameter(Mandatory = $true)]
    [string]$ExePath,

    [Parameter(Mandatory = $true)]
    [string]$OutPath,

    [ValidateSet('auto', 'debug', 'release', 'unknown')]
    [string]$BuildProfile = 'auto'
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $ExePath).Path
$outFull = [System.IO.Path]::GetFullPath($OutPath)
$outParent = Split-Path -Parent $outFull
if ([string]::IsNullOrWhiteSpace($outParent)) {
    throw 'OutPath must resolve to a file inside an explicit directory.'
}
if (-not (Test-Path -LiteralPath $outParent)) {
    New-Item -ItemType Directory -Path $outParent -Force | Out-Null
}
if (Test-Path -LiteralPath $outFull) {
    throw "Refusing to overwrite existing protocol report: $outFull"
}
if ([System.IO.Path]::GetFileName($outFull) -eq '') {
    throw 'OutPath must name a file, not a directory.'
}

if ($BuildProfile -eq 'auto') {
    if ($exe -match '[\\/]release[\\/]') { $BuildProfile = 'release' }
    elseif ($exe -match '[\\/]debug[\\/]') { $BuildProfile = 'debug' }
    else { $BuildProfile = 'unknown' }
}

$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('.omnisweep-ai-protocol-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempRoot | Out-Null
$cases = [System.Collections.Generic.List[object]]::new()

function Invoke-ProtocolCase {
    param(
        [string]$Name,
        [string[]]$Arguments,
        [int]$ExpectedExitCode,
        [string]$ExpectedEvent,
        [switch]$ExpectError,
        [int]$ExpectErrorCode = 0
    )

    $stdoutPath = Join-Path $tempRoot ($Name + '.stdout')
    $stderrPath = Join-Path $tempRoot ($Name + '.stderr')
    $process = Start-Process -FilePath $exe -ArgumentList $Arguments -Wait -PassThru -NoNewWindow `
        -RedirectStandardOutput $stdoutPath -RedirectStandardError $stderrPath
    $stdoutText = [System.IO.File]::ReadAllText($stdoutPath)
    $stdoutLines = @($stdoutText -split "`r?`n")
    if ($stdoutText.EndsWith("`n") -or $stdoutText.EndsWith("`r")) {
        if ($stdoutLines.Count -gt 0 -and $stdoutLines[-1] -eq '') {
            if ($stdoutLines.Count -eq 1) { $stdoutLines = @() }
            else { $stdoutLines = @($stdoutLines[0..($stdoutLines.Count - 2)]) }
        }
    }
    $stderrText = Get-Content -LiteralPath $stderrPath -Raw -ErrorAction SilentlyContinue
    $parsed = [System.Collections.Generic.List[object]]::new()
    $jsonValid = $stdoutLines.Count -gt 0 -and @($stdoutLines | Where-Object { [string]::IsNullOrWhiteSpace($_) }).Count -eq 0
    foreach ($line in $stdoutLines) {
        try { $parsed.Add(($line | ConvertFrom-Json -ErrorAction Stop)) }
        catch { $jsonValid = $false }
    }
    $eventValid = $false
    if ($jsonValid -and $parsed.Count -gt 0) {
        if ($ExpectError) {
            $eventValid = $parsed.Count -eq 1 -and $parsed[0].event -eq 'error' `
                -and ($ExpectErrorCode -eq 0 -or $parsed[0].code -eq $ExpectErrorCode)
        } elseif ($ExpectedEvent -eq 'list') {
            $eventValid = $parsed.Count -eq 1 -and $parsed[0].tool -eq 'dustless' -and $null -ne $parsed[0].items
        } else {
            $eventValid = $parsed.Count -eq 1 -and $parsed[0].event -eq $ExpectedEvent
        }
    }
    $casePassed = $process.ExitCode -eq $ExpectedExitCode -and $jsonValid -and $eventValid
    $cases.Add([pscustomobject]@{
        name = $Name
        arguments = $Arguments
        expected_exit_code = $ExpectedExitCode
        exit_code = $process.ExitCode
        stdout_lines = $stdoutLines
        stderr = $stderrText
        every_stdout_line_is_json = $jsonValid
        expected_event_present = $eventValid
        passed = $casePassed
    })
}

try {
    Invoke-ProtocolCase -Name 'list' -Arguments @('--ai', 'list') -ExpectedExitCode 0 -ExpectedEvent 'list'
    Invoke-ProtocolCase -Name 'unknown_item' -Arguments @('--ai', 'clean', '--items', '__invalid_item__', '--dry-run') -ExpectedExitCode 2 -ExpectedEvent 'error' -ExpectError
    Invoke-ProtocolCase -Name 'invalid_budget' -Arguments @('--ai', 'clean', '--items', 'user_temp', '--dry-run', '--budget-ms', 'not-a-number') -ExpectedExitCode 2 -ExpectedEvent 'error' -ExpectError
    # Keep the correctly spelled preview flag as a safety guard even when
    # checking an older executable that silently ignores the misspelled flag.
    Invoke-ProtocolCase -Name 'misspelled_dryrun' -Arguments @('--ai', 'clean', '--items', 'user_temp', '--dry-run', '--dryrun') -ExpectedExitCode 2 -ExpectedEvent 'error' -ExpectError
    Invoke-ProtocolCase -Name 'progress_dry_run' -Arguments @('--ai', 'clean', '--items', 'user_temp', '--progress', '--dry-run') -ExpectedExitCode 0 -ExpectedEvent 'dry-run'

    # 退出码 4（需要提权）：整批项都属系统级目录、未提权。
    # 选 prefetch（needs_admin、非危险项）：0.24.1 起这批项在动任何目录之前就直接报 exit 4，
    # 不试删、没有副作用。旧产物会真删 4 KB 并返回 exit 0，所以本用例只在含该闸门的构建上成立。
    $skippedCases = [System.Collections.Generic.List[object]]::new()
    $isElevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($isElevated) {
        $skippedCases.Add([pscustomobject]@{
            name = 'clean_needs_admin'
            skip_reason = 'elevated_shell'
            note = 'Running elevated would turn this into a real deletion attempt; exit 4 cannot be observed here.'
        })
    } else {
        Invoke-ProtocolCase -Name 'clean_needs_admin' -Arguments @('--ai', 'clean', '--items', 'prefetch') -ExpectedExitCode 4 -ExpectedEvent 'error' -ExpectError -ExpectErrorCode 4
    }
    # 危险项（还原点 / 休眠文件 / 回收站 / 系统残留）在命令行没有人工确认通道：一律 exit 2 拒绝，不执行、不试删。
    Invoke-ProtocolCase -Name 'dangerous_refused' -Arguments @('--ai', 'clean', '--items', 'recycle_bin') -ExpectedExitCode 2 -ExpectedEvent 'error' -ExpectError

    $report = [pscustomobject]@{
        schema = 'omnisweep-ai-protocol-v1'
        created_local = [DateTimeOffset]::UtcNow.ToOffset([TimeSpan]::FromHours(8)).ToString('o')
        timezone = 'Asia/Shanghai'
        build_profile = $BuildProfile
        executable_modified_utc = (Get-Item -LiteralPath $exe).LastWriteTimeUtc.ToString('o')
        executable = $exe
        cases = $cases.ToArray()
        skipped_cases = $skippedCases.ToArray()
        exit4_needs_admin_verified = @($cases | Where-Object { $_.name -eq 'clean_needs_admin' -and $_.passed }).Count -eq 1
        passed = @($cases | Where-Object { -not $_.passed }).Count -eq 0
        p5_live_progress_stream_verified = $false
        note = 'The progress dry-run case verifies preview behavior only; no real clean task or live P5 progress stream was run.'
    }
    $json = $report | ConvertTo-Json -Depth 8
    # The report can be placed outside the repository, but existing files are
    # protected even if another process creates one after the initial check.
    $reportFile = [System.IO.File]::Open($outFull, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::Read)
    try {
        $reportBytes = [System.Text.UTF8Encoding]::new($false).GetBytes($json + [Environment]::NewLine)
        $reportFile.Write($reportBytes, 0, $reportBytes.Length)
        $reportFile.Flush()
    }
    finally { $reportFile.Dispose() }
    $report | Select-Object passed, build_profile, executable, p5_live_progress_stream_verified, @{Name='out_path';Expression={$outFull}} | Format-List
    if (-not $report.passed) { exit 1 }
}
finally {
    if (Test-Path -LiteralPath $tempRoot) {
        $resolvedTemp = [System.IO.Path]::GetFullPath($tempRoot)
        $tempBase = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd([char[]]@([System.IO.Path]::DirectorySeparatorChar, [System.IO.Path]::AltDirectorySeparatorChar))
        $resolvedParent = [System.IO.Path]::GetDirectoryName($resolvedTemp).TrimEnd([char[]]@([System.IO.Path]::DirectorySeparatorChar, [System.IO.Path]::AltDirectorySeparatorChar))
        $leaf = [System.IO.Path]::GetFileName($resolvedTemp)
        if (-not $resolvedParent.Equals($tempBase, [StringComparison]::OrdinalIgnoreCase) -or $leaf -notmatch '^\.omnisweep-ai-protocol-[0-9a-f]{32}$') {
            throw 'Refusing to remove a temporary directory outside the expected temp root.'
        }
        Remove-Item -LiteralPath $tempRoot -Recurse -Force
    }
}

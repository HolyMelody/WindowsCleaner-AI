# Summarize progress-event cadence and monotonicity from an existing native NDJSON trace.
# Example: pwsh -NoProfile -File scripts/analyze-progress-log.ps1 -Path native/testlogs/product-progress-2026-12-14.ndjson
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Path
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$inputPath = (Resolve-Path -LiteralPath $Path).Path
$rows = [Collections.Generic.List[object]]::new()
$lineNumber = 0
$invalidLines = [Collections.Generic.List[int]]::new()
foreach ($line in [IO.File]::ReadLines($inputPath)) {
    $lineNumber++
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    try {
        $event = $line | ConvertFrom-Json -ErrorAction Stop
        if ($event.event -eq 'progress') { $rows.Add($event) }
    } catch {
        $invalidLines.Add($lineNumber)
    }
}

$intervals = [Collections.Generic.List[double]]::new()
$regressions = [Collections.Generic.List[int]]::new()
$prior = $null
$index = 0
foreach ($event in $rows) {
    $index++
    if ($null -eq $event.t_ms -or $null -eq $event.frac) { continue }
    if ($null -ne $prior) {
        $gap = [double]$event.t_ms - [double]$prior.t_ms
        if ($gap -ge 0) { $intervals.Add($gap) }
        if ([double]$event.frac -lt [double]$prior.frac) { $regressions.Add($index) }
    }
    $prior = $event
}

$sorted = @($intervals | Sort-Object)
$medianGap = $null
$p95Gap = $null
$maxGap = $null
if ($sorted.Count -gt 0) {
    $middle = [int][Math]::Floor($sorted.Count / 2)
    if (($sorted.Count % 2) -eq 1) { $medianGap = $sorted[$middle] }
    else { $medianGap = ($sorted[$middle - 1] + $sorted[$middle]) / 2 }
    $p95Index = [Math]::Min($sorted.Count - 1, [int][Math]::Ceiling(0.95 * $sorted.Count) - 1)
    $p95Gap = $sorted[$p95Index]
    $maxGap = $sorted[-1]
}

$summary = [ordered]@{
    input = $inputPath
    progress_events = $rows.Count
    invalid_json_lines = @($invalidLines.ToArray())
    events_with_timing = @($rows | Where-Object { $null -ne $_.t_ms -and $null -ne $_.frac }).Count
    interval_count = $intervals.Count
    interval_ms = [ordered]@{ median = $medianGap; p95 = $p95Gap; max = $maxGap }
    fraction_regression_event_indexes = @($regressions.ToArray())
    final = if ($rows.Count -gt 0) {
        $last = $rows[$rows.Count - 1]
        [ordered]@{ t_ms = $last.t_ms; frac = $last.frac; stage = $last.stage; done_items = $last.done_items; total_items = $last.total_items; done_bytes = $last.done_bytes; total_bytes = $last.total_bytes }
    } else { $null }
    interpretation = 'Trace cadence only; this does not measure UI frame time or prove that progress was rendered.'
}
$summary | ConvertTo-Json -Depth 8
if ($invalidLines.Count -gt 0) { exit 2 }
if ($rows.Count -eq 0) { exit 3 }

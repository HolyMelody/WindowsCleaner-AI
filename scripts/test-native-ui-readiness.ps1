# Candidate assumptions: baseline 02e32cc; A0's current metadata/preview contract.
# Adjacent <exe stem>.build.json uses schema_version 1. Hash/size verify bytes only;
# source_commit is a before-build declaration, not proof of executable provenance.
# Existing preview fixtures cannot prove production failure/recovery behavior.
# Read-only preparation: never starts GUI, scans data, cleans files or edits journals.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [ValidatePattern('^[0-9a-fA-F]{40}$')][string]$ExpectedSourceCommit,
    [switch]$AllowDirtySource
)

# 宿主闸：ConvertFrom-Json -AsHashtable 要 PowerShell 6+。Windows PowerShell 5.1 会抛
# "parameter cannot be found"，旧版脚本把这条异常吞成 FAILED_NOT_READY/exit 1，
# 看上去像"产物不合规"，实际是宿主版本不对——两种失败必须能分开。
if ($PSVersionTable.PSVersion.Major -lt 6) {
    $host_msg = '必须用 pwsh 7（PowerShell 6+）：ConvertFrom-Json -AsHashtable 在 Windows PowerShell ' + $PSVersionTable.PSVersion.ToString() + ' 上不存在。这是宿主版本问题，不代表产物不合规。'
    [pscustomobject]@{ status = 'HOST_UNSUPPORTED'; exit_code = 2; detail = $host_msg } | ConvertTo-Json
    exit 2
}

$ErrorActionPreference = 'Stop'
$checks = [System.Collections.Generic.List[object]]::new()
$warnings = [System.Collections.Generic.List[string]]::new()
$actualHash = $null
$actualBytes = $null
$record = $null
$exePath = $null
$recordPath = $null
$failure = $null
function Assert-Ready([bool]$Condition, [string]$Name, [string]$Detail) {
    $checks.Add([ordered]@{ name = $Name; passed = $Condition; detail = $Detail })
    if (-not $Condition) { throw $Detail }
}
try {
    $file = Get-Item -LiteralPath $Exe
    Assert-Ready (-not $file.PSIsContainer -and $file.Extension -ieq '.exe') 'executable_file' 'Expected an existing .exe file.'
    $exePath = $file.FullName
    $recordPath = [System.IO.Path]::ChangeExtension($exePath, '.build.json')
    Assert-Ready (Test-Path -LiteralPath $recordPath -PathType Leaf) 'adjacent_record' ('Missing adjacent build record: ' + $recordPath)
    $record = Get-Content -LiteralPath $recordPath -Raw | ConvertFrom-Json -AsHashtable
    Assert-Ready ($record -is [System.Collections.IDictionary]) 'record_object' 'Build record must be a JSON object.'
    Assert-Ready ($record.schema_version -is [long] -and $record.schema_version -eq 1) 'schema' 'Expected build record schema_version 1.'
    Assert-Ready ($record.product -ceq 'Dustless' -and $record.ui -ceq 'Slint') 'product_ui' 'Expected Dustless / Slint identity.'
    Assert-Ready ($record.profile -in @('debug', 'release', 'release-fast')) 'profile' 'Expected debug, release or release-fast profile.'
    Assert-Ready ($record.artifact -is [string] -and [System.IO.Path]::IsPathFullyQualified($record.artifact)) 'artifact_path_format' 'Recorded artifact must be an absolute path.'
    Assert-Ready ([System.IO.Path]::GetFullPath($record.artifact) -ieq $exePath) 'artifact_path' 'Recorded artifact path differs from supplied executable; do not reuse a stale sidecar.'
    Assert-Ready ($record.artifact_sha256 -is [string] -and $record.artifact_sha256 -match '^[0-9a-fA-F]{64}$') 'hash_format' 'Expected artifact_sha256 hex string.'
    Assert-Ready ($record.artifact_bytes -is [long] -and $record.artifact_bytes -gt 0) 'size_format' 'Expected positive integer artifact_bytes.'
    $actualBytes = $file.Length
    Assert-Ready ($actualBytes -eq $record.artifact_bytes) 'size_match' 'Executable size differs from build record.'
    $actualHash = (Get-FileHash -LiteralPath $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-Ready ($actualHash -ieq $record.artifact_sha256) 'sha256_match' 'Executable SHA256 differs from build record.'
    Assert-Ready ($record.source_commit -is [string] -and $record.source_commit -match '^[0-9a-fA-F]{40}$') 'source_commit' 'Expected full 40-character source_commit.'
    Assert-Ready ($record.source_identity_scope -ceq 'before_build') 'source_scope' 'Expected source_identity_scope before_build.'
    Assert-Ready ($record.source_dirty -is [bool]) 'dirty_format' 'Expected boolean source_dirty.'
    Assert-Ready (-not $record.source_dirty -or $AllowDirtySource.IsPresent) 'source_clean' 'Dirty source requires explicit reviewed-candidate override -AllowDirtySource.'
    if ($ExpectedSourceCommit) {
        Assert-Ready ($record.source_commit -ieq $ExpectedSourceCommit) 'expected_commit' 'Recorded source commit differs from expected release commit.'
    } else {
        $warnings.Add('Source commit not pinned. Supply -ExpectedSourceCommit with A0-approved full SHA before final GUI acceptance.')
    }
    if ($record.source_dirty) { $warnings.Add('Dirty source allowed: source_commit does not identify uncommitted changes.') }
    $state = 'READY_FOR_MANUAL_GUI_REVIEW'
    $exitCode = 0
} catch {
    $state = 'FAILED_NOT_READY'
    $exitCode = 1
    $failure = $_.Exception.Message
}
# Argument suggestions only; nothing below invokes the executable.
$preview = @(
    [ordered]@{ name = 'home_three_modes'; arguments = @('--home-preview', '--preview-mode', '0'); repeat_modes = @(1, 2) },
    [ordered]@{ name = 'rules'; arguments = @('--rules-preview') },
    [ordered]@{ name = 'disk_idle'; arguments = @('--disk-preview') },
    [ordered]@{ name = 'disk_busy_fixture'; arguments = @('--disk-preview', '--preview-busy'); limitation = 'Existing design fixture only; not a production failure/recovery result.' }
)
$manual = @(
    'Verify the A0-approved executable path, full source SHA and this report before opening it.',
    'Read-only previews: check three Taiji modes, poetry, readable titles, resize, rounded hover/press/focus and keyboard navigation; preview window controls may only wire close.',
    'Scroll/search/expand rules; check selection/risk labels and single intended recycle/cleanup entry. Do not confirm cleanup.',
    'Failure assertion: missing/malformed/mismatched metadata must produce FAILED_NOT_READY with exit 1. Never launch that artifact.',
    'Production recovery is NOT exercised by previews. On an A0-approved existing journal only, inspect migration records/details and available rollback action without invoking it.',
    'For genuine known-folder failure evidence: error remains visible, destination/journal retained, failed cleanup not shown as done, rollback not routed through generic junction resume.',
    'Without a genuine failed journal mark recovery NOT_OBSERVED. Never fabricate production errors, journals or recovered status.'
)
[ordered]@{
    status = $state
    exit_code = $exitCode
    baseline = '02e32cc'
    executable = $exePath
    build_record = $recordPath
    actual_sha256 = $actualHash
    actual_bytes = $actualBytes
    source_commit = if ($record) { $record.source_commit } else { $null }
    expected_source_commit = $ExpectedSourceCommit
    checks = @($checks.ToArray())
    warnings = @($warnings.ToArray())
    failure = $failure
    gui_started = $false
    production_recovery = 'NOT_OBSERVED'
    preview_suggestions = $preview
    manual_assertions = $manual
} | ConvertTo-Json -Depth 6
exit $exitCode

#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Candidate,
    [Parameter(Mandatory)] [string] $ExpectedVersion,
    [string] $EvidenceRoot,
    [ValidateRange(1, 300)] [int] $TimeoutSeconds = 30
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-Check($Condition, [string] $Message) {
    if (-not $Condition) { throw $Message }
}

function Read-Json([string] $Name) {
    Get-Content -LiteralPath (Join-Path $runDirectory $Name) -Raw -Encoding UTF8 | ConvertFrom-Json
}

function Invoke-Candidate([string] $Case, [string[]] $Arguments, [int] $ExpectedExit) {
    $caseTemp = Join-Path $runDirectory "temp-$Case"
    [void][IO.Directory]::CreateDirectory($caseTemp)
    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $candidateFile.FullName
    $startInfo.WorkingDirectory = $runDirectory
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.EnvironmentVariables['TEMP'] = $caseTemp
    $startInfo.EnvironmentVariables['TMP'] = $caseTemp
    # The fixed fixture arguments contain no quotes or trailing backslashes.
    # Quoting them explicitly also works in Windows PowerShell 5.1.
    $startInfo.Arguments = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '

    $invocation = [ordered]@{ case = $Case; arguments = $Arguments; expectedExit = $ExpectedExit; exitCode = $null; timedOut = $false }
    $summary.invocations.Add($invocation)
    $candidateProcess = [Diagnostics.Process]::Start($startInfo)
    try {
        if (-not $candidateProcess.WaitForExit($TimeoutSeconds * 1000)) {
            $invocation.timedOut = $true
            if (-not $candidateProcess.HasExited) { $candidateProcess.Kill() }
            [void]$candidateProcess.WaitForExit(5000)
            throw "$Case timed out after $TimeoutSeconds seconds."
        }
        $invocation.exitCode = $candidateProcess.ExitCode
        Assert-Check ($invocation.exitCode -eq $ExpectedExit) "$Case returned $($invocation.exitCode), expected $ExpectedExit."
    } finally {
        $candidateProcess.Dispose()
    }
}

function Read-CheckedCsv([string] $Name, [string] $Header) {
    $path = Join-Path $runDirectory $Name
    $bytes = [IO.File]::ReadAllBytes($path)
    Assert-Check ($bytes.Length -ge 3 -and $bytes[0] -eq 239 -and $bytes[1] -eq 187 -and $bytes[2] -eq 191) "$Name needs a UTF-8 BOM."
    $text = [Text.UTF8Encoding]::new($false, $true).GetString($bytes, 3, $bytes.Length - 3)
    Assert-Check ($text.StartsWith($Header + "`r`n", [StringComparison]::Ordinal)) "$Name has an unexpected header."
    Assert-Check ($text.EndsWith("`r`n") -and $text -notmatch '(?<!\r)\n|\r(?!\n)') "$Name needs CRLF line endings."
    $rows = @(Import-Csv -LiteralPath $path -Encoding UTF8)
    Assert-Check ($rows.Count -eq 4) "$Name should contain the fixture root, subdirectory, and two files."
    $rows
}

$candidateFile = Get-Item -LiteralPath $Candidate
Assert-Check ($candidateFile -is [IO.FileInfo] -and $candidateFile.Extension -ieq '.exe') 'Candidate must be an existing EXE file.'
if (-not $EvidenceRoot) {
    $EvidenceRoot = Join-Path (Split-Path -Parent $PSScriptRoot) 'docs\evidence'
}
$evidenceDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($EvidenceRoot)
$runName = 'candidate-smoke-{0}-{1}' -f [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ'), [Guid]::NewGuid().ToString('N').Substring(0, 12)
$runDirectory = Join-Path $evidenceDirectory $runName
[void][IO.Directory]::CreateDirectory($runDirectory)
$summaryPath = Join-Path $runDirectory 'summary.json'
$summary = [ordered]@{
    startedUtc = [DateTimeOffset]::UtcNow.ToString('o')
    candidate = $candidateFile.FullName
    expectedVersion = $ExpectedVersion
    observedVersion = $null
    sizeBytes = $candidateFile.Length
    sha256 = $null
    sha256After = $null
    authenticodeStatus = $null
    signerThumbprint = $null
    windows = $null
    powershell = $PSVersionTable.PSVersion.ToString()
    automaticResult = 'failed'
    invocations = [Collections.Generic.List[object]]::new()
    passedChecks = [Collections.Generic.List[string]]::new()
    error = $null
}

try {
    $summary.sha256 = (Get-FileHash -LiteralPath $candidateFile.FullName -Algorithm SHA256).Hash
    $signature = Get-AuthenticodeSignature -LiteralPath $candidateFile.FullName
    $summary.authenticodeStatus = $signature.Status.ToString()
    if ($null -ne $signature.SignerCertificate) { $summary.signerThumbprint = $signature.SignerCertificate.Thumbprint }
    $os = Get-CimInstance Win32_OperatingSystem
    $summary.windows = [ordered]@{ caption = $os.Caption; version = $os.Version; build = $os.BuildNumber; architecture = $os.OSArchitecture }

    $targetArg = '.\中文 样本'
    $targetPath = [IO.Path]::GetFullPath((Join-Path $runDirectory $targetArg))
    $subdirectory = Join-Path $targetPath '子目录'
    [void][IO.Directory]::CreateDirectory($subdirectory)
    $fixtureFiles = @((Join-Path $targetPath '数据, 样本.txt'), (Join-Path $subdirectory 'unchanged.bin'))
    [IO.File]::WriteAllBytes($fixtureFiles[0], [byte[]](0, 1, 2))
    [IO.File]::WriteAllBytes($fixtureFiles[1], [byte[]](3, 4, 5, 6))
    $originalHashes = @($fixtureFiles | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash })

    $header8 = 'id,parent,name,size,alloc,files,mtime,attrs'
    $header10 = "$header8,path_abs,reclaim_class"
    Invoke-Candidate 'contract' @('--print-contract', 'contract.json') 0
    $contract = Read-Json 'contract.json'
    $summary.observedVersion = $contract.tool_version
    Assert-Check ($contract.tool_version -ceq $ExpectedVersion) "Contract version is '$($contract.tool_version)', expected '$ExpectedVersion'."
    Assert-Check ($contract.schema -ceq 'spacelens.contract/1' -and $contract.report_schema -ceq 'spacelens.agent-report/1' -and
        $contract.csv.schema -ceq 'spacelens.csv/2' -and ($contract.csv.columns -join ',') -ceq $header10) 'Unexpected contract schema or columns.'
    $summary.passedChecks.Add('Contract version and schemas')

    Invoke-Candidate 'csv-v2' @($targetArg, 'out.csv', '--mode', 'dir') 0
    $rows = @(Read-CheckedCsv 'out.csv' $header10)
    $report = Read-Json 'out.json'
    Assert-Check ($report.schema -ceq 'spacelens.agent-report/1' -and $report.tool_version -ceq $ExpectedVersion -and
        $report.status -ceq 'ok' -and $report.exit_code -eq 0 -and $report.mode_actual -ceq 'dir' -and
        $report.files -eq 2 -and $report.bytes -eq 7 -and $report.skipped -eq 0) 'Unexpected successful scan report.'
    Assert-Check ($report.csv.schema -ceq 'spacelens.csv/2' -and $report.csv.path -ceq 'out.csv' -and
        $report.csv.rows -eq $rows.Count -and $report.csv.bytes -eq (Get-Item -LiteralPath (Join-Path $runDirectory 'out.csv')).Length -and
        ($report.csv.columns -join ',') -ceq $header10) 'CSV metadata does not match the report.'
    Assert-Check ($report.target -ceq $targetArg -and $report.target_abs -ieq $targetPath) 'Report did not preserve the relative target and resolve its absolute path.'
    foreach ($expectedPath in (@($targetPath, $subdirectory) + $fixtureFiles)) {
        Assert-Check (@($rows | Where-Object { $_.path_abs -ieq $expectedPath }).Count -eq 1) "Unexpected CSV path_abs for '$expectedPath'."
    }
    $summary.passedChecks.Add('CSV v2 encoding, rows, JSON consistency and absolute paths')

    Invoke-Candidate 'csv-v1' @('--scan', $targetArg, '--csv', 'legacy.csv', '--mode', 'dir') 0
    $legacy = @(Read-CheckedCsv 'legacy.csv' $header8)
    foreach ($row in $rows) {
        $legacyRow = @($legacy | Where-Object { $_.name -ceq $row.name })
        Assert-Check ($legacyRow.Count -eq 1 -and $legacyRow[0].size -eq $row.size) "Legacy CSV disagrees for '$($row.name)'."
    }
    $summary.passedChecks.Add('Legacy CSV v1 encoding, columns and fixture rows')

    $sentinelPath = Join-Path $runDirectory 'existing.csv'
    [IO.File]::WriteAllBytes($sentinelPath, [byte[]](101, 102, 103))
    $sentinelHash = (Get-FileHash -LiteralPath $sentinelPath).Hash
    Invoke-Candidate 'explicit-conflict' @($targetArg, 'existing.csv', '--report', 'existing.csv', '--mode', 'dir') 2
    Assert-Check ((Get-FileHash -LiteralPath $sentinelPath).Hash -eq $sentinelHash) 'Explicit conflict changed the existing file.'
    Invoke-Candidate 'normalized-conflict' @($targetArg, 'existing.csv', '--report', 'unused\..\EXISTING.CSV', '--mode', 'dir') 2
    Assert-Check ((Get-FileHash -LiteralPath $sentinelPath).Hash -eq $sentinelHash) 'Normalized conflict changed the existing file.'
    Invoke-Candidate 'implicit-conflict' @($targetArg, 'implicit.json', '--mode', 'dir') 2
    foreach ($unexpected in @('existing.json', 'unused', 'implicit.json')) {
        Assert-Check (-not (Test-Path -LiteralPath (Join-Path $runDirectory $unexpected))) "Conflict created '$unexpected'."
    }
    $summary.passedChecks.Add('Output conflicts return 2 without creating or overwriting outputs')

    Invoke-Candidate 'missing-target' @('missing-target', 'missing.csv', '--mode', 'dir') 1
    $failedReport = Read-Json 'missing.json'
    Assert-Check ($failedReport.schema -ceq 'spacelens.agent-report/1' -and $failedReport.tool_version -ceq $ExpectedVersion -and
        $failedReport.status -ceq 'error' -and $failedReport.exit_code -eq 1 -and $null -eq $failedReport.csv -and
        -not [string]::IsNullOrWhiteSpace($failedReport.error_kind) -and
        -not (Test-Path -LiteralPath (Join-Path $runDirectory 'missing.csv'))) 'Missing target did not produce the expected failure report.'
    $summary.passedChecks.Add('Missing target returns 1 with an error report and no CSV')

    $fixtureEntries = @(Get-ChildItem -LiteralPath $targetPath -Recurse -Force)
    Assert-Check ($fixtureEntries.Count -eq 3 -and (Test-Path -LiteralPath $subdirectory -PathType Container)) 'Scan changed the fixture inventory.'
    for ($index = 0; $index -lt $fixtureFiles.Count; $index++) {
        Assert-Check ((Get-FileHash -LiteralPath $fixtureFiles[$index]).Hash -eq $originalHashes[$index]) 'Scan changed a fixture file.'
    }
    $summary.passedChecks.Add('Fixture inventory and file contents unchanged')

    $summary.sha256After = (Get-FileHash -LiteralPath $candidateFile.FullName -Algorithm SHA256).Hash
    Assert-Check ($summary.sha256 -eq $summary.sha256After) 'Candidate bytes changed during acceptance.'
    $summary.automaticResult = 'passed'
} catch {
    $summary.error = $_.Exception.Message
    throw
} finally {
    $summary | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    Write-Host "Automatic checks: $($summary.automaticResult). Evidence: $summaryPath"
}

#requires -Version 7.4
[CmdletBinding()]
param([switch]$LiveScan)

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\release-assets.ps1"

function Assert-Rejected([scriptblock]$Action, [string]$Reason) {
    try { & $Action } catch {
        if ($_.Exception.Message -notlike "*$Reason*") { throw }
        return
    }
    throw "Expected a rejection for $Reason"
}

function Test-RustermReleaseAssets([string[]]$Files) {
    $state = @{ Scanned = @(); Uploads = 0; Mode = 'clean' }
    $options = @{ Files = $files; Repo = 'fixture/local'; Tag = 'v1.0.0'; TargetArgs = @('--verify-tag') }

    # The live test uses the real scanner on harmless fixtures. Both paths keep uploads local.
    function gh {
        if ($args[0] -ne 'release' -or $args[1] -ne 'create' -or $args[2] -ne $options.Tag -or
            $args -notcontains $options.Repo -or $args -notcontains '--verify-tag') {
            throw 'Unexpected release arguments.'
        }
        $state.Uploads++
        foreach ($path in $files) {
            if ($args -cnotcontains $path) { throw "Missing upload $path" }
            try {
                [IO.File]::OpenWrite($path).Dispose()
                throw "File was writable during upload $path"
            } catch [IO.IOException] {}
        }
        $global:LASTEXITCODE = if ($state.Mode -eq 'upload error') { 1 } else { 0 }
    }

    if ($LiveScan) {
        $null = Publish-RustermAssets @options
        if ($state.Uploads -ne 1) { throw 'Expected a single local upload.' }
        Write-Output 'Defender scanned the fixture files before the simulated upload.'
        return
    }

    function Get-MpComputerStatus {
        [CmdletBinding()]
        param()
        [pscustomobject]@{
            AMServiceEnabled = $true
            AntivirusEnabled = $true
            AMRunningMode = $state.Engine
            AntivirusSignatureVersion = '1.0.0.0'
            DefenderSignaturesOutOfDate = $state.Outdated
        }
    }
    $state.Engine = 'Passive Mode'
    $state.Outdated = $false
    Assert-Rejected { Publish-RustermAssets @options } 'must be active'
    $state.Engine = 'Normal'
    $state.Outdated = $true
    Assert-Rejected { Publish-RustermAssets @options } 'must be active'

    function Get-RustermDefender { 'Invoke-FixtureScan' }
    function Invoke-FixtureScan([switch]$Scan, [int]$ScanType, [string]$File, [switch]$DisableRemediation) {
        if (!$Scan -or !$DisableRemediation -or $ScanType -ne 3 -or $File -cnotin $files) { throw 'Expected a custom file scan.' }
        $state.Scanned += $File
        $global:LASTEXITCODE = 0
        if ($File -ceq $files[-1]) {
            switch ($state.Mode) {
                'detection' { $global:LASTEXITCODE = 2 }
                'scan error' { $global:LASTEXITCODE = 5 }
                'skipped' { return "Scanning $File was skipped." }
                'no verdict' { return }
                'different path' { return "Scanning $($files[0]) found no threats." }
                'changed' { [IO.File]::WriteAllText($files[0], 'edit') }
            }
        }
        Write-Output "Scanning $File found no threats."
    }

    [IO.File]::WriteAllText($files[0], '')
    Assert-Rejected { Publish-RustermAssets @options } 'nonempty regular file'
    [IO.File]::WriteAllText($files[0], 'test')
    foreach ($mode in 'detection', 'scan error', 'skipped', 'no verdict', 'different path') {
        $state.Mode = $mode
        Assert-Rejected { Publish-RustermAssets @options } 'scan failed'
    }
    $state.Mode = 'changed'
    Assert-Rejected { Publish-RustermAssets @options } 'changed during scanning'
    if ($state.Uploads) { throw 'An unsafe release reached the upload step.' }

    $state.Mode = 'upload error'
    Assert-Rejected { Publish-RustermAssets @options } 'Release failed'
    foreach ($path in $files) { [IO.File]::OpenWrite($path).Dispose() }

    $state.Mode = 'clean'
    $state.Scanned = @()
    $expected = Publish-RustermAssets @options
    if ($state.Uploads -ne 2 -or $state.Scanned.Count -ne $files.Count -or (Compare-Object $files $state.Scanned)) {
        throw 'Expected every file to be scanned before upload.'
    }
    $assets = foreach ($path in $files) {
        $item = Get-Item -LiteralPath $path
        $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        @{ name = $item.Name; state = 'uploaded'; size = $item.Length; digest = "sha256:$digest" }
    }
    $release = @{ assets = $assets; url = 'fixture' }
    Assert-RustermPublishedAssets $release $expected
    $assets[0].digest = $assets[1].digest
    Assert-Rejected { Assert-RustermPublishedAssets $release $expected } 'Check published asset'
    $assets[0].digest = $null
    Assert-Rejected { Assert-RustermPublishedAssets $release $expected } 'Check published asset'
    Write-Output 'Release scan, mutation, upload lock and remote digest checks passed.'
}

$fixture = [IO.Directory]::CreateTempSubdirectory('Rusterm release check ')
$files = foreach ($name in 'setup.exe', 'setup.exe.sig', 'setup.zip', 'update.bin', 'update.bin.sig') {
    $path = Join-Path $fixture.FullName $name
    [IO.File]::WriteAllText($path, 'test')
    $path
}
try {
    Test-RustermReleaseAssets $files
} finally {
    foreach ($path in $files) { [IO.File]::Delete($path) }
    $fixture.Delete()
}

#requires -Version 7.4

function Get-RustermDefender {
    $health = Get-MpComputerStatus -ErrorAction Stop
    if (!$health.AMServiceEnabled -or !$health.AntivirusEnabled -or $health.AMRunningMode -ne 'Normal' -or
        $health.DefenderSignaturesOutOfDate -ne $false -or !$health.AntivirusSignatureVersion) {
        throw 'Microsoft Defender Antivirus must be active with current security intelligence before publishing.'
    }

    $platform = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'Microsoft\Windows Defender\Platform'
    $fallback = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Windows Defender\MpCmdRun.exe'
    foreach ($path in "$platform\CurrentVersion\MpCmdRun.exe", $fallback) {
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            Write-Host "Defender security intelligence $($health.AntivirusSignatureVersion)"
            return $path
        }
    }
    throw 'Microsoft Defender MpCmdRun.exe was not found.'
}

function Publish-RustermAssets {
    param([string[]]$Files, [string]$Repo, [string]$Tag, [string[]]$TargetArgs, [string]$ActionsCommit)

    $scanner = Get-RustermDefender
    $expected = @{}
    foreach ($file in $Files) {
        $item = Get-Item -LiteralPath $file -ErrorAction Stop
        if ($item.PSIsContainer -or !$item.Length -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Expected a nonempty regular file at $file"
        }
        $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash.ToLowerInvariant()
        $expected[$item.Name] = @{ Size = $item.Length; Digest = "sha256:$hash" }
    }
    foreach ($file in $Files) {
        $name = [IO.Path]::GetFileName($file)
        Write-Host "Scanning $name $($expected[$name].Digest)"
        # A zero exit code alone can mean a skipped file or successful remediation.
        # This custom scan includes archives and excluded files. Do not publish on an unknown result.
        $result = @(& $scanner -Scan -ScanType 3 -File $file -DisableRemediation)
        $result | Out-Host
        $clean = "Scanning $file found no threats."
        if ($LASTEXITCODE -ne 0 -or $result -notcontains $clean) {
            throw "Defender blocked publication of $name or the scan failed (exit $LASTEXITCODE). Review the scanner output above."
        }
    }

    # Defender can return success after remediation. Hold the checked bytes read-only through upload.
    $handles = [Collections.Generic.List[IO.FileStream]]::new()
    try {
        foreach ($file in $Files) {
            $stream = [IO.File]::OpenRead($file)
            $handles.Add($stream)
            $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant()
            $name = [IO.Path]::GetFileName($file)
            if ($expected[$name].Digest -cne "sha256:$hash") {
                throw "Release asset changed during scanning. Rebuild and inspect $name"
            }
        }
        if ($ActionsCommit) {
            Complete-ActionsDraft -Files $Files -Repo $Repo -Tag $Tag -Commit $ActionsCommit -Expected $expected
        } else {
            & gh release create $Tag @Files --repo $Repo @TargetArgs --title "Rusterm $Tag" --generate-notes --latest | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "Release failed. Inspect GitHub Releases for an incomplete draft of $Tag." }
        }
    } finally {
        foreach ($handle in $handles) { $handle.Dispose() }
    }
    return $expected
}

function Assert-RustermPublishedAssets($Release, [hashtable]$Expected) {
    foreach ($name in $Expected.Keys) {
        $found = @($Release.assets | Where-Object { $_.name -ceq $name })
        if ($found.Count -ne 1 -or $found[0].state -ne 'uploaded' -or
            $found[0].size -ne $Expected[$name].Size -or $found[0].digest -cne $Expected[$name].Digest) {
            throw "Check published asset $name on $($Release.url)"
        }
    }
}

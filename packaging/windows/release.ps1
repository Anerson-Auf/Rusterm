#requires -Version 7.4
[CmdletBinding(DefaultParameterSetName='Preview', SupportsShouldProcess)]
param(
    [Parameter(Mandatory, ParameterSetName='Next')]
    [switch]$Next,
    [Parameter(Mandatory, ParameterSetName='Version')]
    [ValidatePattern('^(?:v\.?)?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$')]
    [string]$Version,
    [Parameter(ParameterSetName='Preview')]
    [Parameter(ParameterSetName='Next')]
    [Parameter(ParameterSetName='Version')]
    [switch]$Build,
    [Parameter(Mandatory, ParameterSetName='Publish')]
    [switch]$Publish,
    [Parameter(Mandatory, ParameterSetName='Doctor')]
    [switch]$Doctor,
    [Parameter(ParameterSetName='Doctor')]
    [Parameter(ParameterSetName='Publish')]
    [string]$Binary,
    [Parameter(ParameterSetName='Doctor')]
    [Parameter(ParameterSetName='Publish')]
    [string]$KeyPath,
    [Parameter(ParameterSetName='Doctor')]
    [Parameter(ParameterSetName='Publish')]
    [string]$Compiler
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..").Path
$repo = 'Anerson-Auf/Rusterm'
. "$PSScriptRoot\build-inputs.ps1"
$manifest = Join-Path $root 'Cargo.toml'
$source = [IO.File]::ReadAllText($manifest)
$section = [regex]::Match($source, '(?ms)^\[workspace\.package\][^\n]*\n(?<body>.*?)(?=^\[|\z)')
$match = [regex]::Match($section.Groups['body'].Value, '(?m)^version\s*=\s*"(?<version>\d+\.\d+\.\d+)"')
if (!$match.Success) { throw 'Expected a stable version in [workspace.package]' }
$current = [version]$match.Groups['version'].Value

function Get-NextReleaseVersion([version]$Value) {
    return [version]::new($Value.Major, $Value.Minor, ($Value.Build + 1))

}

function Invoke-ReleaseGit {
    & git -C $root @args
    if ($LASTEXITCODE -ne 0) { throw "Git failed: $($args[0])" }
}

function Build-RustermRelease {
    if (Get-Process -Name cargo -ErrorAction SilentlyContinue) {
        throw 'Cargo is busy. Wait for it to finish and retry release.ps1 -Build without -Next.'
    }
    $target = 'x86_64-pc-windows-msvc'
    $output = Join-Path $root 'target'
    $cargo = (Get-Command cargo.exe -CommandType Application | Select-Object -First 1).Source
    # Resolve a pending version change before taking the snapshot used by --locked.
    Push-Location -LiteralPath $root
    try {
        & $cargo metadata --format-version 1 --filter-platform $target > $null
        if ($LASTEXITCODE) { throw 'Cargo could not resolve the release lockfile.' }
    } finally { Pop-Location }
    $start = [Diagnostics.ProcessStartInfo]::new($cargo)
    $start.Environment['RUSTERM_BUILD_INPUTS'] = Get-RustermBuildId $root
    $start.WorkingDirectory = $root
    $start.UseShellExecute = $false
    $start.Environment['CARGO_BUILD_JOBS'] = '6'
    foreach ($arg in 'build','--locked','--release','-p','app','--target',$target,'--target-dir',$output) {
        $start.ArgumentList.Add($arg)
    }
    Write-Output 'Building app for Windows x64, up to 6 jobs, 30 minute timeout.'
    $process = [Diagnostics.Process]::Start($start)
    try {
        if (!$process.WaitForExit(1800000)) {
            if (!$process.HasExited) {
                $process.Kill($true)
                $process.WaitForExit()
            }
            throw 'Build timed out. Check Cargo processes before retrying with -Build.'
        }
        if ($process.ExitCode -ne 0) {
            throw "Build failed ($($process.ExitCode)). Fix the errors and retry release.ps1 -Build without -Next."
        }
    } finally { $process.Dispose() }
    & "$PSScriptRoot\package.ps1" -CheckOnly -Binary "$output\$target\release\app.exe"
    Write-Output 'If there are release changes, commit them including Cargo.toml and Cargo.lock and push the branch. Then run release.ps1 -Publish.'
}

function Assert-ReleaseTarget([string]$Commit, [version]$ReleaseVersion) {
    $changes = Invoke-ReleaseGit status --porcelain --untracked-files=all -- @RustermBuildPaths packaging/windows
    if ($changes) { throw "Commit and push the release inputs first:$([Environment]::NewLine)$($changes -join [Environment]::NewLine)" }
    $origin = Invoke-ReleaseGit remote get-url origin
    if ($origin -notmatch '^(https://github\.com/|git@github\.com:|ssh://git@github\.com/)Anerson-Auf/Rusterm(\.git)?$') {
        throw "Expected origin to point to github.com/$repo"
    }
    $branch = Invoke-ReleaseGit branch --show-current
    if ($branch -notin @('main','master')) { throw 'Publish from main or master.' }
    $refs = @(Invoke-ReleaseGit ls-remote --refs origin "refs/heads/$branch" 'refs/tags/v*')
    if ("$Commit$([char]9)refs/heads/$branch" -notin $refs -or (Invoke-ReleaseGit rev-parse HEAD) -ne $Commit) {
        throw 'HEAD must match the pushed branch commit.'
    }
    $tagRef = "$Commit$([char]9)refs/tags/v$ReleaseVersion"
    foreach ($ref in $refs) {
        if ($ref -ceq $tagRef) { continue }
        if ($ref -match 'refs/tags/v(\d+\.\d+\.\d+)$' -and [version]$Matches[1] -ge $ReleaseVersion) {
            throw "Remote tag v$($Matches[1]) already exists. Choose a newer version."
        }
    }
    return $tagRef -cin $refs
}

function Test-GitHubPublisher {
    if (!(Get-Command gh -ErrorAction SilentlyContinue)) { throw 'Install GitHub CLI first.' }
    $permission = & gh repo view $repo --json viewerPermission --jq '.viewerPermission'
    if ($LASTEXITCODE -ne 0 -or $permission -notin @('WRITE','MAINTAIN','ADMIN')) {
        throw "Check gh auth status and write access to $repo."
    }
}

if ($Doctor) {
    if (!$KeyPath) { $KeyPath = "$HOME\.rusterm-release\signing-key.dpapi" }
    if (!$Compiler) { $Compiler = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe' }
    $check = @{ CheckOnly = $true }
    if ($Binary) { $check.Binary = $Binary }
    $checks = [ordered]@{
        'Signing key file' = {
            if (!(Test-Path -LiteralPath $KeyPath -PathType Leaf) -or !(Get-Item -LiteralPath $KeyPath).Length) {
                throw "Restore the original key at $KeyPath or use -KeyPath. Run package.ps1 -InitKey only before the first release."
            }
        }
        'Inno Setup' = { if (!(Get-Command $Compiler -CommandType Application -ErrorAction SilentlyContinue)) { throw "Install Inno Setup 6 or specify -Compiler. Missing $Compiler" } }
        'GitHub' = { Test-GitHubPublisher }
        "Git v$current" = { $null = Assert-ReleaseTarget (Invoke-ReleaseGit rev-parse HEAD) $current }
        'Windows x64 EXE' = { & "$PSScriptRoot\package.ps1" @check }
    }
    $failed = 0
    foreach ($item in $checks.GetEnumerator()) {
        try {
            & $item.Value
            Write-Output "[OK] $($item.Key)"
        } catch {
            Write-Output "[FAIL] $($item.Key) - $($_.Exception.Message)"
            $failed++
        }
    }
    if ($failed) { throw "$failed release checks failed." }
    return
}

if (!$Publish -and (!$Build -or $Next -or $Version)) {
    $candidate = if ($Version) { [version]($Version -replace '^v\.?', '') } else { Get-NextReleaseVersion $current }
    if ($candidate -le $current) { throw "Choose a version newer than $current." }
    if ($candidate.Major -gt 65535 -or $candidate.Minor -gt 65535 -or $candidate.Build -gt 65535) {
        throw 'Each Windows file version component must fit in 16 bits.'
    }
    Write-Output "Current v$current | Next v$candidate"
    if (!$Next -and !$Version) { return }
    if (!$PSCmdlet.ShouldProcess($manifest, "Set version $candidate")) { return }
    $offset = $section.Groups['body'].Index + $match.Groups['version'].Index
    $updated = $source.Remove($offset, $match.Groups['version'].Length).Insert($offset, $candidate.ToString())
    [IO.File]::WriteAllText($manifest, $updated)
    $current = $candidate
    if (!$Build) {
        Write-Output "Version set to v$current. Run .\release.ps1 -Build before committing. Do not repeat -Next."
        return
    }
}

if ($Build) {
    if ($PSCmdlet.ShouldProcess("Rusterm v$current", 'Build Windows x64 release and check EXE')) {
        Build-RustermRelease
    }
    return
}

$tag = "v$current"
$commit = Invoke-ReleaseGit rev-parse HEAD
$base = Join-Path $root "target\installer\Rusterm-$current-windows-x64-setup"
$update = Join-Path $root "target\installer\Rusterm-$current-windows-x64-update.bin"
$files = @("$base.exe", "$base.exe.sig", "$base.zip", $update, "$update.sig")
Write-Output "$repo | $tag | $commit"
if (!$PSCmdlet.ShouldProcess("$repo $tag", 'Package, sign and publish as Latest')) { return }
$check = @{ CheckOnly = $true }
if ($PSBoundParameters.ContainsKey('Binary')) { $check.Binary = $Binary }
& "$PSScriptRoot\package.ps1" @check
$tagExists = Assert-ReleaseTarget $commit $current
Test-GitHubPublisher

if ($tagExists) {
    $releases = @(& gh release list --repo $repo --limit 100 --json tagName --jq '.[].tagName')
    if ($LASTEXITCODE -ne 0) { throw 'Could not verify existing releases.' }
    if ($tag -cin $releases) { throw "Release $tag already exists. Inspect it before publishing another version." }
}
$options = @{}
foreach ($key in 'Binary','KeyPath','Compiler') {
    if ($PSBoundParameters.ContainsKey($key)) { $options[$key] = $PSBoundParameters[$key] }
}
& "$PSScriptRoot\package.ps1" @options
foreach ($file in $files) {
    if ((Get-Item -LiteralPath $file).Length -eq 0) { throw "Empty package asset: $file" }
}

& "$PSScriptRoot\package.ps1" -CheckOnly -Binary $update
if ((Assert-ReleaseTarget $commit $current) -ne $tagExists) {
    throw 'The remote tag changed during packaging. Verify it and retry.'
}
[string[]]$targetArgs = if ($tagExists) { '--verify-tag' } else { '--target', $commit }
& gh release create $tag @files --repo $repo @targetArgs --title "Rusterm $tag" --generate-notes --latest
if ($LASTEXITCODE -ne 0) { throw "Release failed. Inspect GitHub Releases for an incomplete draft of $tag." }
$json = & gh release view --repo $repo --json tagName,isDraft,isPrerelease,assets,url
if ($LASTEXITCODE -ne 0) { throw "Published $tag but could not verify Latest." }
$release = $json | ConvertFrom-Json
if ($release.tagName -cne $tag -or $release.isDraft -or $release.isPrerelease) {
    throw "GitHub does not report $tag as the latest stable release."
}
$remote = Invoke-ReleaseGit ls-remote --refs origin "refs/tags/$tag"
if ($remote -ne "$commit$([char]9)refs/tags/$tag") { throw "Verify the target of remote tag $tag." }
foreach ($file in $files) {
    $local = Get-Item -LiteralPath $file
    $asset = $release.assets | Where-Object { $_.name -ceq $local.Name }
    if (!$asset -or $asset.state -ne 'uploaded' -or $asset.size -ne $local.Length) {
        throw "Check published asset $($local.Name) on $($release.url)"
    }
}
Write-Output "Verified $tag at $($release.url)"

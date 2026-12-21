#requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^v\d+\.\d+\.\d+$')]
    [string]$Tag,
    [Parameter(Mandatory)]
    [ValidatePattern('^[a-f0-9]{40}$')]
    [string]$Commit
)

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\release-assets.ps1"
. "$PSScriptRoot\actions-draft.ps1"
$repo = 'Anerson-Auf/Rusterm'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$head = git -C $root rev-parse HEAD
if ($LASTEXITCODE -or $head -cne $Commit) { throw 'Check out the tagged commit first.' }
$changes = git -C $root status --porcelain --untracked-files=all
if ($LASTEXITCODE -or $changes) { throw 'The release checkout must be clean.' }
Assert-ActionsTarget $repo $Tag $Commit
$draft = Get-ActionsDraft $repo $Tag
$version = $Tag.Substring(1)
$prefix = "Rusterm-$version-windows-x64"
$names = @("$prefix-setup.exe", "$prefix-setup.zip", "$prefix-update.bin")
$allowed = $names + @("$prefix-setup.exe.sig", "$prefix-update.bin.sig")
foreach ($asset in $draft.assets) {
    if ($asset.name -cnotin $allowed -or $asset.state -ne 'uploaded' -or $asset.size -le 0 -or $asset.size -gt 256MB) {
        throw "Unexpected release asset $($asset.name)."
    }
}
$dir = [IO.Directory]::CreateDirectory("$root\target\installer\actions-$Tag-$([guid]::NewGuid().ToString('N'))").FullName
$patterns = foreach ($name in $names) { '--pattern'; $name }
gh release download $Tag --repo $repo --dir $dir @patterns
if ($LASTEXITCODE) { throw 'Could not download the Actions draft.' }
$paths = foreach ($name in $names) { Join-Path $dir $name }
$installer, $zip, $update = $paths
$handles = [Collections.Generic.List[IO.FileStream]]::new()
try {
    foreach ($path in $paths) { $handles.Add([IO.File]::OpenRead($path)) }
    Test-ActionsProvenance $repo $Tag $Commit $paths
    & "$PSScriptRoot\release.ps1" -Doctor -FromActions -Binary $update
    & "$PSScriptRoot\package.ps1" -FromActions -Binary $update
} finally {
    foreach ($handle in $handles) { $handle.Dispose() }
}
$files = @($installer, "$installer.sig", $zip, $update, "$update.sig")
$expected = Publish-RustermAssets -Files $files -Repo $repo -Tag $Tag -ActionsCommit $Commit
$json = gh release view --repo $repo --json tagName,isDraft,isPrerelease,assets,url
if ($LASTEXITCODE) { throw "Could not check Latest for $Tag." }
$latest = $json | ConvertFrom-Json
if ($latest.tagName -cne $Tag -or $latest.isDraft -or $latest.isPrerelease -or $latest.assets.Count -ne 5) {
    throw "Check Latest for $Tag on GitHub."
}
Assert-RustermPublishedAssets $latest $expected
Write-Output "Verified $Tag at $($latest.url)"

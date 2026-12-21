#requires -Version 7.4
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\release-assets.ps1"
. "$PSScriptRoot\..\actions-draft.ps1"

$repo = 'fixture/Rusterm'
$tag = 'v1.0.0'
$commit = 'a' * 40
$files = @('setup.exe','setup.exe.sig','setup.zip','update.bin','update.bin.sig')
$expected = @{}
foreach ($file in $files) { $expected[$file] = @{ Size = 1; Digest = "sha256:$file" } }
$state = @{}

function gh {
    $global:LASTEXITCODE = 0
    switch ($args[0]) {
        'api' {
            if ($state.Mode -eq 'moved') { return 'b' * 40 }
            return $commit
        }
        'attestation' {
            foreach ($required in $repo,"refs/tags/$tag",$commit,"$repo/.github/workflows/windows-release.yml",'--deny-self-hosted-runners') {
                if ($required -cnotin $args) { throw "Missing verification argument $required" }
            }
            $state.Verified++
            if ($state.Mode -eq 'untrusted') { $global:LASTEXITCODE = 1 }
            return
        }
        'release' {
            switch ($args[1]) {
                'view' {
                    $assets = foreach ($name in $state.Files) {
                        $digest = if ($state.Mode -eq 'changed' -and $name -eq 'setup.exe') { 'bad' } else { "sha256:$name" }
                        @{ name = $name; size = 1; digest = $digest; state = 'uploaded' }
                    }
                    return @{ isDraft = ($state.Mode -ne 'public'); tagName = $tag; assets = $assets } | ConvertTo-Json -Depth 4
                }
                'upload' {
                    foreach ($path in $args[3..($args.Count-3)]) {
                        if ($path -notlike '*.sig' -or $path -in $state.Files) { throw "Unexpected upload $path" }
                        if ($state.Mode -ne 'lost') { $state.Files += $path }
                    }
                    return
                }
                'edit' {
                    $state.Published++
                    if ($args -notcontains '--draft=false' -or $args -notcontains '--latest') { throw 'Expected publish flags.' }
                    return
                }
            }
        }
    }
    throw "Unexpected command $args"
}

foreach ($mode in 'clean','partial','complete','moved','public','changed','lost','untrusted','extra') {
    $state = @{ Files = @('setup.exe','setup.zip','update.bin'); Published = 0; Verified = 0; Mode = $mode }
    if ($mode -eq 'partial') { $state.Files += 'setup.exe.sig' }
    if ($mode -eq 'complete') { $state.Files = $files }
    if ($mode -eq 'extra') { $state.Files += 'other' }
    $valid = $mode -in 'clean','partial','complete'
    $failed = $false
    try {
        Test-ActionsProvenance $repo $tag $commit $files[0,2,3]
        Complete-ActionsDraft $files $repo $tag $commit $expected
    } catch {
        if ($valid) { throw }
        $failed = $true
    }
    if ($failed -eq $valid -or $state.Published -ne [int]$valid -or ($valid -and $state.Verified -ne 3)) {
        throw "Unexpected outcome for $mode."
    }
}
Write-Output 'Provenance, draft validation, resume and publication checks passed.'

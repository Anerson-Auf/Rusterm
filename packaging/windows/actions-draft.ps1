#requires -Version 7.4

function Get-ActionsDraft([string]$Repo, [string]$Tag) {
    $json = gh release view $Tag --repo $Repo --json tagName,isDraft,isPrerelease,assets,url
    if ($LASTEXITCODE) { throw "Cannot read draft $Repo $Tag." }
    $draft = $json | ConvertFrom-Json
    if (!$draft.isDraft -or $draft.isPrerelease -or $draft.tagName -cne $Tag) { throw "Expected a draft for $Tag." }
    return $draft
}

function Assert-ActionsTarget([string]$Repo, [string]$Tag, [string]$Commit) {
    foreach ($ref in 'heads/main',"tags/$Tag") {
        $sha = gh api "repos/$Repo/git/ref/$ref" --jq '.object.sha'
        if ($LASTEXITCODE -or $sha -cne $Commit) { throw "Remote $ref changed. Release stopped." }
    }
}

function Complete-ActionsDraft($Files, $Repo, $Tag, $Commit, $Expected) {
    $draft = Get-ActionsDraft $Repo $Tag
    $missing = @()
    $present = @{}
    foreach ($path in $Files) {
        $name = [IO.Path]::GetFileName($path)
        if ($name.EndsWith('.sig') -and $draft.assets.name -cnotcontains $name) {
            $missing += $path
        } else {
            $present[$name] = $Expected[$name]
        }
    }
    if ($draft.assets.Count -ne $present.Count) { throw 'Unexpected files in release draft.' }
    Assert-RustermPublishedAssets $draft $present
    Assert-ActionsTarget $Repo $Tag $Commit
    if ($missing.Count) {
        gh release upload $Tag @missing --repo $Repo | Out-Host
        if ($LASTEXITCODE) { throw 'Could not upload signatures. Check the draft and retry.' }
    }
    $draft = Get-ActionsDraft $Repo $Tag
    if ($draft.assets.Count -ne 5) { throw 'Expected five release files.' }
    Assert-RustermPublishedAssets $draft $Expected
    Assert-ActionsTarget $Repo $Tag $Commit
    gh release edit $Tag --repo $Repo --draft=false --latest | Out-Host
    if ($LASTEXITCODE) { throw "Check the status of $Tag on GitHub." }
}

function Test-ActionsProvenance([string]$Repo, [string]$Tag, [string]$Commit, [string[]]$Paths) {
    foreach ($path in $Paths) {
        gh attestation verify $path --repo $Repo --deny-self-hosted-runners `
            --signer-workflow "$Repo/.github/workflows/windows-release.yml" `
            --source-ref "refs/tags/$Tag" --source-digest $Commit | Out-Host
        if ($LASTEXITCODE) { throw "GitHub could not verify the origin of $path." }
    }
}

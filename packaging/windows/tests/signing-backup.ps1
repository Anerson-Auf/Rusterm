#requires -Version 7.4
using namespace System.Security.Cryptography

[CmdletBinding()]
param([Parameter(Mandatory)][string]$Fixture)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Fixture) { throw 'Use a new fixture directory.' }
$path = (New-Item -ItemType Directory -Path $Fixture).FullName
$scriptPath = (Resolve-Path -LiteralPath "$PSScriptRoot\..\signing-backup.ps1").Path

function New-TestPassword {
    $password = [securestring]::new()
    foreach ($byte in [RandomNumberGenerator]::GetBytes(32)) {
        $password.AppendChar([char](0x410 + ($byte % 32)))
    }
    $password.MakeReadOnly()
    return $password
}

function Assert-Rejected([scriptblock]$Action) {
    try { & $Action }
    catch { return }
    throw 'Unexpected success.'
}

$keyPath = Join-Path $path 'source.dpapi'
$restored = Join-Path $path 'restored.dpapi'
$public = Join-Path $path 'update-key.der'
$archive = Join-Path $path 'backup.p8'
$wrongPublic = Join-Path $path 'other.der'
$bad = Join-Path $path 'invalid.p8'
$test = [RSA]::Create(3072)
$pass = New-TestPassword
$wrong = New-TestPassword
try {
    $private = $test.ExportPkcs8PrivateKey()
    try {
        $blob = [ProtectedData]::Protect($private, $null, [DataProtectionScope]::CurrentUser)
        [IO.File]::WriteAllBytes($keyPath, $blob)
    } finally { [Array]::Clear($private) }
    [IO.File]::WriteAllBytes($public, $test.ExportRSAPublicKey())
    [IO.File]::WriteAllBytes($wrongPublic, [RandomNumberGenerator]::GetBytes(64))
    $params = @{ Archive = $archive; TrustedPublicKey = $public; Passphrase = $pass }
    & $scriptPath -Backup -KeyPath $keyPath @params
    $initial = (Get-FileHash -LiteralPath $archive).Hash
    Assert-Rejected { & $scriptPath -Backup -KeyPath $keyPath @params }
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $initial) { throw 'Replaced archive.' }
    & $scriptPath -Check @params

    Assert-Rejected { & $scriptPath -Restore -KeyPath $restored @params -Passphrase $wrong }
    Assert-Rejected { & $scriptPath -Restore -KeyPath $restored @params -TrustedPublicKey $wrongPublic }
    $bytes = [IO.File]::ReadAllBytes($archive)
    [IO.File]::WriteAllBytes($bad, $bytes + [byte]0)
    Assert-Rejected { & $scriptPath -Restore -KeyPath $restored @params -Archive $bad }
    $bytes[-3] = $bytes[-3] -bxor 1
    [IO.File]::WriteAllBytes($bad, $bytes)
    Assert-Rejected { & $scriptPath -Restore -KeyPath $restored @params -Archive $bad }
    if (Test-Path -LiteralPath $restored) { throw 'Failed restore left a key.' }
    & $scriptPath -Restore -KeyPath $restored @params
    $original = (Get-FileHash -LiteralPath $restored).Hash
    Assert-Rejected { & $scriptPath -Restore -KeyPath $restored @params }
    if ((Get-FileHash -LiteralPath $restored).Hash -cne $original) { throw 'Replaced key.' }

    $private = [ProtectedData]::Unprotect([IO.File]::ReadAllBytes($restored), $null, [DataProtectionScope]::CurrentUser)
    $recipient = [RSA]::Create()
    try {
        $read = 0
        $recipient.ImportPkcs8PrivateKey($private, [ref]$read)
        $data = [RandomNumberGenerator]::GetBytes(51)
        $hash = [HashAlgorithmName]::SHA256
        $padding = [RSASignaturePadding]::Pkcs1
        $signature = $recipient.SignData($data, $hash, $padding)
        if (!$test.VerifyData($data, $signature, $hash, $padding)) { throw 'Restored signature failed.' }
    } finally {
        [Array]::Clear($private)
        $recipient.Dispose()
    }
    Write-Output 'Signing backup tests passed.'
} finally {
    $test.Dispose()
    $pass.Dispose()
    $wrong.Dispose()
}

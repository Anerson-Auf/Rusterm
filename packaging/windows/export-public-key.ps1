#requires -Version 7.4
using namespace System.Security.Cryptography

[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$KeyPath,
    [Parameter(Mandatory)]
    [string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Use PowerShell on Windows.' }
$path = (Resolve-Path -LiteralPath $KeyPath).Path
if ((Get-Item -LiteralPath $path).Length -gt 64KB) { throw 'Invalid key file size.' }
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory.' }

$rsa = [RSA]::Create()
try {
    $raw = [ProtectedData]::Unprotect([IO.File]::ReadAllBytes($path), $null, [DataProtectionScope]::CurrentUser)
    try {
        $read = 0
        $rsa.ImportPkcs8PrivateKey($raw, [ref]$read)
        if ($read -ne $raw.Length -or $rsa.KeySize -ne 3072) { throw 'Expected a Rusterm signing key.' }
    } finally { [Array]::Clear($raw) }
    $public = $rsa.ExportRSAPublicKey()
} finally { $rsa.Dispose() }

$dir = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$hex = [Convert]::ToHexString($public)
foreach ($file in 'update-key.der', 'update-key.hex') {
    $stream = [IO.File]::Open((Join-Path $dir $file), [IO.FileMode]::CreateNew)
    try {
        if ($file -eq 'update-key.der') { $stream.Write($public) }
        else { $stream.Write([Text.Encoding]::ASCII.GetBytes($hex + [char]10)) }
        $stream.Flush($true)
    } finally { $stream.Dispose() }
}
Write-Output "Public key SHA256 $([Convert]::ToHexString([SHA256]::HashData($public)))"

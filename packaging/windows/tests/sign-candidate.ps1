#requires -Version 7.4
using namespace System.Security.Cryptography

[CmdletBinding()]
param([Parameter(Mandatory)][string]$Fixture)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Fixture).Path
$digest = (Get-FileHash -LiteralPath "$root\candidate.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
$message = [Text.Encoding]::ASCII.GetBytes("Rusterm/windows-x64/app/9.1.3/$digest")

$key = [RSA]::Create(3072)
try {
    $signature = $key.SignData($message, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
    $stream = [IO.File]::Open("$root\candidate.sig", [IO.FileMode]::CreateNew)
    try { $stream.Write($signature) } finally { $stream.Dispose() }
    $stream = [IO.File]::Open("$root\update-key.der", [IO.FileMode]::CreateNew)
    try { $stream.Write($key.ExportRSAPublicKey()) } finally { $stream.Dispose() }
} finally { $key.Dispose() }

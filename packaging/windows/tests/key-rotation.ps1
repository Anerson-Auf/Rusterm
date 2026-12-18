#requires -Version 7.4
using namespace System.Security.Cryptography

[CmdletBinding()]
param([Parameter(Mandatory)][string]$Fixture)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Fixture).Path
$export = (Resolve-Path -LiteralPath "$PSScriptRoot\..\export-public-key.ps1").Path
$payload = [Text.Encoding]::ASCII.GetBytes('Rusterm test payload')
$digest = [Convert]::ToHexString([SHA256]::HashData($payload)).ToLowerInvariant()
$message = [Text.Encoding]::ASCII.GetBytes("Rusterm/windows-x64/app/9.1.3/$digest")

foreach ($name in 'previous', 'next') {
    $key = [RSA]::Create(3072)
    try {
        $private = $key.ExportPkcs8PrivateKey()
        try {
            $protected = [ProtectedData]::Protect($private, $null, [DataProtectionScope]::CurrentUser)
        } finally { [Array]::Clear($private) }
        $path = Join-Path $root "$name.dpapi"
        $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
        try { $stream.Write($protected) } finally { $stream.Dispose() }
        $folder = Join-Path $root $name
        & $export -KeyPath $path -OutputDirectory $folder
        $signature = $key.SignData($message, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
        $stream = [IO.File]::Open((Join-Path $folder 'app.sig'), [IO.FileMode]::CreateNew)
        try { $stream.Write($signature) } finally { $stream.Dispose() }
    } finally { $key.Dispose() }
}

#requires -Version 7.4
using namespace System.Security.Cryptography
using namespace System.Runtime.InteropServices

[CmdletBinding(DefaultParameterSetName='Check')]
param(
    [Parameter(Mandatory, ParameterSetName='Backup')]
    [switch]$Backup,
    [Parameter(Mandatory, ParameterSetName='Restore')]
    [switch]$Restore,
    [Parameter(Mandatory, ParameterSetName='Check')]
    [switch]$Check,
    [Parameter(Mandatory, ParameterSetName='Backup')]
    [Parameter(Mandatory, ParameterSetName='Restore')]
    [string]$KeyPath,
    [Parameter(Mandatory)]
    [string]$Archive,
    [Parameter(Mandatory)]
    [string]$TrustedPublicKey,
    [securestring]$Passphrase
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Use PowerShell on Windows.' }

function Read-KeyBytes([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        if ($stream.Length -lt 1 -or $stream.Length -gt 64KB) { throw 'Invalid key file size.' }
        $bytes = [byte[]]::new($stream.Length)
        $stream.ReadExactly($bytes, 0, $bytes.Length)
        return ,$bytes
    } finally { $stream.Dispose() }
}

function Write-NewKeyFile([string]$Path, [byte[]]$Bytes) {
    $stream = [IO.File]::Open($Path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        $stream.Write($Bytes)
        $stream.Flush($true)
    } finally { $stream.Dispose() }
}

function Get-PassphraseChars([securestring]$Value) {
    if (!$Value -or !$Value.Length) { throw 'An empty passphrase is not allowed.' }
    $buffer = [char[]]::new($Value.Length)
    $pointer = [Marshal]::SecureStringToGlobalAllocUnicode($Value)
    try {
        [Marshal]::Copy($pointer, $buffer, 0, $buffer.Length)
        return ,$buffer
    } finally { [Marshal]::ZeroFreeGlobalAllocUnicode($pointer) }
}

function Confirm-SigningKey([RSA]$Key, [string]$Expected) {
    $actual = [Convert]::ToHexString([SHA256]::HashData($Key.ExportRSAPublicKey()))
    if ($actual -cne $Expected -or $Key.KeySize -ne 3072) {
        throw 'The signing key does not match the trusted Rusterm public key.'
    }
    $challenge = [RandomNumberGenerator]::GetBytes(32)
    $digest = [HashAlgorithmName]::SHA256
    $padding = [RSASignaturePadding]::Pkcs1
    $signature = $Key.SignData($challenge, $digest, $padding)
    if (!$Key.VerifyData($challenge, $signature, $digest, $padding)) {
        throw 'Signing key verification failed.'
    }
}

function Open-KeyArchive([RSA]$Key, [byte[]]$Bytes, [char[]]$Password) {
    $read = 0
    $Key.ImportEncryptedPkcs8PrivateKey($Password, $Bytes, [ref]$read)
    if ($read -ne $Bytes.Length) { throw 'Unexpected trailing data in the archive.' }
}

$resolver = $ExecutionContext.SessionState.Path
$TrustedPublicKey = $resolver.GetUnresolvedProviderPathFromPSPath($TrustedPublicKey)
$Archive = $resolver.GetUnresolvedProviderPathFromPSPath($Archive)
if ($KeyPath) { $KeyPath = $resolver.GetUnresolvedProviderPathFromPSPath($KeyPath) }
$expected = [Convert]::ToHexString([SHA256]::HashData((Read-KeyBytes $TrustedPublicKey)))
$scope = [DataProtectionScope]::CurrentUser
$interactive = $null -eq $Passphrase
$key = [RSA]::Create()
$password = $null
try {
    if ($interactive) { $Passphrase = Read-Host 'Backup passphrase' -AsSecureString }
    $password = Get-PassphraseChars $Passphrase
    if ($Backup) {
        $raw = [ProtectedData]::Unprotect((Read-KeyBytes $KeyPath), $null, $scope)
        try {
            $read = 0
            $key.ImportPkcs8PrivateKey($raw, [ref]$read)
            if ($read -ne $raw.Length) { throw 'Unexpected trailing data in the signing key.' }
        } finally { [Array]::Clear($raw) }
        Confirm-SigningKey $key $expected
        $parameters = [PbeParameters]::new([PbeEncryptionAlgorithm]::Aes256Cbc, [HashAlgorithmName]::SHA256, 600000)
        $encrypted = $key.ExportEncryptedPkcs8PrivateKey($password, $parameters)
        if ($interactive) {
            [Array]::Clear($password)
            $Passphrase.Dispose()
            $Passphrase = Read-Host 'Repeat backup passphrase' -AsSecureString
            $password = Get-PassphraseChars $Passphrase
        }
        $key.Dispose()
        $key = [RSA]::Create()
        Open-KeyArchive $key $encrypted $password
        Confirm-SigningKey $key $expected
        Write-NewKeyFile $Archive $encrypted
        Write-Output 'Encrypted signing key backup created.'
    } else {
        Open-KeyArchive $key (Read-KeyBytes $Archive) $password
        Confirm-SigningKey $key $expected
        if ($Restore) {
            $raw = $key.ExportPkcs8PrivateKey()
            try { $protected = [ProtectedData]::Protect($raw, $null, $scope) }
            finally { [Array]::Clear($raw) }
            Write-NewKeyFile $KeyPath $protected
            Write-Output 'Signing key restored for the current Windows user.'
        } else {
            Write-Output 'Backup matches the trusted signing key.'
        }
    }
} finally {
    if ($null -ne $password) { [Array]::Clear($password) }
    if ($interactive -and $Passphrase) { $Passphrase.Dispose() }
    $key.Dispose()
}

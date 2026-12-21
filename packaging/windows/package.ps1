#requires -Version 7.4
[CmdletBinding(DefaultParameterSetName='Package')]
param(
    [Parameter(Mandatory, ParameterSetName='Init')]
    [switch]$InitKey,
    [Parameter(Mandatory, ParameterSetName='Check')]
    [switch]$CheckOnly,
    [Parameter(ParameterSetName='Check')]
    [Parameter(ParameterSetName='Package')]
    [switch]$FromActions,
    [Parameter(ParameterSetName='Init')]
    [Parameter(ParameterSetName='Package')]
    [string]$KeyPath = "$HOME\.rusterm-release\signing-key.dpapi",
    [Parameter(ParameterSetName='Check')]
    [Parameter(ParameterSetName='Package')]
    [ValidateNotNullOrEmpty()]
    [string]$Binary,
    [Parameter(ParameterSetName='Package')]
    [string]$Compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows x64 is required' }

function Resolve-RustermRelease {
    param([string[]]$Paths, [string]$Version, [string]$BuildId)

    $diagnostics = foreach ($path in $Paths) {
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
            "Missing file: $path"
            continue
        }
        $file = Get-Item -LiteralPath $path
        $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($file.FullName)
        $product = $info.ProductName
        $actual = $info.ProductVersion
        $description = "$($file.FullName) ($($file.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss')))"
        if ([string]::IsNullOrWhiteSpace($product) -or [string]::IsNullOrWhiteSpace($actual)) {
            "Missing Windows VERSIONINFO in $description. ProductName='$product', ProductVersion='$actual'."
            continue
        }
        if ($product -ne 'Rusterm' -or $actual -ne $Version) {
            "Wrong product or version in $description. Found '$product' '$actual'."
            continue
        }
        if ($info.Comments -cne "Rusterm SHA256 $BuildId") {
            "Missing or stale build identifier in $description. Rebuild from the current sources."
            continue
        }
        $reader = [IO.BinaryReader]::new($file.OpenRead())
        try {
            $reader.BaseStream.Position = 0x3c
            $reader.BaseStream.Position = $reader.ReadUInt32()
            if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
                "Not a Windows x64 binary: $description"
                continue
            }
        } finally { $reader.Dispose() }
        return $file.FullName
    }
    throw "Expected Rusterm $Version for Windows x64.$([Environment]::NewLine)$($diagnostics -join [Environment]::NewLine)$([Environment]::NewLine)Run .\release.ps1 -Build for v$Version without -Next, or specify -Binary with a matching EXE."
}

if (!$InitKey) {
    $root = (Resolve-Path "$PSScriptRoot\..\..").Path
    $manifest = Get-Content -Raw -LiteralPath "$root\Cargo.toml"
    if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$') { throw 'Expected a stable workspace version' }
    $version = $Matches[1]
    $paths = if ($PSBoundParameters.ContainsKey('Binary')) {
        $Binary
    } else {
        $candidates = @(
            "$root\target\release\app.exe"
            "$root\target\x86_64-pc-windows-msvc\release\app.exe"
        )
        $candidates | Sort-Object -Descending -Property { [IO.File]::GetLastWriteTimeUtc($_) }
    }
    . "$PSScriptRoot\build-inputs.ps1"
    $buildId = if ($FromActions) { Get-CommittedBuildId $root } else { Get-RustermBuildId $root }
    $binaryPath = Resolve-RustermRelease -Paths $paths -Version $version -BuildId $buildId
    Write-Output "Rusterm $version (Windows x64) — $binaryPath"
    if ($CheckOnly) { return }
}

function Write-ReleaseSignature([string]$Path, [string]$Context) {
    if ((Get-Item -LiteralPath $Path).Length -gt 256MB) { throw "Asset exceeds 256 MiB: $Path" }
    $digest = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    $payload = [Text.Encoding]::ASCII.GetBytes("$Context/$version/$digest")
    $signature = $rsa.SignData($payload, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
    if (!$rsa.VerifyData($payload,$signature,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1)) { throw 'Invalid signature' }
    [IO.File]::WriteAllBytes("$Path.sig", $signature)
}

$rsa = [Security.Cryptography.RSA]::Create(3072)
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser
try {
    if ($InitKey) {
        $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $KeyPath)
        $encrypted = [Security.Cryptography.ProtectedData]::Protect($rsa.ExportPkcs8PrivateKey(), $null, $scope)
        $stream = [IO.File]::Open($KeyPath, [IO.FileMode]::CreateNew)
        try { $stream.Write($encrypted) } finally { $stream.Dispose() }
        Write-Output "Signing key created for this Windows user at $KeyPath"
        return
    }
    if (!(Test-Path -LiteralPath $KeyPath -PathType Leaf)) {
        throw "Missing signing key at $KeyPath. Restore the original DPAPI key for this Windows account or specify -KeyPath. Only before the first release, use .\package.ps1 -InitKey."
    }
    $key = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($KeyPath), $null, $scope)
    $consumed = 0
    try { $rsa.ImportPkcs8PrivateKey($key, [ref]$consumed) } finally { [Array]::Clear($key) }
    if ($FromActions) {
        $public = [IO.File]::ReadAllBytes("$PSScriptRoot\update-key.der")
        if ([Convert]::ToHexString($public) -cne [Convert]::ToHexString($rsa.ExportRSAPublicKey())) {
            throw 'The local signing key does not match the public key in the installer.'
        }
        $prefix = "Rusterm-$version-windows-x64"
        if ([IO.Path]::GetFileName($binaryPath) -cne "$prefix-update.bin") { throw 'Unexpected update file.' }
        $installer = Join-Path (Split-Path -Parent $binaryPath) "$prefix-setup.exe"
        Write-ReleaseSignature $binaryPath 'Rusterm/windows-x64/app'
        Write-ReleaseSignature $installer 'Rusterm/windows-x64'
        return
    }
    $out = New-Item -ItemType Directory -Force -Path "$root\target\installer"
    $public = Join-Path $out 'update-key.der'
    [IO.File]::WriteAllBytes($public, $rsa.ExportRSAPublicKey())
    $update = Join-Path $out "Rusterm-$version-windows-x64-update.bin"
    Copy-Item -LiteralPath $binaryPath -Destination $update -Force
    $null = Resolve-RustermRelease -Paths @($update) -Version $version -BuildId $buildId
    Write-ReleaseSignature $update 'Rusterm/windows-x64/app'
    & $Compiler "/DVersion=$version" "/DBinary=$update" "/DPublicKey=$public" "$PSScriptRoot\setup.iss"
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
    $file = Join-Path $out "Rusterm-$version-windows-x64-setup.exe"
    Write-ReleaseSignature $file 'Rusterm/windows-x64'
    $zip = [IO.Path]::ChangeExtension($file,'zip')
    Compress-Archive -LiteralPath $file -DestinationPath $zip -Force
    Write-Output "Attach to release v$version" $file "$file.sig" $zip $update "$update.sig"
} finally { $rsa.Dispose() }

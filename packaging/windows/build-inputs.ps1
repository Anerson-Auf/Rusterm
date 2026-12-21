#requires -Version 7.4

$RustermBuildPaths = @('Cargo.toml', 'Cargo.lock', '.cargo', 'rust-toolchain', 'rust-toolchain.toml', 'crates')

function Get-CommittedBuildId([string]$Root) {
    $tree = git -C $Root rev-parse 'HEAD^{tree}'
    if ($LASTEXITCODE -or $tree -cnotmatch '^[a-f0-9]{40}$') { throw 'Missing source tree.' }
    return [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::ASCII.GetBytes($tree)))
}

function Get-RustermBuildId([string]$Root) {
    # Release builds can precede the version commit. Hash file names and bytes
    # so staging or committing the same inputs preserves the identifier.
    $start = [Diagnostics.ProcessStartInfo]::new('git')
    $start.WorkingDirectory = $Root
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false, $true)
    foreach ($arg in @('ls-files', '-z', '--cached', '--others', '--exclude-standard', '--') + $RustermBuildPaths) {
        $start.ArgumentList.Add($arg)
    }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $names = $process.StandardOutput.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode) { throw 'Could not list Rusterm build inputs.' }
    } finally { $process.Dispose() }

    $files = $names.Split([char]0, [StringSplitOptions]::RemoveEmptyEntries)
    if ('Cargo.lock' -cnotin $files -or 'crates/app/Cargo.toml' -cnotin $files) {
        throw 'Missing Rusterm workspace inputs.'
    }
    [Array]::Sort($files, [StringComparer]::Ordinal)
    $hash = [Security.Cryptography.IncrementalHash]::CreateHash([Security.Cryptography.HashAlgorithmName]::SHA256)
    try {
        foreach ($name in $files) {
            $path = Join-Path $Root $name
            if (![IO.File]::Exists($path)) { continue }
            if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
                throw "Unexpected link in build inputs. Check $name"
            }
            $hash.AppendData([Text.Encoding]::UTF8.GetBytes($name))
            $hash.AppendData([byte[]]@(0))
            $stream = [IO.File]::OpenRead($path)
            try { $hash.AppendData([Security.Cryptography.SHA256]::HashData($stream)) }
            finally { $stream.Dispose() }
        }
        return [Convert]::ToHexString($hash.GetHashAndReset())
    } finally { $hash.Dispose() }
}

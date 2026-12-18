#requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Binary,
    [Parameter(Mandatory)]
    [string]$Fixture
)
$ErrorActionPreference = 'Stop'
$windows = (Resolve-Path "$PSScriptRoot\..").Path
$workspace = (Resolve-Path "$windows\..\..").Path
$exe = (Resolve-Path -LiteralPath $Binary).Path
& "$windows\package.ps1" -CheckOnly -Binary $exe
. "$windows\build-inputs.ps1"

if (Test-Path -LiteralPath $Fixture) { throw 'Use a new fixture directory.' }
$path = (New-Item -ItemType Directory -Path $Fixture).FullName
& git -C $path init --quiet
if ($LASTEXITCODE) { throw 'Could not initialize the fixture.' }
$null = New-Item -ItemType Directory -Path "$path\crates\app", "$path\packaging\windows"
Copy-Item -LiteralPath "$workspace\Cargo.toml", "$workspace\Cargo.lock" -Destination $path
Copy-Item -LiteralPath "$workspace\crates\app\Cargo.toml" -Destination "$path\crates\app"
Copy-Item -LiteralPath "$windows\build-inputs.ps1", "$windows\package.ps1" -Destination "$path\packaging\windows"
$src = Join-Path $path 'crates\app\input file.rs'
[IO.File]::WriteAllText($src, 'const VALUE: i32 = 1;')
$initial = Get-RustermBuildId $path
& git -C $path -c core.autocrlf=false add -- Cargo.lock Cargo.toml crates
if ($LASTEXITCODE -or (Get-RustermBuildId $path) -cne $initial) { throw 'Staging changed the identifier.' }
[IO.File]::WriteAllText("$path\README.md", 'Notes')
if ((Get-RustermBuildId $path) -cne $initial) { throw 'Documentation changed the identifier.' }
[IO.File]::WriteAllText($src, 'const VALUE: i32 = 2;')
$edited = Get-RustermBuildId $path
if ($edited -ceq $initial) { throw 'Missed a same-size source change.' }
[IO.File]::AppendAllText("$path\Cargo.lock", "# changed")
if ((Get-RustermBuildId $path) -ceq $edited) { throw 'Missed the lockfile change.' }

try {
    & "$path\packaging\windows\package.ps1" -CheckOnly -Binary $exe
    throw 'A stale binary passed the package check.'
} catch {
    if ($_.Exception.Message -notmatch 'stale build identifier') { throw }
}
Write-Output 'Source, lockfile, staging and stale binary checks passed.'

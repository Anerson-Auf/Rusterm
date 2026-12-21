#requires -Version 7.4
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
Set-Location -LiteralPath $root
$manifest = Get-Content -Raw -LiteralPath Cargo.toml
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$') { throw 'Missing release version.' }
$version = $Matches[1]
if ($env:GITHUB_REF -cne "refs/tags/v$version" -or $env:GITHUB_SHA -cne (git rev-parse HEAD) -or
    $env:GITHUB_SHA -cne (git rev-parse origin/main)) { throw 'Expected a version tag at the tip of main.' }

$setup = Join-Path $env:RUNNER_TEMP 'innosetup-6.7.3.exe'
Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_3/innosetup-6.7.3.exe' -OutFile $setup
if ((Get-FileHash $setup).Hash -ne '9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732') {
    throw 'Unexpected Inno Setup installer digest.'
}
$install = Start-Process -FilePath $setup -ArgumentList '/ALLUSERS /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-' -WindowStyle Hidden -Wait -PassThru
if ($install.ExitCode) { throw "Inno Setup installation failed ($($install.ExitCode))." }
$target = 'x86_64-pc-windows-msvc'
. "$PSScriptRoot\build-inputs.ps1"
$env:RUSTERM_BUILD_INPUTS = Get-CommittedBuildId $root
$env:CARGO_BUILD_JOBS = '6'
cargo build --locked --release -p app --target $target --target-dir target
if (git status --porcelain --untracked-files=all) { throw 'Build changed the checkout.' }
$out = [IO.Directory]::CreateDirectory("$root\target\installer").FullName
$base = "$out\Rusterm-$version-windows-x64"
$update = "$base-update.bin"
Copy-Item -LiteralPath "target\$target\release\app.exe" -Destination $update
& "$PSScriptRoot\package.ps1" -CheckOnly -Binary $update -FromActions
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" "/DVersion=$version" "/DBinary=$update" "/DPublicKey=$PSScriptRoot\update-key.der" "$PSScriptRoot\setup.iss"
Compress-Archive -LiteralPath "$base-setup.exe" -DestinationPath "$base-setup.zip"

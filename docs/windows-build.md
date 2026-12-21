# Check a Windows build before publishing

## Tagged Windows releases

Push a fresh lightweight `vMAJOR.MINOR.PATCH` tag at the tip of `main` after committing the matching workspace version and lockfile. The Windows release workflow builds with `--locked` and the checked-in public update key. It saves a Windows x64 artifact for 14 days. A separate job attests the installer, ZIP and update and uploads them to an unpublished GitHub release. Keep the DPAPI signing key on the original Windows account.

After the workflow succeeds, finish from a clean checkout of that same commit in PowerShell 7.4 or newer.

    .\packaging\windows\finish-actions.ps1 -Tag "v$version" -Commit (git rev-parse HEAD)

Set `$version` to the workspace version first. This command verifies the three GitHub attestations against the repository, workflow, tag and commit. It runs Doctor, signs the two binaries, scans all five files with Defender and verifies the draft before making it Latest. The local `Release.ps1` launcher automates these steps. Inno Setup is required only for local packaging.

If a run stops, inspect the workflow and draft. Resume the same tag after resolving the cause. The finalizer accepts matching signatures already uploaded. A mismatched file, unexpected asset or moved branch stops publication. Never move an existing release tag. For an independent check, download the installer and run the following command.

    gh attestation verify .\Rusterm-$version-windows-x64-setup.exe --repo Anerson-Auf/Rusterm --source-ref "refs/tags/v$version" --deny-self-hosted-runners

From `packaging/windows`, run `.\release.ps1 -Build` on Windows x64. If a version change is already in the tree, leave out `-Next`. Commit and push the release inputs, then run `.\release.ps1 -Doctor`. To inspect a particular binary, pass `-Binary` with its path.

The build resolves Cargo.lock, computes a SHA-256 identifier from repository-relative file names and contents, and invokes Cargo with `--locked`. The inputs include Cargo.toml, Cargo.lock, the crates directory, repository Cargo configuration and Rust toolchain files. Git-ignored files are outside the snapshot. Staging and committing the same bytes leave the identifier unchanged.

The Windows version resource carries the identifier. The package check compares it against the current files, including when a binary is supplied explicitly. It also checks the copied update before signing. Publication checks the copy again and requires the clean release inputs in the pushed commit. Rebuild if the identifier is missing or stale, even when the version matches.

This catches accidental reuse of an old executable. It assumes a trusted local build environment. The identifier does not authenticate a third-party binary or cover the compiler, external environment or dependency cache.

## Check the files before upload

`release.ps1 -Doctor` checks for active Microsoft Defender Antivirus, current security intelligence and [MpCmdRun](https://learn.microsoft.com/en-us/defender-endpoint/command-line-arguments-microsoft-defender-antivirus). Building and testing the app do not require Defender.

`release.ps1 -Publish` records SHA-256 digests and scans the finished installer, ZIP, update and both signatures. A scan error, a missing file or a change to any asset stops the upload. The script holds the checked files open for reading during upload and verifies the size and SHA-256 digest of each asset reported by GitHub. If that last check fails, the release may already be public. Inspect the uploaded files before announcing it.

If Defender reports a threat, stop distribution. Record the filename, SHA-256, detection name and security intelligence version. Check the build environment and the signed artifacts against the intended source revision. If the evidence points to a false positive, the publisher can [submit the exact file to Microsoft](https://www.microsoft.com/en-us/wdsi/filesubmission) as a software developer and [wait for the verdict](https://learn.microsoft.com/en-us/defender-xdr/developer-faq). A local scan cannot settle a separate detection on VirusTotal.

## Window icons

The Windows build embeds `crates/app/assets/rusterm.ico` as icon group 1. Each window uses the small and large images from that group. From the repository root, run `cargo test --locked -p app --bin app window_icons::` to check both sizes on two message-only windows.

## Regression check

Run `.\tests\build-inputs.ps1 -Binary <path-to-stamped-exe> -Fixture <new-scratch-directory>`. The test uses an isolated Git repository and does not sign, publish or launch the supplied binary.

Run `.\tests\release-assets.ps1` for the offline publishing checks. Add `-LiveScan` to scan five harmless test files with the installed Defender engine. Both modes simulate the GitHub upload.

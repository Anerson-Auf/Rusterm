# Check a Windows build before publishing

From `packaging/windows`, run `.\release.ps1 -Build` on Windows x64. If a version change is already in the tree, leave out `-Next`. Commit and push the release inputs, then run `.\release.ps1 -Doctor`. To inspect a particular binary, pass `-Binary` with its path.

The build resolves Cargo.lock, computes a SHA-256 identifier from repository-relative file names and contents, and invokes Cargo with `--locked`. The inputs include Cargo.toml, Cargo.lock, the crates directory, repository Cargo configuration and Rust toolchain files. Git-ignored files are outside the snapshot. Staging and committing the same bytes leave the identifier unchanged.

The Windows version resource carries the identifier. The package check compares it against the current files, including when a binary is supplied explicitly. It also checks the copied update before signing. Publication checks the copy again and requires the clean release inputs in the pushed commit. Rebuild if the identifier is missing or stale, even when the version matches.

This catches accidental reuse of an old executable. It assumes a trusted local build environment. The identifier does not authenticate a third-party binary or cover the compiler, external environment or dependency cache.

## Window icons

The Windows build embeds `crates/app/assets/rusterm.ico` as icon group 1. Each window uses the small and large images from that group. From the repository root, run `cargo test --locked -p app --bin app window_icons::` to check both sizes on two message-only windows.

## Regression check

Run `.\tests\build-inputs.ps1 -Binary <path-to-stamped-exe> -Fixture <new-scratch-directory>`. The test uses an isolated Git repository and does not sign, publish or launch the supplied binary.

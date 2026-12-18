# Dependency checks

The dependency workflow runs on changes to Cargo manifests, the lockfile, Cargo configuration or the workflow policy. It also checks the default branch every Monday at 06:17 UTC.

Run the same checks from the workspace root with [cargo-deny](https://embarkstudios.github.io/cargo-deny/checks/sources/cfg.html) and [cargo-audit](https://github.com/RustSec/rustsec/tree/main/cargo-audit).

```sh
cargo deny --locked --workspace --all-features check sources
cargo audit --deny unsound --deny yanked
```

Local workspace crates and crates.io are expected. Review any new Git source or alternate registry before changing `deny.toml`. A stale lockfile fails the source check.

The audit checks the committed lockfile against RustSec. Vulnerabilities, unsound crates and yanked versions fail the job. Unmaintained crates remain visible as warnings. Use `cargo tree --locked --target all -i NAME@VERSION` to identify a transitive dependency's callers.

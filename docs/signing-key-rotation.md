# Planned update signing key rotation

Use a transition release while the current key is still trusted and available. A lost or compromised key needs separate recovery and an independently authenticated installer. A transition signed with a compromised key cannot establish trust.

## Prepare

Keep the current DPAPI file. Generate a separate signing key with `package.ps1 -InitKey -KeyPath` and an unused path outside the repository. From `packaging/windows`, export only its public part into a new directory.

```powershell
$next = "$HOME\.rusterm-release\next.dpapi"
$public = "$HOME\.rusterm-release\next-public"
.\export-public-key.ps1 -KeyPath $next -OutputDirectory $public
```

Record the SHA-256 fingerprint independently. Compare it with the result of `Get-FileHash` on the exported `update-key.der`. Back up both signing keys separately. Keep DPAPI files and encrypted backups out of Git and release assets.

## Transition

1. Replace the single word `installed` in `crates/app/src/updates/update-key.hex` with the contents of the exported hex file. Review and commit only public material. This embeds the next [RSA public key](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.rsa.exportrsapublickey) in the app and its update helper.
2. Build the transition release and sign it with the current key. An existing installation can verify it using its previous trust policy. Leave this release available long enough for users to install it.
3. Keep the new public key embedded. Sign the following release with the new private key. Test the transition on a separate installation before retiring the old key.

A binary with an embedded key accepts only that key, even if the original `update-key.der` is still on disk. A failed installation can roll back to the previous executable and its original policy. Keep the embedded key in all later releases until the next rotation. Reverting to `installed` would re-enable the disk key on older installations.

Rusterm checks the latest release directly. A machine that skipped the transition cannot authenticate a later update with its old key. Install the verified transition release first or use an independently verified current installer.

Run `cargo test --locked -p app --bin app updates:: -- --include-ignored --test-threads=1` on Windows with PowerShell 7.4 or newer to exercise both sides of the transition using disposable keys.

The same command builds a windowless test program with `rustc` in a temporary installation. The updater must reject a modified executable, a damaged signature, an unexpected signing key and a mismatched release number before launch. The signed program records the update ID and exits before signalling readiness. The test checks the ID, the original executable bytes and removal of the temporary backup.

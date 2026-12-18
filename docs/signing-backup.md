# Back up the Windows signing key

Keep a trusted copy of `update-key.der` from the last verified installer. Store it separately from the encrypted archive. Use the account that created the original DPAPI key for the backup.

From `packaging/windows`, supply paths on private storage outside the checkout. The example uses a removable drive for the archive. Choose existing directories and unused output names.

```powershell
$archive = 'E:\offline\rusterm.p8'
$public = "$HOME\.rusterm-release\update-key.der"
$key = "$HOME\.rusterm-release\signing-key.dpapi"
.\signing-backup.ps1 -Backup -KeyPath $key -Archive $archive -TrustedPublicKey $public
.\signing-backup.ps1 -Check -Archive $archive -TrustedPublicKey $public
```

Choose a long, unique passphrase and keep it separate from the archive. Enter it at the hidden prompts. The script reopens the encrypted PKCS#8 data before writing it. Check reads the file again, compares the RSA public key with the trusted copy and verifies a test signature.

## Recover on another Windows account

On the destination PC set `$archive` and `$public` to the archive and independently trusted public key. Restore into a new path in an existing private directory.

```powershell
$recovered = "$HOME\.rusterm-release\recovered.dpapi"
.\signing-backup.ps1 -Restore -KeyPath $recovered -Archive $archive -TrustedPublicKey $public
.\release.ps1 -Doctor -KeyPath $recovered
```

The restored key uses [DPAPI for the current Windows user](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.protecteddata.protect). Pass the same path to the release script when publishing. Backup and restore refuse to replace an existing file. Never attach the archive or a DPAPI file to a release.

The [encrypted PKCS#8 export](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.asymmetricalgorithm.exportencryptedpkcs8privatekey) uses AES-256-CBC and PBKDF2-HMAC-SHA256 with 600,000 iterations. Only open archives from your own backup process.

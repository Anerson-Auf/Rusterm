# Saved servers

Open the SSH form, enter the host, port and username, and choose a login method. Choose Save server and enter a display name or leave it blank to use the account and host. Choose Save to keep the profile for later or Save and connect to open it now.

Enter a path such as `Production/Databases` to create nested folders. To move a server, change its folder. A folder disappears when its last server moves out. Separate tags with commas. A color label changes the server icon, and the star adds the entry to Favorites.

## Find and connect

Use Ctrl+K anywhere to find a saved server, including by folder and tag. The palette shows up to five favorites before you type and up to 32 matches as you type. Enter loads the selected profile and its saved login. Use the full library to see every match.

Choose Servers on the left or press `Ctrl+F` in the connection form. In a narrow window you can also use the search icon. Search matches names, logins, hosts, ports, folders and tags. For example, `prod sql` can match a folder and a tag on the same server. Use the arrow keys to select a result.

- Click a server to load its details and clear the previous password.
- Press Enter in search, use the arrow on a row or double-click to connect. Rusterm uses the saved login for that entry.
- Recent lists the last 20 successful connections. If exactly one direct saved profile matches the host, port, username and login method and has a stored credential, Recent opens that profile. For duplicate profiles, select the intended entry in Saved.

## Change a saved entry

Click the entry, change its connection details and choose Edit server. Save updates the selected entry. Save a copy creates a separate entry with the new details. Remove asks for confirmation and leaves connection history and trusted host fingerprints in place.

Rusterm saves the path to a key file or the selected agent fingerprint. The [profile database](profile-storage.md) contains no passwords, passphrases or private key material.

## Open a connection from the command line

```powershell
Rusterm.exe --server "Production DB"
Rusterm.exe --ssh ops@db.example.org:2222
Rusterm.exe "ssh://ops@[2001:db8::1]:2222/"
```

A saved name must match one entry exactly. An address can omit the username or port. Rusterm prompts for a missing username and uses port 22 by default. Bracket IPv6 addresses. Links cannot contain passwords, commands, query strings, key paths or fragments. Pass the link directly to the executable. Rusterm leaves the system URL handler unchanged.

On first launch, check the connection form and choose Connect. If Rusterm is already running on Windows, the same executable in the same logon session can send a request to its open window. Choose Fill form to replace the current connection draft or dismiss the request to keep it. A request never starts an SSH session on arrival.

## OpenSSH user certificates

Select a private key, then choose its user certificate in the optional field beside it. Use absolute paths to separate files, for example `id_ed25519` and `id_ed25519-cert.pub`. Enter the key passphrase if required. Saved profiles remember both paths. Portable exports omit both.

Rusterm reads the files after host key verification. It checks the certificate type, signature, validity interval and matching public key before offering it. The server decides which issuers and principals to accept. Failure stops this login. Clear the certificate field to use the key alone.

## Interactive sign-in

If the server uses keyboard-interactive as its first login method, select Prompts in the SSH form. For a password or key followed by a verification code, choose your usual password or key instead. Rusterm shows the extra step when the server accepts the first factor and requests keyboard-interactive.

Check the account and host above the message. The server supplies the instructions, field names and visibility of each answer. Enter moves to the next field and submits the last one. Choose Continue to acknowledge a message with no fields. Esc cancels the connection.

A prompt exchange can take up to two minutes, with up to eight rounds of eight fields each. Rusterm remembers the login method. It never saves the answers in the profile or uses them for equipment checks. Reconnecting requests fresh answers.

## Saved passwords and key passphrases on Windows

1. Enter the password or select a private key file and enter its passphrase. For a new server, choose Save server, check Remember password or Keep a copy of the key and passphrase and choose Save and connect. For an existing entry, use its save-and-connect button.
2. Check the SSH fingerprint before accepting a new host. Rusterm stores the password or the private key and its optional passphrase in [Windows Credential Manager](https://learn.microsoft.com/en-us/windows/win32/api/wincred/nf-wincred-credwritew) after the shell opens.
3. Select a verified profile to fill the masked password field. The eye shows the password. Use the × in the field to type a different password for this connection. The saved value stays in Windows. Imported passwords become available in the field after the first host key verification.
4. To replace a credential, choose Forget password or Forget key, confirm and save the new one. Forget the credential before deleting the entry or changing the host, port, user, key path or login method. You can rename the server and edit its folder, labels or session options at any time.

By default the profile remembers only the key path. If you opt in to a copy, Rusterm keeps the exact key file used for login (up to 48 KiB) in Windows. Replacing the original file does not rotate that copy. Forget it first to switch keys. Keep the original as a backup and keep any separate certificate file in place.

Use Copy password in the field or right-click a connected SSH terminal and choose Copy password. This copies the saved SSH password, even if you typed a temporary override. It never submits input. The button requests [exclusion from Windows clipboard history and sync](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats). While Rusterm is running it attempts to clear that clipboard item after 45 seconds. Copying anything else cancels the cleanup. Other clipboard tools can still read the password.

A saved credential belongs to one entry and Windows account on this computer. Other programs running as that Windows user can access generic credentials. Avoid saving credentials on shared Windows accounts. SQLite keeps a random reference. Duplicating or exporting a server leaves the reference behind. Equipment checks do not use the entry's credential.

If an entry was removed outside Rusterm, forget the stale reference and save the password again. If Windows or Rusterm stops during a save, an unlinked generic credential may remain under `Rusterm/SSH/` in Credential Manager.

For a manual connection without a selected server, use Save in Windows to remember or replace the password for that account, port and host key. To use an existing password, leave the field empty and choose Use saved password. Rusterm checks the host key before reading it. Manual connections keep their existing Windows credentials. Selecting a library entry switches to its own password controls.

## Outbound SSH proxy

Set `RUSTERM_SSH_PROXY` before starting Rusterm and restart the app. Use `http://proxy.example:8080` for HTTP CONNECT or `socks5://127.0.0.1:1080` for SOCKS5. The connection form displays the active proxy. Remove the setting and restart to connect directly.

The proxy receives the destination name and port. The setting applies to direct SSH connections, SFTP sessions and SSH equipment checks. A jump route connects to the first hop through the proxy and opens subsequent channels through SSH. It does not change update downloads or local port forwards. Only proxies without a login challenge are supported. Credentials, paths and unsupported schemes are rejected. A proxy error stops the connection. The SSH host key is still checked against the destination.

## Jump hosts

1. Connect to the first jump host and check its SSH fingerprint.
2. In that tab press `Ctrl+Shift+P` and choose Connect through this tab. The new form lists the jump host above the destination fields.
3. Enter the next host or select a saved connection. Check the route and choose Connect. Verify the destination key separately. Repeat from the new tab for another hop.

Rusterm opens an SSH channel on the existing connection. The last jump host resolves the destination address. Each server has its own login, shell and host key check. Up to four different jump hosts can precede the destination. Closing a jump tab disconnects its children. Closing a child leaves its parent running.

Save a server from this form to remember the route. Choose Open route on the destination to reuse the longest matching chain in this window. Rusterm opens the remaining hops in order and returns to the destination. A single matching saved profile supplies the login method for a hop. Agent and keyboard-interactive logins start automatically. Enter a password or key passphrase on the relevant step. Opening the route clears any password in the destination form.

Verify each key and answer each server's prompts separately. Cancel on a hop form to return to the destination. Switching tabs stops the sequence. Connected tabs stay open. You can still open the intermediary tabs manually. Connect remains disabled until the whole route is available.

To clear the route and any typed password, select Use a direct connection. Duplicating a tab keeps its route and opens the form with an empty password. A restored layout retains the route and opens no network connections.

Jump destinations stay out of Recent and do not authorize device checks. Use manual credentials, a key, an agent or interactive prompts for the destination. Saved Windows passwords are for direct connections only. Forget the saved password before changing a server to a jump route.

## Session options

Open Session options when saving a server. Rusterm sends an SSH keepalive after 20 seconds of inactivity by default. Enter a whole number of seconds from 1 to 65535, or 0 to turn it off.

Rusterm also requests TCP keepalive on the underlying socket after half the SSH interval, with a minimum of one second. The default is ten seconds. Setting the interval to 0 disables both requests. A jump connection uses the gateway's TCP socket.

Choose Custom terminal font to set the font family, size, line gap and cursor for that entry. Choose Use app settings to follow changes to the global font again.

Changes apply on the next connection. Reopen uses the latest settings for the same saved login. Changing the host, port, user or key in the form without saving uses the app defaults. Recent connections and imported servers also start with the defaults. The export omits terminal and keepalive settings.

## Import and export

Choose Electerm beside Servers to preview local bookmarks. If you have multiple Electerm accounts, use the down arrow to choose the account's `electerm.bookmarks.nedb` file. Rusterm reads groups from `electerm.bookmarkGroups.nedb` in the same directory. The down arrow also accepts a UTF-8 OpenSSH config or a JSON file exported by Rusterm or Electerm.

Review the addresses first. Use Ctrl+F to search, the arrow keys to move and Space to toggle a row. Selecting or clearing all affects only visible matches. Clear the selection before filtering to import just a few entries. Import saves the selected rows together without connecting. Esc cancels the import.

For Electerm, choose the exported bookmarks array, a single SSH bookmark or a full export with `bookmarks` and `bookmarkGroups`. Rusterm follows nested group membership and puts ungrouped entries in the Electerm folder. Check the name, folder, address, port and username before saving. The default port is 22. Fill in the SSH username first to supply a missing login.

### Bring over passwords from Electerm on Windows

1. In Electerm, open Settings → Sync → Export. Keep the resulting `*-electerm-all-data.json` in a private local folder. It can include passwords and other sensitive settings in plain text.
2. In Rusterm, use the down arrow beside Servers and choose that JSON file. The Electerm button reads local bookmark metadata only.
3. Review the selected rows and enable **Save passwords in Windows**. The count shows the eligible passwords. An existing entry marked **password only** will keep its settings. Choose **Import with passwords**. Leaving the switch off imports only new profiles.
4. Double-click a server and verify its SSH fingerprint on the first connection. Rusterm stores imported passwords in Windows Credential Manager and binds them to the approved host key before login. Remove the temporary export once you have checked the migration.

Rusterm requires a unique match on folder, name, address, port, username and route. It skips existing credentials, ambiguous matches, encrypted password fields and passwords without an explicit username. It ignores private keys, host fingerprints, tunnels and startup commands. The review counts duplicates separately from invalid or unsupported bookmarks. Other protocols, disabled SSH, proxies and jump routes are skipped.

The OpenSSH reader accepts literal `Host` aliases, `Host *` defaults, `HostName`, `User`, `Port` and a subset of [`ProxyJump`](https://man.openbsd.org/ssh_config.5#ProxyJump). The first value for each field wins. An alias without `HostName` becomes the address. The default port is 22. For a missing `User`, enter a username in the SSH form before opening the file.

Use `ProxyJump ops@edge:2222,bridge` to reach a host through two gateways. The preview shows the resolved accounts, addresses and ports in connection order. Scroll the address line horizontally to read a long route. Selecting only the destination keeps its full route. Open the [jump hosts](#jump-hosts) in order before connecting.

- Separate up to four hosts with commas. Put IPv6 addresses in brackets, as in `ops@[2001:db8::1]:2201`.
- An explicit user or port overrides the gateway's own `Host` entry. Rusterm also follows a gateway's own `ProxyJump` when it agrees with the listed route. A gateway without a user uses the shared default or the username from the form.
- To keep a gateway out of a catch-all route, set `ProxyJump none` in its `Host` block before `Host *`. Cycles, ambiguous aliases, conflicting routes and SSH URIs stop the import.

Rusterm puts these entries in the OpenSSH folder. The address line lists skipped `IdentityFile`, `CertificateFile` and `IdentitiesOnly` settings per alias, including defaults. Scroll horizontally to review all entries. Paths are shown literally, without expanding variables or reading the files. A host can list up to 32 identity and certificate paths. Choose authentication in Rusterm after importing. Unsupported directives, including `Include`, `Match` and `ProxyCommand`, stop the import at the indicated line. The parser runs no commands and opens no other files.

Use the up arrow to save all saved servers to a new JSON file. The file contains names, groups, tags, colors, favorites, addresses, ports and usernames, including the addresses and accounts in jump routes. Keep it private. The export excludes authentication methods, paths to key files, SSH agent identities, passwords, trusted fingerprints and login history.

Each file can contain up to 5,000 servers and 8 MiB. Rusterm skips a duplicate when the folder, name, address, port, username and route all match an existing entry. It leaves the original labels and login method intact.

# Saved servers

Open the SSH form, enter the host, port and username, and choose a login method. You can save the server before connecting. Choose Save server, enter a display name and save. Leave the name blank to use the account and host.

Enter a path such as `Production/Databases` to create nested folders. To move a server, change its folder. A folder disappears when its last server moves out. Separate tags with commas. A color label changes the server icon, and the star adds the entry to Favorites.

## Find and connect

Choose Servers on the left or press `Ctrl+F` in the connection form. In a narrow window you can also use the search icon. Search matches names, logins, hosts, ports, folders and tags. For example, `prod sql` can match a folder and a tag on the same server. Use the arrow keys to select a result.

- Click a server to load its details and clear the previous password.
- Press Enter in search, use the arrow on a row or double-click to connect with a saved key. For password login, type the password in the empty field. If a key file needs a passphrase, select the row once, enter the passphrase and choose Connect.
- Open Recent for the last 20 successful connections. Saving a server does not add it to Recent or confirm its SSH host key.

## Change a saved entry

Click the entry, change its connection details and choose Edit server. Save updates the selected entry. Save a copy creates a separate entry with the new details. Remove asks for confirmation and leaves connection history and trusted host fingerprints in place.

Rusterm saves the path to a key file or the selected agent fingerprint. The [profile database](profile-storage.md) contains no passwords, passphrases or private key material.

## Session options

Open Session options when saving a server. Rusterm sends an SSH keepalive after 20 seconds of inactivity by default. Enter a whole number of seconds from 1 to 65535, or 0 to turn it off.

Choose Custom terminal font to set the font family, size, line gap and cursor for that entry. Choose Use app settings to follow changes to the global font again.

Changes apply on the next connection. Reopen uses the latest settings for the same saved login. Changing the host, port, user or key in the form without saving uses the app defaults. Recent connections and imported servers also start with the defaults. The export omits session options.

## Import and export

Use the down arrow beside Servers to open a UTF-8 OpenSSH config or a JSON file exported by Rusterm. Review the addresses first. Use the arrow keys to move and Space to toggle a row. Import saves the selected rows together without connecting. Esc cancels the import.

The OpenSSH reader accepts literal `Host` aliases, `Host *` defaults, `HostName`, `User` and `Port`. The first value for each field wins. An alias without `HostName` becomes the address. The default port is 22. For a missing `User`, enter a username in the SSH form before opening the file.

Rusterm puts these entries in the OpenSSH folder. It skips `IdentityFile` and `IdentitiesOnly`. Configure authentication in Rusterm after importing. Unsupported directives, including `Include`, `Match`, `ProxyCommand` and `ProxyJump`, stop the import at the indicated line. No command runs and no other file is opened by the parser.

Use the up arrow to save all saved servers to a new JSON file. The file contains names, groups, tags, colors, favorites, addresses, ports and usernames. Keep it private. The export excludes authentication methods, paths to key files, SSH agent identities, passwords, trusted fingerprints and login history.

Each file can contain up to 5,000 servers and 8 MiB. Rusterm skips a duplicate when the folder, name, address, port and username all match an existing entry. It leaves the original labels and login method intact.

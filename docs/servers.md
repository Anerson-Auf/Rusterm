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

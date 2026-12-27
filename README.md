# <img src="crates/app/assets/rusterm.svg" width="32" height="32" alt=""> Rusterm

An SSH and SFTP client for Windows x64. Keep a shell open while you browse files on the same server, or open a local PowerShell tab alongside it.

[Download Rusterm for Windows x64](https://github.com/Anerson-Auf/Rusterm/releases/latest)

Under Assets, run the file ending in `-windows-x64-setup.exe`. It installs Rusterm for your Windows account.

![An SSH shell listing the same files shown in the SFTP panel](docs/ssh-sftp.svg)

## Features

- Connect with a password, a private key file, an [SSH agent](docs/ssh-agent.md) or [interactive prompts](docs/servers.md#interactive-sign-in). Verify the server fingerprint on first use.
- [Organize servers](docs/servers.md) in folders, add tags and color labels, and search across saved connections.
- Switch between SSH sessions and local PowerShell tabs. Reconnect in the same tab and keep the previous output.
- [Browse local and remote folders](docs/sftp.md) side by side. Drag files between panes and step back through each pane's history.
- [Use an SSH tab as a jump host](docs/servers.md#jump-hosts) and save a route to an internal server.
- [Forward TCP ports](docs/forwarding.md) in either direction or open a local SOCKS5 listener from an SSH tab.
- [Choose a color preset](docs/appearance.md) or set your own colors for the workspace and terminal.
- [Check a list of devices](docs/equipment.md) from Excel or a text file. Rusterm runs commands on one device at a time and retries unreachable hosts.

## Language

Use the globe in the tab bar to choose English, Russian or System. System follows the first supported language in your Windows preferences and defaults to English. Switching keeps your tabs and form entries in place. To move your language, theme, font and shortcuts to another PC, open the command palette and choose [Import or export settings](docs/settings.md).

## First connection

Click **+ PowerShell** in the tab bar to open a local terminal. When space is limited, the button shows just **+**. Choose **SSH** for a remote connection.

Choose SSH, enter the host, port and username, then enter a password, pick a key file or choose an identity in OpenSSH or Pageant. Confirm the fingerprint with the server administrator before trusting a new host. If a known host presents a different key, check why it changed before reconnecting.

Choose Split to keep the terminal beside the files. Choose Files to give both directories the full window. Use the download arrow next to a file to choose a local destination.

Rusterm stores recent connections, key paths, agent fingerprints and trusted host keys in `%LOCALAPPDATA%\Rusterm\profiles.sqlite3`. Passwords and key passphrases stay out of the database. On Windows you can [save a password](docs/servers.md#saved-passwords-on-windows) for a single server in Credential Manager.

On first use Rusterm imports `profiles.json`, keeps the original and saves a [backup](docs/profile-storage.md).

## Shortcuts

| Action | Keys |
| --- | --- |
| Find a server, tab or action | `Ctrl+K` |
| Complete a folder path | `↑` / `↓` then `Tab` |
| Open a local PowerShell tab | `Ctrl+Shift+L` |
| Open the connection form | `Ctrl+Shift+T` |
| Search servers in the connection form | `Ctrl+F` |
| Next or previous tab | `Ctrl+Tab` or `Ctrl+Shift+Tab` |
| Show two open terminals or return to one | `Ctrl+Shift+E` |
| Focus the other terminal pane | `F6` |
| Close the active tab | `Ctrl+Shift+W` |
| Copy the selection | `Ctrl+C` or `Ctrl+Shift+C` |
| Interrupt the current command | `Ctrl+C` with no selection |
| [Paste](docs/terminal-paste.md) | `Ctrl+Shift+V` or `Shift+Insert`, also `Ctrl+V` in Windows shell tabs |
| Edit before pasting | `Ctrl+Alt+V`, then `Ctrl+Enter` to paste or `Esc` to cancel |
| Scroll one page | `Shift+PageUp` or `Shift+PageDown` |

## Build from source

Install the Rust MSVC toolchain for Windows x64, Visual Studio C++ Build Tools and the Windows SDK. Run this command from the repository root to start Rusterm.

```powershell
cargo run --locked -p app -j 6
```

The SSH and SFTP tests start their own local servers.

```powershell
cargo test --locked -p rusterm-session --test loopback -j 6 -- --test-threads=6
```

## Contributing

[Bug reports](https://github.com/Anerson-Auf/Rusterm/issues) and [pull requests](https://github.com/Anerson-Auf/Rusterm/pulls) are welcome. Include the steps to reproduce the issue and your Windows and Rusterm versions. Remove hostnames, usernames and credentials from logs before sharing them.

Keep each PR focused on one change and describe how to test it. The maintainer handles release versions.

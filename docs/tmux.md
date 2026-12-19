# Reopen a remote tmux session

Edit a saved server, open its session settings and enter a tmux session name such as `ops_1`. Save the profile, then connect to it. Leave the field blank for a regular shell. Use a unique name per workspace if several terminals share the same remote account.

Rusterm requests a PTY and starts `tmux new-session -A -s ops_1` on the server. It attaches to the named session if it exists. Otherwise tmux starts a new one. With the default tmux bindings, press Ctrl+B, then D to detach. Reconnect using the saved profile to attach again. The server must have tmux on its command path and allow SSH exec requests.

Names must start with an ASCII letter or digit. The remaining characters can also include underscores and hyphens. The limit is 48 characters.

The name is local to the saved server. Exported server lists and restored tabs cannot start tmux on their own. A refused exec request ends the connection. Clear the session name and reconnect to use the normal shell.

See the [tmux manual](https://man.openbsd.org/tmux.1#new-session) for session and attachment options.

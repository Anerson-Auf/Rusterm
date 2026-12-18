# SFTP navigation

Each SSH tab has its own folder history. Back returns to the last folder you opened, even if it is in another part of the tree. Forward retraces that path. Up opens the parent directory.

Refreshing a listing, transferring a file or failing to open a folder leaves the history in place. Opening a new folder after going back discards the forward path. Rusterm keeps up to 64 visits in memory per pane. Closing the session clears them.

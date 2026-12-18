# Pasting into a terminal

Press Ctrl+Shift+V or Shift+Insert. Plain text on one line goes straight to the active terminal. A line break or tab opens a read-only preview showing the destination. Even a single trailing newline can run a command.

Review the text, then choose Paste. The preview marks line breaks with ↵ and tabs with ⇥. These marks are for display only. Rusterm sends the text captured when the preview opened, even if the clipboard changes.

Press Esc or choose Cancel to discard the paste. Switching tabs, closing the session or reconnecting also discards it.

The limit is 1 MiB of UTF-8 text. Rusterm blocks other control characters, Unicode line and paragraph separators, and bidirectional formatting controls. Windows, Unix and classic Mac line endings are normalized before the terminal applies its current paste mode.

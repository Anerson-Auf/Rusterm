# Pasting into a terminal

Press Ctrl+Shift+V or Shift+Insert. On Windows, Ctrl+V also pastes in local and SSH shells. Serial sessions and programs using the alternate screen keep their own Ctrl+V behavior.

Short, single-line text goes straight to the terminal. A line break, a tab or 256 bytes of text opens the command editor. To edit even a short line, press Ctrl+Alt+V or choose Edit paste from the terminal context menu.

Check the destination and edit the command. Enter adds a line. Ctrl+Enter or Paste sends the edited text even if the clipboard has changed. Rusterm drops trailing line breaks in shells, keeping them in serial sessions and alternate-screen applications. It never adds an extra Enter.

If the shell shows `^[[200~` or `^[[201~` around pasted text, cancel the pending command with Ctrl+C. Open the editor again and choose Without markers for this paste. This option appears when the terminal has enabled bracketed paste. **In plain mode, internal line breaks can execute commands immediately.** Check the prompt and the whole block first.

Press Esc or choose Cancel to discard the paste. Switching tabs, closing the session or reconnecting also discards it.

If the [input queue](session-input.md) is full, Rusterm keeps the text in the editor. Wait for the terminal to catch up and confirm again. A rejected paste queues no partial command.

The limit is 1 MiB of UTF-8 text. Rusterm blocks other control characters, Unicode line and paragraph separators, and bidirectional formatting controls. Windows, Unix and classic Mac line endings are normalized before the terminal applies its current paste mode.

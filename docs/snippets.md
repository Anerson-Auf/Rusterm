# Command snippets

Open the command palette with Ctrl+Shift+P and choose Command snippets. Use New snippet to save a name, an optional group and the command. The library sorts entries by group and name. Search matches words across the group, name and command. Use the arrow keys to select a result.

For example, save `systemctl status {{unit}}` under Services. Open the library from the target terminal, select the snippet and press Enter. Enter `nginx.service`, check the destination and the expanded command, then choose Paste. A repeated parameter asks for one value. Esc cancels the preview.

Rusterm removes trailing line breaks and does not append Enter. Internal line breaks can still execute commands when pasted. Check the prompt and the full command, including any flags or paths supplied as parameters. Only paste commands you trust.

A template accepts up to twelve distinct parameter names of up to 48 UTF-8 bytes each. Names accept letters, digits and underscores. Each value accepts letters, digits and `_.-:/@+` up to 256 bytes. The command can be up to 16 KiB after expansion.

The library loads on demand from the local profiles database. Names, groups and templates are plain text. Keep passwords and tokens out of them. Parameter values are not saved to the library. Your shell may keep its own command history.

Other windows receive changes after SQLite commits them. If another window has changed a snippet you are editing, reopen it to see the current version before saving.

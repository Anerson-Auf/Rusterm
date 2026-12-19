# Command snippets

Open the command palette with Ctrl+Shift+P and choose Command snippets. Use New snippet to save a name, an optional group and the command. The library sorts entries by group and name. Search matches words across the group, name and command. Use the arrow keys to select a result.

For example, save `systemctl status {{unit}}` under Services. Open the library from the target terminal, select the snippet and press Enter. Enter `nginx.service`, check the destination and the expanded command, then choose Paste. A repeated parameter asks for one value. Esc cancels the preview.

Rusterm removes trailing line breaks and does not append Enter. Internal line breaks can still execute commands when pasted. Check the prompt and the full command, including any flags or paths supplied as parameters. Only paste commands you trust.

A template accepts up to twelve distinct parameter names of up to 48 UTF-8 bytes each. Names accept letters, digits and underscores. Each value accepts letters, digits and `_.-:/@+` up to 256 bytes. The command can be up to 16 KiB after expansion.

The library loads on demand from the local profiles database. Names, groups and templates are plain text. Keep passwords and tokens out of them. Parameter values are not saved to the library. Your shell may keep its own command history.

Other windows receive changes after SQLite commits them. If another window has changed a snippet you are editing, reopen it to see the current version before saving.

## Output alerts

Open Find in a live terminal. Enter up to 256 UTF-8 bytes and choose Watch. When the exact text arrives, the tab changes color and the terminal displays a notice. Show match searches the visible terminal and scrollback. A match can leave scrollback or be overwritten before you open it. Watch again resets the alert. Closing the alert or disconnecting clears it. Each tab can watch one phrase. An alert never writes to the session.

## Reviewed command steps

Save a UTF-8 JSON file, for example

```json
[
  { "command": "pwd", "wait_for": "/srv/", "timeout_seconds": 10 },
  { "command": "date -u", "wait_for": "UTC" }
]
```

Open the target shell, check the prompt and choose Review command steps from a file in the command palette. Review the entire line, scrolling sideways if needed. Send and press Enter writes exactly that line and a carriage return. Rusterm waits for the literal output, then shows the next command for confirmation. A match can include shell echo. Always check the actual result before continuing. Cancel stops the sequence without interrupting an already running command. Timeout or disconnect ends the sequence.

Use up to 32 single-line commands in a 64 KiB file. A command can contain up to 2048 UTF-8 bytes and the expected string up to 256. The timeout defaults to 30 seconds and accepts 1 through 300. Keep credentials out of these files.

# Move settings to another PC

Open the command palette with Ctrl+Shift+P or the search button in the title bar. Choose Import or export settings.

Export saves a new JSON file with the interface language, six colors, terminal font, size, line gap, cursor shape and all ten workspace shortcuts. Choose a free filename. The file contains a font name, so install that font separately if you want the same metrics.

Older settings keep all nine original shortcuts. The local terminal uses Ctrl+Shift+L or the first free shortcut if L is already assigned.

Import opens a side-by-side preview. Check the shortcuts, especially the ones for closing a tab and opening the command palette. Esc cancels the preview. Apply to all windows saves the complete set in one database write. If another window changed the settings during review, reopen the file to compare again.

The file is limited to 16 KiB. Rusterm rejects incomplete settings, unknown fields, duplicate shortcuts and reserved keys. It leaves out server profiles, credentials, trust decisions, snippets, session contents and startup layouts.

## Changing the language

Choose the globe in the tab bar to switch languages in all windows. An open command palette keeps your query and searches the translated command names again. Snippet searches, remote filenames and unsaved editor text stay in place. If you have a broadcast open, the jump host label changes in both the recipient list and the preview. Your selected sessions stay checked.

## Storage

Rusterm reads the previous `language`, `palette.json` and `shortcuts.json` files in `%LOCALAPPDATA%\Rusterm` until the first successful settings save. It keeps those files in place. Subsequent launches use the settings row in `profiles.sqlite3`. If that row is unreadable, Rusterm shows a warning and uses the previous files or defaults. You can still access your saved connections.

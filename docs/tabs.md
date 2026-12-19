# Organize open sessions

Use the pin beside a tab name to move it to the front. Pinning keeps the current session active. In wide windows the pinned group scrolls separately so you can keep a server in view while working through the other tabs. In a narrow window all tabs share one strip, with pins first.

Drag a tab label onto another tab in the same group to put it in that position. Use the pin button to change groups. The pin replaces the close button on a pinned tab. Right-click a tab for Pin, Duplicate or Close. Duplicating an SSH tab reopens its connection form with the password field empty.

## Work in two terminals

Use the quick split for two ungrouped tabs. To keep a layout while switching to another session, use Split right or Split below instead.

Open two SSH or local sessions in Terminal mode. Press Ctrl+Shift+E or use the split button in the terminal header to show the next ready terminal. To choose another session, right-click its tab and select Show beside current tab. The same sessions stay connected.

Click a pane or press F6 to move the input focus. The highlighted header identifies the destination for keyboard input and paste. Drag the divider to adjust the width. Narrow windows stack the panes vertically.

Press Ctrl+Shift+E again to keep just the focused terminal in view. Opening a third tab, switching to Files or Together, or closing a pane also ends the split. Closing a tab still ends that session.

| Shortcut | Action |
| --- | --- |
| Ctrl+Shift+L | Open a local terminal |
| Ctrl+Shift+T | Open the SSH connection form |
| Ctrl+Shift+D | Pin or unpin the active tab |
| Ctrl+Shift+Page Up | Move the active tab one position left |
| Ctrl+Shift+Page Down | Move it one position right |
| Ctrl+Tab | Switch to the next tab in the new order |
| Ctrl+Shift+Tab | Switch to the previous tab |

## Read the status bar

The footer shows the selected session's state, transport, encoding and terminal size. Wide windows also show the number of connected tabs and the active tab name. SSH RTT is the time to send a request through the authenticated connection and receive a reply. This includes time spent waiting for the SSH client and server. It is separate from the [local input queue](session-input.md).

When keepalives are enabled Rusterm measures once after the shell opens, then at the configured interval with a minimum of 15 seconds between samples. If a probe takes over five seconds the value disappears. Rusterm waits for that reply before scheduling another probe. Set keepalive to zero to disable both periodic keepalives and latency measurements.

On Windows, waking from sleep or hibernation clears the old RTT and triggers a new check on the existing SSH connection. Rusterm waits up to 15 seconds for a fresh reply. A reply to a request sent before sleep does not count. If the check times out, the tab reports a lost connection. Choose Reopen to sign in again. Rusterm never resends commands or restarts file transfers. With keepalive set to zero there is no wake check.

## Change shortcuts

Open Keyboard shortcuts with Ctrl+Shift+K or find it in the command palette. Click a shortcut, press the replacement combination and choose Save. Esc cancels key capture. Press it again to discard the draft. Restore defaults also waits for Save. Ctrl+K always opens the title bar search, even if you reassign Ctrl+Shift+P.

The ten workspace actions use Ctrl+Shift with a letter, a digit, Enter, Page Up or Page Down. Copy, paste and text editing shortcuts are reserved. To swap two shortcuts, assign one to an unused key first. Ctrl+Tab and Ctrl+Shift+Tab keep their usual navigation behavior.

Changes take effect in all windows after the write succeeds. [Import or export settings](settings.md) includes all ten bindings.

## Find a command, tab or server

Use Ctrl+K or the title bar to find a tab or server first. Quick search shows up to five favorites at first and up to 32 matching saved servers as you type. Ctrl+Shift+P puts commands first and includes every matching server. Type a command name, part of an open tab label, a host or a server tag. Search covers saved folders even when the sidebar shows only favorites. Use the arrow keys to select a result and Enter to open it. Esc returns focus to the previous input.

Choosing a tab switches to the running session. Choosing a saved or recent server fills the connection form and clears the password. Review the address and choose Connect when ready.

## Split a terminal

Open at least two sessions. In the terminal toolbar, choose Split right or Split below, then click another connected tab. Ctrl+Tab picks the next available tab, Ctrl+Shift+Tab picks the previous one and Esc cancels. A tab belongs to one group at a time. Splitting uses the existing shells and sends no commands.

Click a terminal or its heading to focus it. Only the focused pane gets keyboard input. Drag a divider to resize both sides. Split a pane again to nest rows and columns. Ctrl+Shift+Enter maximizes the focused terminal or restores the group.

The button on a pane heading removes it from the group and keeps its tab open. Closing a tab removes its pane. Other terminals keep their sessions. Switching to Files hides the group until you return to Terminal or the split file view.

Reordering leaves the session, terminal history and SFTP queue attached to each tab.

## Work in several windows

Choose New window from the command palette to open another connection form. Windows share the SFTP divider and the collapsed state of the transfer panel. A new window queries the selected agent again without copying the current login. Move tab to new window detaches the active tab. To move it to an existing window, search for the number beside Rusterm in the destination title bar, for example `window 2`.

A moved tab keeps its shell, output, pin and SFTP history. It leaves its split group. Wait for login, file operations and profile writes to finish and close open editors before moving a tab. If the destination is busy, the tab stays in its original window.

Windows share saved servers, trusted hosts and appearance settings. Closing one window stops only the sessions it still contains. Close other windows before installing an update. The startup layout belongs to whichever window last saved it.

## Named workspaces

Use Save workspace as a file in the command palette to save all nonempty windows under a name such as `production.json`. Use a new filename for each snapshot. A workspace contains up to 12 windows and 200 tabs in total, with at most 100 tabs in one window.

Open workspace in new windows restores the saved tabs, pins, splits and SFTP views without touching current sessions. Windows that no longer fit a connected display use the default placement. Restored tabs stay disconnected. The file includes usernames, addresses and jump routes. It excludes passwords, keys, terminal output and pending jobs. Store it privately.

The default export omits directory names. Choose Save workspace with SFTP folders to include local and remote paths. After reconnecting, show the file panels and run Review saved local folder or Review saved remote folder from the palette. Check the path in the address bar. Press Enter to open it or Escape to keep the current folder. Use a workspace with local paths on the same operating system.

The workspace includes tunnel destinations. Each SSH tab saves up to eight distinct rules, with listening tunnels first and previously saved rules next. Automatic local ports stay automatic. After reconnecting, open Port forwarding and select Review for a saved rule. Check the listener and destination, then choose Start. Back lets you edit the rule. Opening a workspace and reconnecting both leave the ports closed. If a port is busy, the listener reports a bind error.

## Save a startup layout

Open the command palette and choose Save current layout for startup. Confirm to replace the saved layout. Rusterm remembers up to 100 tabs, the active tab, pins, 16 levels of splits, divider positions and the terminal or file view. Changes made later stay in this window until you save again. Each restored SSH tab uses its saved SFTP width until you drag the divider. New tabs use the last width you set.

Restored tabs are inactive. Choose Open session to start a local shell or review an SSH connection in the login form. A saved server is used only if its ID, host, port and username still match. The SFTP view returns after a successful login and starts at the default folders.

The layout in `profiles.sqlite3` holds connection addresses and usernames. It excludes credentials, key paths, terminal output, commands, directory paths and pending transfers. To stop restoring tabs, choose Forget startup layout in the palette and confirm. Open sessions stay in place.

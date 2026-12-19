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
| Ctrl+Shift+D | Pin or unpin the active tab |
| Ctrl+Shift+Page Up | Move the active tab one position left |
| Ctrl+Shift+Page Down | Move it one position right |
| Ctrl+Tab | Switch to the next tab in the new order |
| Ctrl+Shift+Tab | Switch to the previous tab |

## Split a terminal

Open at least two sessions. In the terminal toolbar, choose Split right or Split below, then click another connected tab. Ctrl+Tab picks the next available tab, Ctrl+Shift+Tab picks the previous one and Esc cancels. A tab belongs to one group at a time. Splitting uses the existing shells and sends no commands.

Click a terminal or its heading to focus it. Only the focused pane gets keyboard input. Drag a divider to resize both sides. Split a pane again to nest rows and columns. Ctrl+Shift+Enter maximizes the focused terminal or restores the group.

The button on a pane heading removes it from the group and keeps its tab open. Closing a tab removes its pane. Other terminals keep their sessions. Switching to Files hides the group until you return to Terminal or the split file view.

The order lasts for the current window. Reordering leaves each session, terminal history and SFTP queue attached to its tab.

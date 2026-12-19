# Send a line to selected SSH tabs

Check each target terminal first. The remote shell should be at an empty prompt. A terminal can also be inside an editor, password prompt or another program. Rusterm cannot tell which program will receive input.

Open the command palette with Ctrl+Shift+P and choose Broadcast command. Only connected SSH tabs in this window appear. Every selection starts empty. Use the arrow keys and Space to select up to 32 tabs, or click the rows. Enter moves from the list to the command field.

Type one line, up to 4 KiB. Choose Review to see the command and recipients, including the tab number, user, host, port and any jump hosts. Choose Send with Enter to queue it. Esc goes back from the review. Close exits broadcast mode. The normal terminal keyboard always addresses a single tab.

Rusterm checks the original sessions again and reserves their input queues together. A stale selection or a busy queue cancels the entire operation before anything is queued. A disconnect after that point can still interrupt delivery. Check each tab for output. Rusterm never retries a broadcast or saves a command to the library.

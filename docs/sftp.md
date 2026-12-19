# SSH and SFTP in the same tab

Use the controls above the shell to switch between the terminal, a split workspace and a full file browser. Switching views keeps the session and both folders open. Drag the divider to adjust the split. The split ratio and collapsed state of the transfer panel apply across tabs and are saved when you exit. In a narrow window the split shows the remote directory next to the terminal. Use the full file browser to see both directories.

The computer pane opens in Downloads or your home directory. Use the folder button to choose another location or drive. The server pane starts in the SSH account's working directory.

## Open the terminal folder

When the shell reports an absolute path using OSC 7 with the same host as the SSH profile, press `Ctrl+Shift+P` and choose Open terminal folder in SFTP. Choose Follow terminal folder or click the terminal icon above the remote pane to keep it in sync. Rusterm never enters commands in the shell. A shell that reports no path, an empty host or a different hostname will not offer these actions.

Manual remote navigation, changing tabs, hiding SFTP and invalid reports stop following. Back returns to the previous folder. The local pane keeps its location. A nested SSH session reporting another host stops following. A shell that sends no notice of a nested connection cannot be distinguished from the outer shell. Use the toggle to stop following before entering such a session.

## Open a folder by path

Click a parent name in the path to jump to that folder. Click the current folder to select the full path and see every parent up to the root.

Enter a full path such as `D:\Releases` on your computer or `/var/log` on the server. Press Enter to open it or Esc to cancel. The copy button copies the full path, even if the pane is narrow.

Type part of an absolute folder path to see matching directories. Use the arrow keys to select a suggestion. Tab or a click completes the folder and lets you continue typing. Enter opens the selected folder or the exact path you typed. Esc cancels the edit. Windows drive paths match regardless of case, while server paths are case-sensitive.

The mouse Back and Forward buttons act on the pane under the pointer. To return to a folder after a jump, use Back. Up opens the parent instead.

## Manage files and folders

Right-click a file or folder in either pane, or focus the row and press `Shift+F10`. Choose To server or To computer to copy just that item to the opposite folder. A folder copy asks for confirmation. Download to folder lets you choose another local destination. Copy path puts the full path of the item on the clipboard. Rename, Move and Delete open the same forms as File actions.

Use the plus button in either pane to create a folder or an empty file. Open File actions next to a name to rename it, move it to an existing folder on the same side, or delete it. Move takes the full path of a destination folder. Local moves stay on one Windows volume.

Check the pane, folder and name before confirming. Delete is permanent and only removes a single file or an empty folder. Press Esc to cancel. A move, rename or creation stops if the target name is already in use.

Rusterm checks the source type, file size and available timestamps again before a change. It rejects links and local reparse points. Changes to a file with the same size and timestamp, or a replacement between the check and the operation, may go undetected. Refresh after a disconnect before retrying.

## Remote properties

Choose Properties from the context menu or File actions. Check the path, size, numeric owner and group, then toggle read, write and execute permissions. For folders, execute means traversal. Review the old and new octal modes before choosing Apply permissions. Only the selected item changes.

Rusterm compares the preview with the opened SFTP handle, writes the mode through that handle and reads it back. Links, special mode bits and missing ownership or modification data block writes. Some servers only allow inspecting a directory by name. If the server refuses handle operations, Rusterm leaves the permissions alone. After a lost connection, reopen Properties to check the current mode.

## Copy a folder

Open File actions next to a folder, choose Copy folder and check the destination shown from the other pane. Confirm to start. Rusterm scans the tree first, including hidden files and empty folders. It skips symbolic links, Windows reparse points and special files. After the copy, the result shows the target name and counts of copied files and skipped entries.

The name conflict setting applies to the whole folder. Keep both creates a new folder such as `logs.v1 (1)`. Rusterm never merges trees. Each file uses the same temporary copy and final name checks as a single transfer. Stop and errors leave created folders and completed files in place. Refresh before retrying.

A scan allows up to 100,000 entries including the root and skipped items, 64 levels below the root and 16 MiB of stored names and relative paths. Checks cannot prevent another process changing a path between a check and a file operation.

## Copy files

Within Rusterm, drag a file to the other pane or onto a folder in it. To copy multiple files, hold Ctrl as you select them, then drag the selection or use a direction button. Source files stay in place. Each tab copies its queue in order and stops on an error or cancellation. Files already copied stay at the destination.

To copy a whole folder between panes, open its File actions menu and choose [Copy folder](#copy-a-folder). Dragging a folder from [Windows Explorer](#upload-from-windows-explorer) to the server pane also works. Check the destination before confirming either operation. Both skip symbolic links inside the folder.

Open Name conflicts in the SFTP toolbar to choose how this tab handles existing names. Stop ends the queue at the first collision. Skip leaves that name alone and moves to the next file. Keep both tries up to 100 numbered names such as `notes (1).txt` or `.env (1)`. The setting applies to uploads and downloads, including drops from Explorer. New tabs start with Stop.

A name taken while a file is being copied stops the transfer even with Keep both selected. Rusterm never asks to replace the other file.

Across tabs, Rusterm runs up to four transfers at once, with up to two sharing the same verified SSH host key. Aliases for the same key share the limit. A waiting tab can still use its shell. Stop cancels a wait before the transfer opens a file.

During a transfer the progress bar shows the byte count. Speed and remaining time use recent samples from the current file, excluding time spent waiting for a slot. The estimate starts after at least a quarter second of data and excludes the final rename and folder refresh.

Each pane shows the number and combined size of selected files. The Transfers panel shows progress, speed over the last five seconds, estimated time remaining and pending files. Remove a waiting item with its close button or stop the whole queue from the panel header, even when collapsed. The sidebar shortcut opens the transfer panel. History keeps the last 100 results for this connection in memory. It marks skipped items and shows the final name of each numbered copy.

Pause stops at a block boundary and frees a slot for another tab. The open file and its temporary copy stay with the SSH session. Resume waits for a slot, checks the source size and modification time and continues from the same offset. A changed or missing timestamp stops the copy. A replacement with the same size and timestamp can go undetected. Stop also works while paused. For a lost connection, see the recovery steps below.

Short uploads refresh the destination once at the end, including when you stop after a successful copy. During longer batches, the visible server pane can also refresh between files at most once every 15 seconds. Stop cancels the rest of the queue. If an intermediate read fails, uploads continue and the pane tries again at the end. Downloads leave the remote listing alone. A drop into a child folder keeps the parent open.

If the server confirms the copy but refuses to list the folder, the transfer stays in history and the queue continues. Use Refresh to read the folder again without repeating a copy.

## Transfers across tabs

Choose Transfers on the left to see active and queued files across connected tabs in this window. Each row shows the SSH account and endpoint. Idle tabs show their latest result or a count of interrupted transfers. Select a row to open its queue and manage it there. Use the arrow keys, Home, End and Enter, or press Escape to return. When only one tab has transfers, the button opens its queue directly.

## Continue an interrupted transfer

1. Reconnect with the same account, host key, address, port and jump route. Open Transfers and select Interrupted. A new connection never restarts a copy on its own.
2. Choose Check to compare the source size and modification time and see the sizes of the partial file and the destination. If the destination exists, inspect it first. A server may have completed a rename just before the connection dropped. Rusterm leaves both paths alone.
3. Choose Check contents and resume. Rusterm reads the saved prefix on both sides and compares it byte for byte before writing the remainder. This takes network time even when most of the file has arrived. A mismatch stops the copy. A second interruption keeps the record.
4. To dismiss a record, use Forget record. This keeps both files. The temporary file has a name like `.rusterm-<id>.part` in the destination folder.

Recovery covers the active file and waiting files when the source reports a size and modification time. Reconnect and open Interrupted to review each waiting path. Check verifies the source and an empty destination before starting a fresh copy. The queue never runs automatically. Removing a waiting row does not remove a local or remote file. Once the folder scan and directory creation finish, a folder copy also records its active file and remaining files with known timestamps. Reconnect to check and continue those files individually. Rusterm leaves completed files alone. An interruption during the initial scan or directory creation requires a new copy. Records under `transfers` beside the profile database contain paths, size and time. Keep that directory private. A changed timestamp or a missing file can require starting over. A matching prefix cannot detect changes confined to the remaining bytes if the source timestamp and size were preserved.

Uploads go to a temporary file. Rusterm checks the destination name with `LSTAT` before writing and again before renaming. An existing file or link, including a dangling link, counts as a conflict. A server that cannot check the name also stops the upload. The final [SFTP rename](https://datatracker.ietf.org/doc/html/draft-ietf-secsh-filexfer-02#section-6.5) relies on the server rejecting an occupied name. A lost connection can leave a `.rusterm-*.part` file on the server.

## Upload from Windows Explorer

Drag files and folders from Explorer onto the server pane or a folder inside it. Check the SSH account, destination folder and list of source paths. Choose To server to start the queue or press Esc to cancel. The computer pane can stay in a different folder.

Drop up to 1,000 top-level items at once. A link, reparse point, UNC path or duplicate name at the top level stops the batch before confirmation. Rusterm checks each file again before opening it. A change to its size or last write time since the preview stops that upload.

A dropped folder uses the same checks and conflict policy as Copy folder. The tree is scanned when its turn arrives, including hidden files and empty folders. Links inside the tree are skipped. The destination pane stays in its current directory when you drop onto a child folder.

## Filter and sort files

Open the search button in either pane. Type part of a name to filter that folder. Each pane has its own search. Use Name or Size to change the sort field, the arrow to reverse the order and the eye to hide or show hidden files. Folders stay above files. Rusterm treats names starting with a period and local files with the Windows hidden attribute as hidden.

Changing the filter or order clears the selection in that pane. The original listing keeps its scroll position. Press Esc in the filter or close it to return to the original view. Opening a different folder also closes the filter.

## Large remote folders

New folders show a read-only preview as the server sends names. Scroll while the rest arrives. The complete listing puts folders first and sorts each group by name. Use the stop button beside Reading folder to cancel. A cancelled read keeps the last successful folder and its history.

Interactive browsing stops if entry records and filenames exceed 64 MiB in one listing. Invalid names and symbolic links count toward this limit and stay out of the list.

## Copy files between servers

Open the destination folder in another SFTP tab in the same window. Select one or more files on the source server. Right-click a selected file and choose Copy to another server. The review shows the selected paths and flags names already in the destination listing. The server is checked again for each copy. A change to the destination listing requires selecting it again. Select a destination with the mouse or arrow keys. Check both accounts, paths and the name conflict setting, then choose Copy. Escape cancels the review. Select the destination again if you reconnect or change folders.

Rusterm streams the file through the client with a 64 KiB copy buffer. Both SSH connections must stay open. Pause or stop the transfer in the source tab. The destination server must allow another SFTP channel. The copy counts against the limits of both hosts and uses one global transfer slot.

The destination starts as a private `.part` file. Rusterm checks the source size and available modification time, the final size and the destination name before requesting a standard SFTP rename. It does not preserve the source mode or replace existing files. After a disconnect, check the destination before retrying. An unfinished temporary file may remain, or the rename may have completed before its reply arrived. Relays are not resumed automatically.

The test `cargo test -p rusterm-session --test loopback compare_relay_with_local_staging -- --ignored --nocapture` compares the stream with a local download followed by upload. On Windows x64, six alternating pairs on two in-memory SSH servers took a median 91.1 ms streamed and 116.9 ms staged for 4 MiB plus 17 bytes. Both paths checked the resulting bytes. These local test-profile timings exclude network latency outside the machine.

## Cached folders

Returning to a recently opened remote folder shows the last listing while Rusterm checks the server. Scroll through the preview while it refreshes. Copy, drag and folder actions wait for a fresh listing. A failed refresh returns you to the previous folder without changing Back or Forward.

Each SSH tab keeps up to eight previous listings in memory with an 8 MiB limit on their entry and name buffers. Uploads and changes on the server clear the cache. Nothing is written to disk.

## Folder bookmarks

Click the star above either pane to bookmark the current folder. Click a saved path or use the arrow keys and Enter to open it. Escape closes the list. The filled star beside a path removes the bookmark and leaves the folder intact.

Local folders belong to this Rusterm profile on the computer. Each remote list is private to the SSH host, port, account, jump route and verified host key. A different host key opens a separate list. Bookmarks stay in the local database and are excluded from server exports. Each list holds up to 512 paths.

## Folder history

Each pane in each SSH tab has its own folder history. Back returns to the last folder you opened, even if it is in another part of the tree. Forward retraces that path. Up opens the parent directory.

Back and Forward restore your place in the list. If entries have moved, Rusterm looks up the first visible name again. If it is gone, the next entry takes its place. The history stores one name and a scroll offset per visit, without retaining directory listings.

Refreshing a listing, transferring a file or failing to open a folder leaves the history in place. Opening a new folder after going back discards the forward path. Rusterm keeps up to 64 visits in memory per pane. Closing the session clears them.

# Edit text over SFTP

Right-click a remote file or open its actions and choose Edit text. Ctrl+S writes the current file. Save as creates a new file in the same folder and switches the editor to the copy. The copy must have a free name. Closing or reloading a modified buffer asks before discarding it.

The editor accepts regular UTF-8 files up to 256 KiB. It keeps a UTF-8 BOM, LF or CRLF line endings and the presence or absence of a final newline. It rejects mixed line endings, binary data and bidirectional control codes. A lost session leaves the buffer available to copy until you close it.

## Compare with the server

Choose Compare to read the current file over SFTP and jump to the first changed line. The first column numbers server lines and the second numbers draft lines. A minus marks text only on the server. A plus marks text only in the draft. The view also identifies a missing final newline.

Back or Escape returns to the same buffer. Comparing keeps the original version used to detect conflicts. If the server changed, use Save as to keep your draft or Reload to discard it after confirmation.

## Compare two files

Select one file in the local panel, open a remote file with Edit text and choose Compare local file. Rusterm reads both files again. The first column refers to the server and the second to the selected local file. Both use the same UTF-8 and size checks. Line endings and a leading UTF-8 BOM are normalized for comparison. Back restores your draft without copying text into it or saving either file.

## External editor

Choose External editor to open a temporary `draft.txt` in the system text editor. This writes the current draft to disk in plain text. The editor may keep its own backups. Avoid this option for sensitive files.

Rusterm watches the copy for changes. Save and close it in the external editor, then choose Import into draft or Discard copy. Import applies the text checks above and keeps the original server version for conflict detection. Compare or save when ready. Changes on disk never trigger an upload. Rusterm removes the temporary copy when the operation ends. A crash or an open file handle may leave it behind.

## Saving

Rusterm compares the original content and metadata before writing. It creates an exclusive temporary file in the same directory with mode 0600, checks its owner and group, writes the new data and reads it back. For replacement, the owner and group must match the original, the owner write bit must be set and special permission bits must be clear. Rusterm restores the ordinary mode bits before replacement.

After staging, Rusterm compares the original file again. If it has changed, choose Reload to discard local edits or use Save as to keep both versions. Replacement uses the [OpenSSH POSIX rename extension](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL). If the server lacks that extension, use Save as. New copies use mode 0600 and standard SFTP rename.

The last comparison and rename are separate requests. Another writer can still race the rename. Use a separate copy when edits may overlap. Replacement creates a new file, so hard links, extended attributes and ACLs may differ. If the connection drops during a save, check the destination and any leftover `.rusterm-*.part` file before retrying.

## Read large logs

For files larger than 256 KiB, choose View log from the remote file menu. Rusterm reads the last 64 KiB first. Use Home and End to read the beginning or end, Page Up and Page Down to read adjacent blocks, and F5 to fetch the latest output. Escape closes the viewer. The byte range is zero-based and excludes its upper bound.

The viewer is read-only. Scroll within each block to see its lines. Long lines may span blocks. Block boundaries preserve UTF-8 characters and CRLF pairs. If a read fails, the last loaded block stays visible. Press Ctrl+F and Enter to search from the beginning. Search is literal and case sensitive. It highlights the matching line, including matches split between blocks. Enter finds the next occurrence. After 64 blocks without a match, press Enter to continue. Escape cancels the search and returns to the log.

Choose Follow to check for new output every two seconds. Pause, navigate manually or close the viewer to stop polling. A read error also stops polling.

When the length and the last 32 bytes are unchanged, the viewer keeps the current block. A shorter file or changed bytes at the previous end trigger a rotation notice. Replacement with the same suffix and length can go undetected. F5 always fetches a fresh block. Following shows the latest 64 KiB, so rapid output can move past the visible block between checks.

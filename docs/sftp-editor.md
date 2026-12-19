# Edit text over SFTP

Right-click a remote file or open its actions and choose Edit text. Ctrl+S writes the current file. Save as creates a new file in the same folder and switches the editor to the copy. The copy must have a free name. Closing or reloading a modified buffer asks before discarding it.

The editor accepts regular UTF-8 files up to 256 KiB. It keeps a UTF-8 BOM, LF or CRLF line endings and the presence or absence of a final newline. It rejects mixed line endings, binary data and bidirectional control codes. A lost session leaves the buffer available to copy until you close it.

## Saving

Rusterm compares the original content and metadata before writing. It creates an exclusive temporary file in the same directory with mode 0600, checks its owner and group, writes the new data and reads it back. For replacement, the owner and group must match the original, the owner write bit must be set and special permission bits must be clear. Rusterm restores the ordinary mode bits before replacement.

After staging, Rusterm compares the original file again. If it has changed, choose Reload to discard local edits or use Save as to keep both versions. Replacement uses the [OpenSSH POSIX rename extension](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL). If the server lacks that extension, use Save as. New copies use mode 0600 and standard SFTP rename.

The last comparison and rename are separate requests. Another writer can still race the rename. Use a separate copy when edits may overlap. Replacement creates a new file, so hard links, extended attributes and ACLs may differ. If the connection drops during a save, check the destination and any leftover `.rusterm-*.part` file before retrying.

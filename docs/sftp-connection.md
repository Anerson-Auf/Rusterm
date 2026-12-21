# Open SFTP without a shell

Select SFTP only on the connection form, choose a server and sign in. The file browser opens with local and remote folders side by side. This works for accounts restricted to SFTP. Rusterm requests the SFTP subsystem without a PTY, a shell or tmux. If the server refuses, the tab shows the error.

For a large transfer while working in a terminal, choose the folder button in the Transfers header. You can also press `Ctrl+Shift+P` in the SSH tab and choose Open a separate SFTP connection. Check the prefilled host, port, account and jump route, then sign in. Start the copy in the new tab. Your shell and existing transfers stay where they are. Closing a shared jump host still disconnects both tabs.

The new connection checks the host key independently and starts with an empty password field. For a direct login you can explicitly select an existing saved password. Use a regular SSH login to save a new one. File-only sign-ins stay out of Recent and do not authorize equipment checks.

When at least 128 KiB remain in a download, Rusterm groups incoming blocks into local writes of up to 128 KiB. It flushes pending bytes before a pause and before completing the transfer. After a disconnect, resume verifies the prefix on disk and fetches any bytes that were still buffered.

File-only tabs cannot receive commands or join a terminal split. Saving a startup layout preserves their mode. Reopen asks for a fresh login.

Rusterm accepts up to 63 KiB of data per incoming SSH channel message. Servers that use the full allowance can deliver a large SFTP reply in fewer messages. A server can still send smaller chunks and sets its own limit for uploads.

File-only connections can have up to 32 writes in flight, about 1 MiB of packets per upload. Connections shared with a shell keep the default limit of 16. Both modes allow 16 outstanding reads. The number of simultaneous transfers stays the same.

Direct SSH connections use `TCP_NODELAY` so small writes such as keystrokes can go out while earlier data is awaiting acknowledgment. Shell and file traffic still share the connection's bandwidth. If a copy saturates the link, try the separate SFTP connection described above.

## Shell response time

On a shared connection, a copy gives other tasks a turn after eight blocks or once a block ends at least 2 ms into the current batch, whichever comes first. This also applies to resumed copies. A single block, disk flush or network round trip can take longer.

On a shared SSH connection, downloads create the temporary file and publish the completed file on blocking workers. This keeps slow disk operations off the threads that handle terminal input. Before publishing, the worker checks the destination folder, file length and cancellation state. If another program creates the destination in the meantime, the download leaves that file intact.

```powershell
cargo test --locked -p rusterm-session --test transfer_latency -- --ignored --nocapture --test-threads=1
```

The test compares a shell sharing its SSH connection with SFTP against a shell and a separate SFTP connection to the same loopback server. Each case starts with 128 eight-byte echo requests, then sends one probe at a time during a 64 MiB plus 17 byte copy. It waits 4 ms between replies and new requests. The last probe can overlap completion, so it checks that reply but excludes its time. Both copies are checked byte for byte.

Medians of three runs on Windows x64, Ryzen 9 9950X3D, unoptimized test build with three Tokio workers. Times include the input queue, both SSH peers and loopback transport. They exclude the desktop UI. The test measures shell responsiveness. A remote network, server load or shared jump can change the result.

| Copy | SSH transport | Idle echo p95 | Echo p95 during copy | Timed echoes |
| --- | --- | ---: | ---: | ---: |
| Download | Shared | 0.463 ms | 5.098 ms | 146 |
| Download | Separate | 0.472 ms | 0.668 ms | 171 |
| Upload | Shared | 0.466 ms | 1.744 ms | 93 |
| Upload | Separate | 0.484 ms | 0.336 ms | 101 |

## Local reads during uploads

When at least 252 KiB remain at the start of an upload or resume, Rusterm reads ahead in 252 KiB batches. Each batch fits four 63 KiB blocks. The copy loop still checks for a pause between blocks, and the SSH request limits stay the same. Shorter uploads skip the extra buffer. A resumed upload starts reading ahead only after verifying the remote prefix.

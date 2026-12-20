# Terminal input on disconnect

A disconnected tab keeps its scrollback. Rusterm releases queued keystrokes and pasted text when the session closes. Reopening the tab creates a fresh queue. Check the remote shell before repeating a command if the connection broke while you were typing. The server may already have run it.

## Resizing while typing

When a window resize and keystrokes are waiting together, Rusterm sends the latest size before the queued input. A redraw command then sees the new grid. During a continuous drag, the input batch goes through before the next resize.

## Read the session log

On Windows, look for `session_finished` in `%LOCALAPPDATA%\Rusterm\logs`. Match the session number with `session_started` in the same run.

| Field | Meaning |
| --- | --- |
| `input_peak_bytes` | Largest number of bytes waiting for the session writer at once. The limit is 2 MiB. |
| `input_discarded_bytes` | Accepted bytes still waiting when the queue closed. An oversized write rejected at the limit is excluded. |
| `input_batches` | Number of batches handed to the SSH or local terminal writer. A batch can include multiple keystrokes. |
| `input_wait_p95_us` | 95th percentile of queue time in microseconds for the last 256 batches, measured from the first byte in each batch. Omitted if the writer took no batches. |
| `pending_events` | Events waiting for the interface when the worker finished. |

The counters exclude resize requests, input text and server replies. Queue time ends when the writer takes a batch. Network, echo and rendering time are separate.

## Reproduce the input measurement

```sh
cargo test --locked -p rusterm-session --test loopback measure_input_wait_under_load -- --ignored --nocapture
```

The test opens 30 SSH sessions across three loopback servers with 100 columns and 30 rows. After a warm-up echo, it sends one byte per session for 256 rounds and checks every reply. It reports the range of per-session p95 values, then drops one connection and checks that all tabs still echo the right bytes after reconnecting.

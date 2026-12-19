# Session diagnostics

Choose Session diagnostics in the command palette. The left column follows the tab order in this window. Select a row or use the arrow keys to inspect a session. Enter opens its tab. Esc returns to the previous view.

The panel refreshes every second while open. It uses tab numbers and connection states, omitting hostnames, usernames, commands, paths and shell output. Opening it does not start network probes or write reports.

## Reading the numbers

- Network shows the last SSH round trip while connected. With keepalive disabled there is no sample.
- Input queue shows bytes waiting for the session writer. Peak is the highest pending byte count. Discarded counts bytes still queued when input closed.
- Input queue p95 measures the wait from the oldest write in each batch to the writer taking it. This covers the last 256 batches. It does not confirm delivery to the server.
- Terminal output counts bytes processed for this session. Terminal worker p95 measures parsing and preparation of changed rows per batch. Batches can differ in size.
- Terminal paint p95 measures CPU time in the terminal canvas, including layout updates and drawing commands. It excludes other UI and GPU presentation. While the panel covers a terminal, its last paint samples remain visible.

Both terminal percentiles use up to 120 recent samples. A p95 of 500 µs means at least 95 percent of those samples took 500 µs or less. Reconnecting clears the counters for that tab. Moving the tab between windows keeps them.

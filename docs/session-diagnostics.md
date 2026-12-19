# Session diagnostics

Choose Session diagnostics in the command palette. The left column follows the tab order in this window. Select a row or use the arrow keys to inspect a session. Enter opens its tab. Esc returns to the previous view.

The panel refreshes every second while open. It uses tab numbers and connection states, omitting hostnames, usernames, commands, paths and shell output. Opening it does not start network probes or write reports.

## Linux server monitor

Select a connected SSH shell and choose Monitor Linux server. The first reading shows memory and root filesystem usage. CPU and network rates need two samples. Usage bars flag values of 90% or more. Selecting another tab, hiding the window, closing diagnostics or disconnecting stops collection. Choose Monitor again to restart it.

Each sample uses a separate SSH exec channel and runs `head -n 1 /proc/stat && cat /proc/meminfo /proc/net/dev && LC_ALL=C df -Pk / && { printf 'uptime '; cat /proc/uptime; LC_ALL=C df -lPk 2>/dev/null | head -n 65; }`. The command runs as the connected account. The interactive shell receives no input. Sampling waits three seconds between requests. A rejected request, an eight-second timeout, an invalid reply or more than 64 KiB of output stops sampling.

CPU excludes idle and I/O wait. Memory in use is total minus available. Root disk usage divides used blocks by total blocks. Network rates sum non-loopback interfaces. A counter reset or interface change can leave one interval blank. Uptime comes from `/proc/uptime`. Choose Mounts and interfaces to reveal individual mount points and interface names for this session. The list includes up to 64 local filesystem rows from `df`. Rates for a new interface appear after its second sample. The report excludes mount points, interface names and command output.

The CPU and memory charts show the last 30 readings. New samples appear on the right. The label shows the highest value still in the chart. The first CPU reading has no previous sample and is left blank. Stopping or restarting the monitor clears both charts.

### Processes

Choose Processes while monitoring to request up to 25 processes sorted by CPU use. This restarts sampling. The additional command is `LC_ALL=C ps -eo pid=,pcpu=,rss=,comm= --sort=-pcpu 2>/dev/null | head -n 25`. It reads the executable name without command arguments. CPU is the lifetime average reported by `ps` and may exceed 100% on multicore systems. Memory is the resident set size. Choose Processes again to stop requesting this list.

## Reading the numbers

- Network shows the last SSH round trip while connected. With keepalive disabled there is no sample.
- Input queue shows bytes waiting for the session writer. Peak is the highest pending byte count. Discarded counts bytes still queued when input closed.
- Input queue p95 measures the wait from the oldest write in each batch to the writer taking it. This covers the last 256 batches. It does not confirm delivery to the server.
- Terminal output counts bytes processed for this session. Terminal worker p95 measures parsing and preparation of changed rows per batch. Batches can differ in size.
- Terminal paint p95 measures CPU time in the terminal canvas, including layout updates and drawing commands. It excludes other UI and GPU presentation. While the panel covers a terminal, its last paint samples remain visible.

Both terminal percentiles use up to 120 recent samples. A p95 of 500 µs means at least 95 percent of those samples took 500 µs or less. Reconnecting clears the counters for that tab. Moving the tab between windows keeps them.

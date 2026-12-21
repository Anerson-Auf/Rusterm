# SFTP request windows

Downloads use 64 KiB blocks. Uploads and server-to-server copies use blocks of up to 63 KiB so two standard 32 KiB SFTP packets have room for the write headers and file handles. Smaller server limits can still split a block. The default window is 16 reads and 16 writes. This test varies the request window while holding the SSH connection, packet limits and payload size constant.

On a shared connection Rusterm runs the file queue in its own Tokio task. A shell can send and receive data while a file operation is running. The two tasks still use one SSH transport and the same transfer limits. A copy yields after eight blocks (at most 512 KiB) if there is more data to transfer. This gives cancellation and other channels a turn even when both buffers are ready.

Run `cargo test --locked -p rusterm-session --test sftp_window -- --include-ignored --nocapture --test-threads=1`. The timing run is opt-in. The cancellation test runs by default.

The test prepares one upload source and uses a fresh directory for each download. A shell echo has 5 seconds to return. Channel setup and gaps between increases in the byte count each have a 30-second limit. A responsive shell cannot keep a stalled copy alive. Each case has an outer limit of 120 seconds, including final sync and publication. A timeout fails the run and identifies the direction, round, RTT and window size.

## Delayed loopback

The loopback relay runs both directions on its own single-threaded Tokio runtime. A busy SSH peer can delay its own work while the relay continues to read the sockets and release packets. The client still measures the entire round trip, including pauses in either peer.

On Windows, run at Normal process priority and record it with the results. Each direction has one socket writer. A Windows worker and a Tokio timer wait for the same packet deadline. The first to wake lets the writer continue. If the worker falls behind, the writer uses the Tokio timer alone until the worker catches up. Packets stay in order and the echo times include scheduling delays.

The table below predates the Windows timer change. Repeat the run on the same host when comparing window sizes.

Windows x64, unoptimized Rust test profile. The server and client ran on the same host. A bounded relay delays both TCP streams by half the requested round trip. Delays apply to bytes already in flight, so requests can overlap. Timer granularity and scheduling add to the requested delay. The echo samples below show the actual round trip under load.

Each run reports the slowest completed echo in `max_us` as well as `p95_us`. During that echo, `relay_late_at_max_us` records the largest delay beyond a relay packet's scheduled send time, in either direction. A late packet can belong to the transfer or the shell. The reported echo times include the full delay. This test drives the protocol directly. Use [the session benchmark](sftp-connection.md#shell-response-time) to measure the application queue and its worker. Its `busy_echo_max_us` covers the same completed probes as `busy_echo_p95_us`.

Each direction and window size ran three times in rotating order. The table shows median copy time and the median of each run's p95 shell echo time, in milliseconds. Each copy transferred 4 MiB plus 17 bytes. The timer starts after channel setup and includes publication. Every run compared the full result with the source.

| Direction | Requested RTT | Copy 8 | Copy 16 | Copy 32 | Echo 8 | Echo 16 | Echo 32 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| upload | 30 | 1908 | 1198 | 847 | 61.5 | 61.4 | 61.6 |
| upload | 80 | 2904 | 1823 | 1285 | 92.3 | 92.0 | 92.3 |
| upload | 150 | 5679 | 3547 | 2496 | 182.5 | 182.6 | 181.5 |
| download | 30 | 438 | 428 | 426 | 61.5 | 61.7 | 61.1 |
| download | 80 | 674 | 700 | 705 | 92.8 | 91.9 | 92.3 |
| download | 150 | 1242 | 1286 | 1264 | 182.4 | 182.2 | 183.4 |

Uploads took 29 to 30 percent less time at 32 than at 16 in these runs. Download times changed little. The two directions have different packet sizes. At 32 outstanding writes the default 32 KiB packet budget allows about 1 MiB in flight per active upload. A few echoes during a short copy make p95 particularly sensitive to scheduling. Repeat on the target server before drawing conclusions about its limits.

Upload timing includes inspection of the local source. The path and metadata checks run on a blocking worker so the shell can receive replies even while the filesystem is busy.

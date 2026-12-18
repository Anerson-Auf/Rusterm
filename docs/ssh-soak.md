# SSH soak test

The session test holds 30 shells open across three in-process SSH servers. It uses ephemeral host keys and loopback sockets. No terminal emulator, desktop window or external host is involved.

Run a ten-second check from the repository root.

```powershell
cargo test --locked -p rusterm-session --test soak thirty_sessions -- --ignored --nocapture --test-threads=1
```

For an eight-hour run, set `$env:RUSTERM_SOAK_SECONDS = '28800'` in the test shell first. The test accepts one second through 24 hours. Keep the computer awake for a continuous run.

Every five seconds three sessions send 128 lines each. About once a minute and on the last pass, all 30 send a batch before the test reads any replies. It compares all bytes in order, checks that input queues drained without discards and verifies that the session count stays at 30. Shutdown must bring it to zero within ten seconds.

Each checkpoint reports elapsed seconds, live sessions, total verified batches, the highest per-session queue p95 in microseconds and the longest gap between passes. A large gap can indicate suspension or scheduling delays. Queue time ends when the SSH writer takes a batch and excludes network round-trip time.

## Repeated tab closure

```powershell
cargo test --locked -p rusterm-session --test soak repeated_tab_close -- --ignored --nocapture --test-threads=1
```

Ten rounds share one session manager. Each round opens 30 shells on three fresh servers, echoes a unique session ID on every shell, checks the input queues, then drops both ends of the tab interface. The next round starts only when the manager has no sessions and Tokio has returned to its original task count. A ten-second deadline catches background work left behind after a tab closes.

On Windows, sample `Get-Process -Id <pid>` at the two checkpoints in each round. The test prints its PID and waits 250 ms at each checkpoint. Compare `HandleCount`, `WorkingSet64` and `PrivateMemorySize64` across rounds in the same process.

In one unoptimized Windows x64 run on a Ryzen 9 9950X3D, each round went from 200 handles with 30 shells to 138 after closing them. Live session and task counts returned to zero ten times. Working set after closing ranged from 14.19 to 14.42 MiB, ending at 14.41 MiB. The process includes both SSH peers and excludes the desktop UI.

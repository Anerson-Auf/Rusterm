# SSH soak test

The session test holds 30 shells open across three in-process SSH servers. It uses ephemeral host keys and loopback sockets. No terminal emulator, desktop window or external host is involved.

Run a ten-second check from the repository root.

```powershell
cargo test --locked -p rusterm-session --test soak -- --ignored --nocapture --test-threads=1
```

For an eight-hour run, set `$env:RUSTERM_SOAK_SECONDS = '28800'` in the test shell first. The test accepts one second through 24 hours. Keep the computer awake for a continuous run.

Every five seconds three sessions send 128 lines each. About once a minute and on the last pass, all 30 send a batch before the test reads any replies. It compares all bytes in order, checks that input queues drained without discards and verifies that the session count stays at 30. Shutdown must bring it to zero within ten seconds.

Each checkpoint reports elapsed seconds, live sessions, total verified batches, the highest per-session queue p95 in microseconds and the longest gap between passes. A large gap can indicate suspension or scheduling delays. Queue time ends when the SSH writer takes a batch and excludes network round-trip time.

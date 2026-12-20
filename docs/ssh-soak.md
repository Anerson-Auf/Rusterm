# SSH soak test

The `thirty_sessions` test holds 30 shells open across three in-process SSH servers. It uses ephemeral host keys and loopback sockets. No terminal emulator, desktop window or external host is involved.

The client and loopback servers share three Tokio workers, matching the desktop runtime. All three tests start up to six connections in round-robin order across the servers. The test checks readiness in the same order, starting one more connection for each ready shell. This limits the time that clients spend waiting for a handshake under load. A single 30-second deadline covers all 30 shells. Failure reports the server number, shell number and error category. The first shell on each server handles the 128-line batches.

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

## Idle memory and CPU

Run this test alone in a fresh PowerShell session. It samples the test process before opening any sockets, then at the start and end of the idle interval. Each of the 30 connections holds an empty 100 by 30 terminal grid. Default SSH keepalives stay enabled. After the interval all 30 shells must echo their own session IDs with no queued or discarded input.

```powershell
$env:RUSTERM_IDLE_SECONDS = '60'
$samples = @{}
cargo test --locked -p rusterm-session --test soak idle_session_resources -- --exact --ignored --nocapture --test-threads=1 |
    ForEach-Object {
        if ($_ -match 'idle_window=(before|start|end) pid=(\d+) active=(\d+)') {
            $p = Get-Process -Id $Matches[2]
            $samples[$Matches[1]] = [pscustomobject]@{
                Wall = [Diagnostics.Stopwatch]::GetTimestamp()
                Cpu = $p.TotalProcessorTime.TotalSeconds
                Working = $p.WorkingSet64
                Private = $p.PrivateMemorySize64
                Active = [int]$Matches[3]
            }
        }
        $_
    }
if ($LASTEXITCODE -or $samples.Count -ne 3) { throw 'Incomplete idle run' }
$elapsed = ($samples.end.Wall - $samples.start.Wall) / [Diagnostics.Stopwatch]::Frequency
if ([math]::Abs($elapsed - [double]$env:RUSTERM_IDLE_SECONDS) -gt 1) { throw 'Delayed samples' }
[pscustomobject]@{
    Sessions = $samples.end.Active
    Seconds = $elapsed
    CpuPercentOfOneCore = 100 * ($samples.end.Cpu - $samples.start.Cpu) / $elapsed
    WorkingMiBPerSession = ($samples.end.Working - $samples.before.Working) / 30 / 1MB
    PrivateMiBPerSession = ($samples.end.Private - $samples.before.Private) / 30 / 1MB
}
```

The interval defaults to one second for a smoke test. Use 1 to 600 seconds. The one-second warmup, handshakes and echo checks are outside the CPU interval. A reading of zero can mean the CPU time was shorter than the process timer resolution.

The memory deltas include the client, the three in-process servers and their shared allocations. Dividing by 30 gives a per-session average. This test excludes GPUI, GPU resources and external shell processes.

Across three 60-second runs on Windows x64 with a Ryzen 9 9950X3D, the median increase per session was 0.48 MiB of working set and 2.38 MiB of private bytes. The unoptimized test used the session and terminal code from `713d3be`. The process CPU counter did not advance during any of the three idle windows.

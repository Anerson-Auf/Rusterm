# Profile snapshots

Each window shares the last committed known hosts, verified accounts and credential references. A login still checks the exact endpoint and fingerprint in a SQLite write transaction. A repeat visit reloads the 20 most recent entries. A new verified account gets a private copy of the account set. Other windows keep their previous snapshot until commit.

Rusterm compares the connection's total change count and SQLite data version inside the transaction. Writes from another connection, unexpected changes and password saves use a fresh database snapshot. Opening the database still loads trust records before any connection starts.

## Reproduce

Run `cargo test --locked -p rusterm-session --lib measure_profiles -- --ignored --nocapture --test-threads=1`. Each fixture starts with the indicated number of known hosts and the same number of verified accounts. The test visits one additional account, then measures repeat visits. It uses a temporary database with WAL and full synchronization.

Medians on Windows x64, unoptimized Rust test profile. The baseline uses the same test on the parent revision. Each row covers seven database opens, 15 repeat visits and 15 snapshots for another window. Times exclude SSH, window creation and rendering.

| Rows | Open before (ms) | Open after (ms) | Repeat before (ms) | Repeat after (ms) | Share before (µs) | Share after (µs) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 0.96 | 1.18 | 2.15 | 2.13 | 4.3 | 1.8 |
| 5,000 | 6.89 | 7.13 | 7.42 | 2.10 | 1,151.5 | 1.8 |
| 20,000 | 24.08 | 24.21 | 23.43 | 2.14 | 4,893.4 | 1.9 |

The improvement is in repeat visits and sharing data between windows. This run showed no improvement in initial database open time.

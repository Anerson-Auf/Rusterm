# Windows pseudoconsole checks

Run `cargo test --locked -p rusterm-session --lib local::tests:: -- --ignored --test-threads=1` on Windows with Git for Windows installed. Set `RUSTERM_GIT_BIN` to the trusted directory containing `vim.exe` and `less.exe` if it differs from `%ProgramFiles%\Git\usr\bin`.

Each case starts a private ConPTY using the local session reader and writer. The test drives it through the input queue, feeds its output into the terminal parser and checks the visible text. Temporary home directories keep history and configuration separate.

The driver waits up to 30 seconds for the first visible record or the PowerShell prompt marker. A process handle alone does not mean the program can accept input. Each subsequent interaction has its own 10-second deadline. Exiting early fails the check immediately.

- PowerShell starts without a profile, reports a change from 100 × 30 to 81 × 22, reads one line and prints Cyrillic, Japanese, an emoji and a combining accent.
- Vim and less open a 240-line file. After a resize the tests jump to the last record, return to the first and exit through the program's normal keyboard commands.

The assertions cover the terminal grid. Check glyphs and font fallback visually at the intended display scale before release.

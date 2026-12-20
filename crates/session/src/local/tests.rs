use super::*;
use anyhow::{Context, ensure};
use rusterm_terminal::Screen;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

struct Console {
    output: Receiver<Event>,
    input: input::InputSender,
    screen: Screen,
}

impl Console {
    fn send(&self, bytes: &[u8]) -> Result<()> {
        self.input
            .write(bytes.to_vec())
            .map_err(|e| anyhow::anyhow!("input failed: {e:?}"))
    }

    async fn expect(&mut self, text: &str) -> Result<()> {
        if self.visible().contains(text) {
            return Ok(());
        }
        timeout(Duration::from_secs(10), async {
            while let Ok(event) = self.output.recv().await {
                if let Event::Output(bytes) = event {
                    let reply = self.screen.feed(&bytes);
                    if !reply.is_empty() {
                        self.send(&reply)?;
                    }
                    if self.visible().contains(text) {
                        return Ok(());
                    }
                }
            }
            anyhow::bail!("shell exited before {text:?}")
        })
        .await
        .with_context(|| format!("waiting for {text:?}, visible grid {:?}", self.visible()))?
    }

    fn visible(&self) -> String {
        let mut lines = vec![String::new(); usize::from(self.screen.size().rows)];
        for run in self.screen.runs(false) {
            lines[run.row].push_str(&run.text);
        }
        lines
            .iter()
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    async fn finish(&mut self) -> Result<()> {
        timeout(Duration::from_secs(8), async {
            while self.output.recv().await.is_ok() {}
        })
        .await
        .context("waiting for shell to close")?;
        Ok(())
    }

    fn resize(&mut self, size: Size) {
        self.screen.resize(size);
        self.input.resize(size);
    }

    async fn wait_for_redraw(&mut self, marker: &str) -> Result<()> {
        // ConPTY can deliver Ctrl-L before the pager sees the resize.
        // Repeat only the repaint request, never a navigation command.
        timeout(Duration::from_secs(10), async {
            loop {
                self.send(b"\x0c")?;
                if let Ok(result) = timeout(Duration::from_millis(250), self.expect(marker)).await {
                    return result;
                }
            }
        })
        .await
        .with_context(|| format!("waiting for {marker:?}, visible grid {:?}", self.visible()))?
    }
}

fn isolated(program: &Path, home: &Path) -> CommandBuilder {
    let mut command = CommandBuilder::new(program);
    command.cwd(home);
    for name in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "TMP",
        "TEMP",
    ] {
        command.env(name, home);
    }
    for name in [
        "VIMINIT",
        "EXINIT",
        "GVIMINIT",
        "LESS",
        "LESSOPEN",
        "LESSCLOSE",
        "LESSKEY",
        "LESSKEYIN",
        "LESSKEY_CONTENT",
    ] {
        command.env_remove(name);
    }
    command.env("TERM", "xterm-256color");
    command.env("LANG", "C.UTF-8");
    command.env("LESSCHARSET", "utf-8");
    command.env("LESSSECURE", "1");
    command.env("LESSHISTFILE", "-");
    command
}

async fn exercise<F, Fut>(command: CommandBuilder, script: F) -> Result<()>
where
    F: FnOnce(Console) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let stop = CancellationToken::new();
    let (input, rx) = input::channel(stop.clone(), Size::default());
    let (tx, output) = bounded(128);
    let console = Console {
        output,
        input,
        screen: Screen::default(),
    };
    let shell = run_program(rx, tx, stop.clone(), move || command);
    let driver = async {
        let result = script(console).await;
        if result.is_err() {
            stop.cancel();
        }
        result
    };
    let (exit, result) = tokio::join!(shell, driver);
    result?;
    ensure!(
        matches!(exit?, DisconnectReason::ShellExited),
        "unexpected shell termination"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "runs Windows PowerShell in a private pseudoconsole"]
async fn powershell_unicode_input_and_resize() -> Result<()> {
    let home = tempfile::tempdir()?;
    let program = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut ps = isolated(&program, home.path());
    ps.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; [Console]::WriteLine('ready'); \
         $clock=[Diagnostics.Stopwatch]::StartNew(); \
         while ([Console]::WindowWidth -ne 81 -and $clock.ElapsedMilliseconds -lt 5000) { Start-Sleep -Milliseconds 10 }; \
         [Console]::WriteLine(('size={0}x{1}' -f [Console]::WindowWidth,[Console]::WindowHeight)); \
         $line=[Console]::ReadLine(); [Console]::WriteLine('reply='+$line+' Кириллица 東京 🚀 e\u{301}'); \
         [void][Console]::ReadLine()"]);
    exercise(ps, |mut console| async move {
        console.expect("ready").await?;
        console.resize(Size { cols: 81, rows: 22 });
        console.expect("size=81x22").await?;
        console.send(b"test\r")?;
        console.expect("e\u{301}").await?;
        let text = console.visible();
        ensure!(text.contains("reply=test"), "unexpected input: {text:?}");
        ensure!(
            text.contains("Кириллица") && text.contains("東京"),
            "missing Unicode: {text:?}"
        );
        ensure!(text.contains("🚀"), "missing grapheme: {text:?}");
        console.send(b"\r")?;
        console.finish().await
    })
    .await
}

async fn pager(program: &str, args: &[&str], exit: &[u8]) -> Result<()> {
    let bin = match std::env::var_os("RUSTERM_GIT_BIN") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("ProgramFiles").context("ProgramFiles")?)
            .join(r"Git\usr\bin"),
    };
    let home = tempfile::tempdir()?;
    let text = (1..=240)
        .map(|i| format!("record-{i:04}\n"))
        .collect::<String>();
    fs::write(home.path().join("sample.txt"), text)?;
    let mut command = isolated(&bin.join(program), home.path());
    command.args(args);
    command.arg("sample.txt");
    exercise(command, |mut console| async move {
        console.expect("record-0001").await?;
        if program == "vim.exe" {
            // The first status line can precede Vim's input loop. Wait for
            // an acknowledged cursor move before sending the resize.
            console.expect("vim-size-100x30-L1").await?;
            console.send(b"2G")?;
            console.expect("vim-size-100x30-L2").await?;
        } else {
            console.expect("less-bottom-29").await?;
        }
        console.resize(Size { cols: 82, rows: 24 });
        let marker = if program == "vim.exe" {
            "vim-size-82x24-L2"
        } else {
            "less-bottom-23"
        };
        console.wait_for_redraw(marker).await?;
        console.send(b"G")?;
        console.expect("record-0240").await?;
        ensure!(!console.visible().contains("record-0001"));
        console.send(b"1G")?;
        console.expect("record-0001").await?;
        console.send(exit)?;
        console.finish().await
    })
    .await
}

#[tokio::test]
#[ignore = "runs Vim from Git for Windows in a private pseudoconsole"]
async fn vim_scroll_and_exit() -> Result<()> {
    pager(
        "vim.exe",
        &[
            "-Nu",
            "NONE",
            "-i",
            "NONE",
            "-n",
            "-R",
            "-X",
            "-c",
            "set laststatus=2 statusline=vim-size-%{&columns}x%{&lines}-L%l",
        ],
        b":q!\r",
    )
    .await
}

#[tokio::test]
#[ignore = "runs less from Git for Windows in a private pseudoconsole"]
async fn less_scroll_and_exit() -> Result<()> {
    pager("less.exe", &["-X", "-Psless-bottom-%lb"], b"q").await
}

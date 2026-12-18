use super::*;
use anyhow::Result;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use rusterm_terminal::Size;
use std::io::{Read, Write};

fn pty(size: Size) -> PtySize {
    PtySize {
        cols: size.cols,
        rows: size.rows,
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(all(test, windows))]
mod tests;

pub async fn run(
    rx: InputReader,
    tx: Sender<Event>,
    cancel: CancellationToken,
) -> Result<DisconnectReason> {
    run_program(rx, tx, cancel, || {
        #[cfg(windows)]
        let mut command = CommandBuilder::new("powershell.exe");
        #[cfg(not(windows))]
        let mut command = CommandBuilder::new_default_prog();
        command.env("TERM", "xterm-256color");
        if let Some(home) = dirs::home_dir() {
            command.cwd(home);
        }
        command
    })
    .await
}

async fn run_program(
    mut rx: InputReader,
    tx: Sender<Event>,
    cancel: CancellationToken,
    program: impl FnOnce() -> CommandBuilder + Send + 'static,
) -> Result<DisconnectReason> {
    let size = rx.initial_size();
    let _ = tx.send(Event::State(SessionState::OpeningShell)).await;
    let (mut child, mut reader, mut writer, master) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let pair = native_pty_system().openpty(pty(size))?;
            let command = program();
            let reader = pair.master.try_clone_reader()?;
            let writer = pair.master.take_writer()?;
            let child = pair.slave.spawn_command(command)?;
            Ok((child, reader, writer, pair.master))
        })
        .await??;
    let mut killer = child.clone_killer();
    let mut waiter = tokio::task::spawn_blocking(move || child.wait());
    let _ = tx.send(Event::State(SessionState::Ready)).await;
    let mut read = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut bytes = [0; 16384];
        loop {
            let n = match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => break,
                Err(e) => return Err(e.into()),
            };
            if tx
                .send_blocking(Event::Output(Bytes::copy_from_slice(&bytes[..n])))
                .is_err()
            {
                break;
            }
        }
        Ok(())
    });
    let runtime = Handle::current();
    let write = tokio::task::spawn_blocking(move || -> Result<()> {
        while let Some(input) = runtime.block_on(rx.next()) {
            match input {
                Input::Data(bytes) => {
                    writer.write_all(&bytes)?;
                    writer.flush()?;
                }
                Input::Resize(size) => master.resize(pty(size))?,
            }
        }
        Ok(())
    });
    let result = tokio::select! {
        biased;
        _=cancel.cancelled()=>Ok(DisconnectReason::User),
        result=&mut read=> result?.map(|_|DisconnectReason::ShellExited),
        result=write=>result?.map(|_|DisconnectReason::User),
        result=&mut waiter=>{
            cancel.cancel();
            result??;
            let _=tokio::time::timeout(std::time::Duration::from_secs(1), &mut read).await;
            return Ok(DisconnectReason::ShellExited);
        }
    };
    cancel.cancel();
    let _ = killer.kill();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), waiter).await;
    result
}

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

pub async fn run(rx: Receiver<Input>, tx: Sender<Event>, cancel: CancellationToken) -> Result<()> {
    let (mut child, mut reader, mut writer, master) =
        tokio::task::spawn_blocking(|| -> Result<_> {
            let pair = native_pty_system().openpty(pty(Size::default()))?;
            #[cfg(windows)]
            let mut command = CommandBuilder::new("powershell.exe");
            #[cfg(not(windows))]
            let mut command = CommandBuilder::new_default_prog();
            command.env("TERM", "xterm-256color");
            if let Some(home) = dirs::home_dir() {
                command.cwd(home);
            }
            let reader = pair.master.try_clone_reader()?;
            let writer = pair.master.take_writer()?;
            let child = pair.slave.spawn_command(command)?;
            Ok((child, reader, writer, pair.master))
        })
        .await??;
    let mut killer = child.clone_killer();
    let waiter = tokio::task::spawn_blocking(move || child.wait());
    let _ = tx.send(Event::Ready).await;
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
                .send_blocking(Event::Output(bytes[..n].to_vec()))
                .is_err()
            {
                break;
            }
        }
        Ok(())
    });
    let shutdown = rx.clone();
    let write = tokio::task::spawn_blocking(move || -> Result<()> {
        while let Ok(input) = rx.recv_blocking() {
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
        _=cancel.cancelled()=> Ok(()),
        result=&mut read=> result?,
        result=write=>result?,
        _=waiter=> {
            shutdown.close();
            let _=tokio::time::timeout(std::time::Duration::from_secs(1), &mut read).await;
            return Ok(());
        }
    };
    shutdown.close();
    let _ = killer.kill();
    result
}

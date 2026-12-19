use super::{MAX_BYTES, Request};
use identity::Identity;
use std::{io, os::windows::io::AsRawHandle, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    sync::mpsc,
    time::{sleep, timeout},
};
use windows_sys::Win32::{
    Foundation::ERROR_PIPE_BUSY,
    Storage::FileSystem::SECURITY_ANONYMOUS,
    System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
};

mod identity;
#[cfg(test)]
mod tests;

const TIMEOUT: Duration = Duration::from_secs(3);

fn endpoint() -> io::Result<(Identity, String)> {
    let id = Identity::read(std::process::id())?;
    let name = format!(r"\\.\pipe\Rusterm.Desktop.A24C9673.{:016x}", id.logon);
    Ok((id, name))
}

pub fn forward(request: &Request) -> io::Result<()> {
    let (id, name) = endpoint()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async { timeout(TIMEOUT, send(&id, &name, request)).await? })
}

async fn send(id: &Identity, name: &str, request: &Request) -> io::Result<()> {
    let mut pipe = loop {
        match ClientOptions::new()
            .security_qos_flags(SECURITY_ANONYMOUS)
            .open(name)
        {
            Ok(pipe) => break pipe,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) =>
            {
                sleep(Duration::from_millis(40)).await
            }
            Err(e) => return Err(e),
        }
    };
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    id.check(pid)?;
    let wire = request.encode();
    if wire.len() > MAX_BYTES + 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    pipe.write_u16(wire.len() as u16).await?;
    pipe.write_all(wire.as_bytes()).await?;
    if pipe.read_u8().await? != 1 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    Ok(())
}

pub fn listen(rt: &tokio::runtime::Handle) -> io::Result<mpsc::Receiver<Request>> {
    let (id, name) = endpoint()?;
    let _guard = rt.enter();
    let pipe = ServerOptions::new()
        .first_pipe_instance(true)
        .max_instances(1)
        .reject_remote_clients(true)
        .create(name)?;
    let (tx, rx) = mpsc::channel(4);
    rt.spawn(accept(pipe, id, tx));
    Ok(rx)
}

async fn accept(mut pipe: NamedPipeServer, id: Identity, tx: mpsc::Sender<Request>) {
    loop {
        tokio::select! {
            _=tx.closed()=>return,
            result=pipe.connect()=>if result.is_err(){return}
        }
        let _ = timeout(TIMEOUT, receive(&mut pipe, &id, &tx)).await;
        let _ = pipe.disconnect();
    }
}

async fn receive(
    pipe: &mut NamedPipeServer,
    id: &Identity,
    tx: &mpsc::Sender<Request>,
) -> io::Result<()> {
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    id.check(pid)?;
    let length = pipe.read_u16().await? as usize;
    if !(2..=MAX_BYTES + 1).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    pipe.read_exact(&mut bytes).await?;
    let request = std::str::from_utf8(&bytes)
        .ok()
        .and_then(Request::decode)
        .ok_or(io::ErrorKind::InvalidData)?;
    pipe.write_u8(u8::from(tx.try_send(request).is_ok()))
        .await?;
    // Wait for the client to read the reply before disconnecting the pipe.
    let _ = pipe.read_u8().await;
    Ok(())
}

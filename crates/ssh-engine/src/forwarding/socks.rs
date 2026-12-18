use super::valid_host;
use std::{
    io::{self, ErrorKind},
    net::{Ipv4Addr, Ipv6Addr},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

pub(super) async fn reply(socket: &mut TcpStream, status: u8) -> io::Result<()> {
    // direct-tcpip does not report the outgoing socket address on the SSH server.
    socket.write_all(&[5, status, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

async fn reject(socket: &mut TcpStream, status: u8) -> io::Result<(String, u16)> {
    reply(socket, status).await?;
    Err(ErrorKind::InvalidInput.into())
}

pub(super) async fn request(socket: &mut TcpStream) -> io::Result<(String, u16)> {
    if socket.read_u8().await? != 5 {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut methods = [0; 255];
    let len = socket.read_u8().await? as usize;
    socket.read_exact(&mut methods[..len]).await?;
    if !methods[..len].contains(&0) {
        socket.write_all(&[5, 255]).await?;
        return Err(ErrorKind::PermissionDenied.into());
    }
    socket.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    socket.read_exact(&mut header).await?;
    let [version, command, reserved, kind] = header;
    if version != 5 || reserved != 0 {
        return reject(socket, 1).await;
    }
    if command != 1 {
        return reject(socket, 7).await;
    }
    let host = match kind {
        1 => Ipv4Addr::from(socket.read_u32().await?).to_string(),
        4 => Ipv6Addr::from(socket.read_u128().await?).to_string(),
        3 => {
            let len = socket.read_u8().await? as usize;
            let mut domain = vec![0; len];
            socket.read_exact(&mut domain).await?;
            let Ok(host) = String::from_utf8(domain) else {
                return reject(socket, 8).await;
            };
            host
        }
        _ => return reject(socket, 8).await,
    };
    let port = socket.read_u16().await?;
    if !valid_host(&host) || port == 0 {
        return reject(socket, 8).await;
    }
    Ok((host, port))
}

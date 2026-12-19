use crate::SshError;
use std::{io, net::IpAddr, sync::OnceLock};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

#[derive(Debug)]
pub struct Proxy {
    protocol: &'static str,
    host: String,
    port: u16,
}

fn valid_host(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok()
        || (!host.is_empty()
            && host.len() <= 253
            && host
                .strip_suffix('.')
                .unwrap_or(host)
                .split('.')
                .all(|label| {
                    (1..=63).contains(&label.len())
                        && label
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                }))
}

fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

impl Proxy {
    fn parse(value: &str) -> Option<Self> {
        let (scheme, address) = value.split_once("://")?;
        let protocol = match scheme {
            "http" => "http",
            "socks5" => "socks5",
            _ => return None,
        };
        let (host, port) = address.rsplit_once(':')?;
        let host = if let Some(ip) = host.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            ip.parse::<std::net::Ipv6Addr>().ok()?;
            ip
        } else if host.contains(':') {
            return None;
        } else {
            host
        };
        if !valid_host(host) || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port = port.parse::<u16>().ok().filter(|n| *n != 0)?;
        Some(Self {
            protocol,
            host: host.into(),
            port,
        })
    }

    pub fn configured() -> Result<Option<&'static Self>, SshError> {
        static PROXY: OnceLock<Result<Option<Proxy>, ()>> = OnceLock::new();
        PROXY
            .get_or_init(|| {
                let Some(setting) = std::env::var_os("RUSTERM_SSH_PROXY") else {
                    return Ok(None);
                };
                Self::parse(setting.to_str().ok_or(())?).map(Some).ok_or(())
            })
            .as_ref()
            .map(Option::as_ref)
            .map_err(|_| SshError::ProxyFailed)
    }

    pub fn label(&self) -> String {
        format!("{}://{}", self.protocol, authority(&self.host, self.port))
    }

    pub(crate) async fn open(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        if !valid_host(host) || port == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut socket = TcpStream::connect((self.host.as_str(), self.port)).await?;
        socket.set_nodelay(true)?;
        if self.protocol == "http" {
            http_connect(&mut socket, host, port).await?;
        } else {
            socks_connect(&mut socket, host, port).await?;
        }
        Ok(socket)
    }
}

async fn http_connect(socket: &mut TcpStream, host: &str, port: u16) -> io::Result<()> {
    let target = authority(host, port);
    let request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    socket.write_all(request.as_bytes()).await?;
    // The SSH banner may arrive in the same packet as the end of the headers.
    let mut response = Vec::new();
    while response.len() < 8192 {
        response.push(socket.read_u8().await?);
        if response.ends_with(b"\r\n\r\n") {
            let mut fields = response
                .split(|&b| b == b'\r')
                .next()
                .unwrap_or_default()
                .split(|&b| b == b' ');
            if matches!(fields.next(), Some(b"HTTP/1.0" | b"HTTP/1.1"))
                && matches!(fields.next(), Some([b'2', b'0'..=b'9', b'0'..=b'9']))
            {
                return Ok(());
            }
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}

async fn socks_connect(socket: &mut TcpStream, host: &str, port: u16) -> io::Result<()> {
    socket.write_all(&[5, 1, 0]).await?;
    if socket.read_u16().await? != 0x0500 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut request = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            request.push(1);
            request.extend_from_slice(&ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(4);
            request.extend_from_slice(&ip.octets());
        }
        Err(_) => {
            request.extend_from_slice(&[3, host.len() as u8]);
            request.extend_from_slice(host.as_bytes());
        }
    }
    request.extend_from_slice(&port.to_be_bytes());
    socket.write_all(&request).await?;
    let mut header = [0; 4];
    socket.read_exact(&mut header).await?;
    if header[..3] != [5, 0, 0] {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let n = match header[3] {
        1 => 4,
        4 => 16,
        3 => socket.read_u8().await? as usize,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    if n == 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    socket.read_exact(&mut [0; 257][..n + 2]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_proxy_addresses_without_credentials() {
        for bad in [
            "http://:443",
            "https://proxy:8080",
            "socks5://u:p@proxy:80",
            "http://host:0",
            "http://server:8080/",
            "http://[bogus]:80",
            "socks5://host:65536",
            "http://host\r\n:80",
        ] {
            assert!(Proxy::parse(bad).is_none());
        }
        assert!(!valid_host("remote\r\nOther"));
        let addr = "http://[::1]:8080";
        assert_eq!(Proxy::parse(addr).unwrap().label(), addr);
    }
}

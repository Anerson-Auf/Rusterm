use socket2::{SockRef, TcpKeepalive};
use std::{
    io::{self, ErrorKind},
    pin::Pin,
    sync::{Arc, OnceLock},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportFailure {
    PeerDisconnect(u32),
    Socket(ErrorKind, Option<i32>),
    Eof,
    KeepaliveTimeout,
    Timeout,
    Protocol,
}

impl TransportFailure {
    pub(crate) fn from_ssh(reason: russh::client::DisconnectReason<russh::Error>) -> Self {
        use russh::{Error as Ssh, client::DisconnectReason::*};
        match reason {
            ReceivedDisconnect(info) => Self::PeerDisconnect(info.reason_code as u32),
            Error(Ssh::IO(e)) => Self::socket(&e),
            Error(Ssh::KeepaliveTimeout) => Self::KeepaliveTimeout,
            Error(Ssh::InactivityTimeout | Ssh::ConnectionTimeout) => Self::Timeout,
            Error(Ssh::HUP | Ssh::Disconnect) => Self::Eof,
            Error(_) => Self::Protocol,
        }
    }

    fn socket(e: &io::Error) -> Self {
        Self::Socket(e.kind(), e.raw_os_error())
    }
}

pub(crate) type FailureSlot = Arc<OnceLock<TransportFailure>>;

pub(crate) struct Transport {
    socket: TcpStream,
    failure: FailureSlot,
}

impl Transport {
    pub(crate) fn new(socket: TcpStream, interval: Option<Duration>, failure: FailureSlot) -> Self {
        let _ = socket.set_nodelay(true);
        if let Some(interval) = interval {
            let idle = (interval / 2).max(Duration::from_secs(1));
            let keepalive = TcpKeepalive::new().with_time(idle);
            #[cfg(windows)]
            let keepalive = keepalive.with_interval(idle.max(Duration::from_secs(10)));
            let _ = SockRef::from(&socket).set_tcp_keepalive(&keepalive);
        }
        Self { socket, failure }
    }

    fn record<T>(&self, result: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if let Poll::Ready(Err(e)) = &result {
            let _ = self.failure.set(TransportFailure::socket(e));
        }
        result
    }
}

impl AsyncRead for Transport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.remaining();
        let result = Pin::new(&mut self.socket).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) && before != 0 && before == buf.remaining() {
            let _ = self.failure.set(TransportFailure::Eof);
        }
        self.record(result)
    }
}

impl AsyncWrite for Transport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.socket).poll_write(cx, buf);
        self.record(result)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

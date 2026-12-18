//! Session-scoped TCP forwarding. The client never requests a wildcard listener.
mod remote;
mod socks;

pub(crate) use remote::Routes;

use crate::{SessionState, SshSession};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const LIMIT: usize = 16;
const OPEN: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Local { host: String, port: u16 },
    Remote { port: u16 },
    Socks5,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// Use zero to allocate a local listener. A remote listener needs an explicit port.
    pub listen: u16,
    pub mode: Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Bind,
    Disconnected,
    RemoteDenied,
    CancelUnconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Listening(u16),
    Stopped,
    Failed(Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    pub active: usize,
    pub failed: u64,
}

pub struct Tunnel {
    state: watch::Receiver<Status>,
    stop: CancellationToken,
}

impl Tunnel {
    pub fn status(&self) -> Status {
        *self.state.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<Status> {
        self.state.clone()
    }

    pub fn stop(&self) {
        self.stop.cancel();
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Rule {
    pub fn valid(&self) -> bool {
        match &self.mode {
            Mode::Local { host, port } => *port != 0 && valid_host(host),
            Mode::Remote { port } => self.listen != 0 && *port != 0,
            Mode::Socks5 => true,
        }
    }
}

fn valid_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return !ip.is_unspecified() && !ip.is_multicast();
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

impl SshSession {
    /// Start a forward on the current Tokio runtime. Dropping the handle stops it.
    pub fn forward(self: &Arc<Self>, rule: Rule) -> Result<Tunnel, Error> {
        if !self.is_connected() {
            return Err(Error::Disconnected);
        }
        if !rule.valid() {
            return Err(Error::Invalid);
        }
        let (updates, state) = watch::channel(Status {
            phase: Phase::Starting,
            active: 0,
            failed: 0,
        });
        let stop = CancellationToken::new();
        let tunnel = Tunnel {
            state,
            stop: stop.clone(),
        };
        let session = self.clone();
        let mut lifecycle = session.subscribe();
        tokio::spawn(async move {
            if stop.is_cancelled() || !session.is_connected() {
                updates.send_modify(|s| s.phase = Phase::Stopped);
                return;
            }
            let result = match rule.mode {
                Mode::Remote { port } => {
                    remote::run(&session, rule.listen, port, &stop, &updates, &mut lifecycle).await
                }
                mode => local(&session, rule.listen, mode, &stop, &updates, &mut lifecycle).await,
            };
            updates.send_modify(|s| {
                s.phase = result.map_or_else(Phase::Failed, |_| Phase::Stopped);
                s.active = 0;
            });
        });
        Ok(tunnel)
    }
}

async fn local(
    session: &Arc<SshSession>,
    listen: u16,
    mode: Mode,
    stop: &CancellationToken,
    updates: &watch::Sender<Status>,
    lifecycle: &mut watch::Receiver<SessionState>,
) -> Result<(), Error> {
    let listener = TcpListener::bind((LOOPBACK, listen))
        .await
        .map_err(|_| Error::Bind)?;
    let address = listener.local_addr().map_err(|_| Error::Bind)?;
    let mut connections = JoinSet::new();
    updates.send_modify(|s| s.phase = Phase::Listening(address.port()));
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = lifecycle.wait_for(|s| *s != SessionState::Connected) => break,
            done = connections.join_next(), if !connections.is_empty() => {
                completed(updates, connections.len(), done);
            }
            client = listener.accept(), if connections.len() < LIMIT => {
                let (socket, peer) = client.map_err(|_| Error::Bind)?;
                connections.spawn(relay(session.clone(), mode.clone(), socket, peer));
                updates.send_modify(|s| s.active = connections.len());
            }
        }
    }
    drop(listener);
    connections.shutdown().await;
    Ok(())
}

fn completed(
    updates: &watch::Sender<Status>,
    active: usize,
    task: Option<Result<io::Result<()>, tokio::task::JoinError>>,
) {
    updates.send_modify(|s| {
        s.active = active;
        if !matches!(task, Some(Ok(Ok(())))) {
            s.failed = s.failed.saturating_add(1);
        }
    });
}

async fn relay(
    session: Arc<SshSession>,
    mode: Mode,
    mut socket: TcpStream,
    peer: SocketAddr,
) -> io::Result<()> {
    let dynamic = mode == Mode::Socks5;
    let (host, port) = match mode {
        Mode::Local { host, port } => (host, port),
        Mode::Socks5 => timeout(OPEN, socks::request(&mut socket)).await??,
        Mode::Remote { .. } => unreachable!(),
    };
    let channel = timeout(
        OPEN,
        session.handle.channel_open_direct_tcpip(
            host,
            port.into(),
            peer.ip().to_string(),
            peer.port().into(),
        ),
    )
    .await;
    if dynamic {
        let code = match &channel {
            Ok(Ok(_)) => 0,
            Ok(Err(_)) => 5,
            Err(_) => 4,
        };
        socks::reply(&mut socket, code).await?;
    }
    let mut stream = channel?.map_err(io::Error::other)?.into_stream();
    copy_bidirectional(&mut socket, &mut stream).await?;
    Ok(())
}

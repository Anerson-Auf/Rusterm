use super::{Error, LIMIT, LOOPBACK, OPEN, Phase, SessionState, SshSession, Status, completed};
use russh::{
    Channel,
    client::{ChannelOpenHandle, Msg},
};
use std::{
    collections::{HashMap, hash_map::Entry},
    io,
    net::IpAddr,
    sync::{Arc, Mutex},
};
use tokio::{
    io::copy_bidirectional,
    net::TcpStream,
    sync::{mpsc, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

struct Incoming {
    channel: Channel<Msg>,
    reply: ChannelOpenHandle,
}

#[derive(Default, Clone)]
pub(crate) struct Routes(Arc<Mutex<HashMap<u16, mpsc::Sender<Incoming>>>>);

impl Routes {
    fn reserve(&self, port: u16) -> Result<mpsc::Receiver<Incoming>, Error> {
        let mut routes = self.0.lock().unwrap();
        let Entry::Vacant(slot) = routes.entry(port) else {
            return Err(Error::Bind);
        };
        let (sender, receiver) = mpsc::channel(LIMIT);
        slot.insert(sender);
        Ok(receiver)
    }

    pub(crate) fn offer(
        &self,
        address: &str,
        port: u32,
        origin: &str,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
    ) {
        // Dropping russh's pending reply rejects the channel. Never connect to
        // a client-side destination supplied by the peer.
        if address != "127.0.0.1" || !origin.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
            return;
        }
        let Ok(port) = u16::try_from(port) else {
            return;
        };
        if let Some(tx) = self.0.lock().unwrap().get(&port) {
            let _ = tx.try_send(Incoming { channel, reply });
        }
    }

    fn remove(&self, port: u16) {
        self.0.lock().unwrap().remove(&port);
    }
}

pub(super) async fn run(
    session: &SshSession,
    listen: u16,
    port: u16,
    stop: &CancellationToken,
    updates: &watch::Sender<Status>,
    lifecycle: &mut watch::Receiver<SessionState>,
) -> Result<(), Error> {
    let mut incoming = session.routes.reserve(listen)?;
    let request = session.handle.tcpip_forward("127.0.0.1", listen.into());
    let bound = match timeout(OPEN, request).await {
        Ok(Ok(actual)) => actual == 0 || actual == u32::from(listen),
        Ok(Err(_)) => {
            session.routes.remove(listen);
            return Err(Error::RemoteDenied);
        }
        Err(_) => false,
    };

    let mut clients = JoinSet::new();
    if bound && !stop.is_cancelled() {
        updates.send_modify(|s| s.phase = Phase::Listening(listen));
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                _ = lifecycle.wait_for(|s| *s != SessionState::Connected) => break,
                done = clients.join_next(), if !clients.is_empty() => {
                    completed(updates, clients.len(), done);
                }
                next = incoming.recv() => {
                    let Some(client) = next else {break;};
                    if clients.len() == LIMIT {
                        updates.send_modify(|s| s.failed = s.failed.saturating_add(1));
                        continue;
                    }
                    clients.spawn(connect(client,port));
                    updates.send_modify(|s| s.active = clients.len());
                }
            }
        }
    }
    drop(incoming);
    clients.shutdown().await;
    if session.is_connected() {
        let cancel = session
            .handle
            .cancel_tcpip_forward("127.0.0.1", listen.into());
        if !matches!(timeout(OPEN, cancel).await, Ok(Ok(()))) {
            // Leave a closed sender in the map so that a late channel can
            // never be routed to a different local service on this session.
            return Err(Error::CancelUnconfirmed);
        }
    }
    session.routes.remove(listen);
    if bound {
        Ok(())
    } else {
        Err(Error::RemoteDenied)
    }
}

async fn connect(incoming: Incoming, port: u16) -> io::Result<()> {
    let mut socket = timeout(OPEN, TcpStream::connect((LOOPBACK, port))).await??;
    incoming.reply.accept().await;
    copy_bidirectional(&mut incoming.channel.into_stream(), &mut socket).await?;
    Ok(())
}

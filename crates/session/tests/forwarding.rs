use russh::{
    Channel,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use rusterm_ssh_engine::{
    AuthMethod, Config, Disconnect, KeepAliveConfig, SshSession,
    forwarding::{Error, Mode, Phase, Rule, Status, Tunnel},
};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(5);
const LOCAL: &str = "127.0.0.1";

struct Peer {
    connected: Option<oneshot::Sender<server::Handle>>,
    cancelled: mpsc::UnboundedSender<u32>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
    async fn auth_succeeded(&mut self, session: &mut Session) -> Result<(), Self::Error> {
        let _ = self.connected.take().unwrap().send(session.handle());
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        origin: &str,
        source: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if !matches!(host, "echo.test" | "127.0.0.1" | "::1")
            || port != 1234
            || origin != LOCAL
            || source == 0
        {
            return Ok(());
        }
        reply.accept().await;
        tokio::spawn(async move {
            let (mut read, mut write) = tokio::io::split(channel.into_stream());
            let _ = tokio::io::copy(&mut read, &mut write).await;
            let _ = write.shutdown().await;
        });
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        addr: &str,
        port: &mut u32,
        _: &mut Session,
    ) -> Result<bool, Self::Error> {
        Ok(addr == LOCAL && matches!(*port, 4444 | 4445))
    }

    async fn cancel_tcpip_forward(
        &mut self,
        addr: &str,
        port: u32,
        _: &mut Session,
    ) -> Result<bool, Self::Error> {
        if addr != LOCAL || port != 4444 {
            return Ok(false);
        }
        let _ = self.cancelled.send(port);
        Ok(true)
    }
}

async fn link() -> (
    Arc<SshSession>,
    server::Handle,
    mpsc::UnboundedReceiver<u32>,
) {
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let (connected, handle) = oneshot::channel();
    let (cancelled, cancels) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let config = Arc::new(server::Config {
            keys: vec![key],
            ..Default::default()
        });
        let peer = Peer {
            connected: Some(connected),
            cancelled,
        };
        let session = server::run_stream(config, socket, peer).await.unwrap();
        let _ = session.await;
    });
    let config = Config {
        fingerprint: Some(pin),
        host: LOCAL.into(),
        port,
        username: "test".into(),
        connect_timeout: WAIT,
        auth_timeout: WAIT,
        auth: AuthMethod::WithPassword {
            password: String::new(),
        },
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(30),
            max_attempts: 2,
        },
    };
    (
        Arc::new(SshSession::connect(config).await.unwrap()),
        handle.await.unwrap(),
        cancels,
    )
}

async fn wait(tunnel: &Tunnel, check: impl Fn(&Status) -> bool) -> Phase {
    let mut updates = tunnel.subscribe();
    timeout(WAIT, updates.wait_for(check))
        .await
        .unwrap()
        .unwrap()
        .phase
}

async fn started(tunnel: &Tunnel) -> u16 {
    match wait(tunnel, |s| s.phase != Phase::Starting).await {
        Phase::Listening(port) => port,
        phase => panic!("expected listener, got {phase:?}"),
    }
}

async fn stop(tunnel: &Tunnel, phase: Phase) {
    tunnel.stop();
    assert_eq!(
        wait(tunnel, |s| matches!(
            s.phase,
            Phase::Stopped | Phase::Failed(_)
        ))
        .await,
        phase
    );
    assert_eq!(tunnel.status().active, 0);
}

async fn check_echo(socket: &mut TcpStream) {
    let payload: Vec<u8> = (0..100_001).map(|i| i as u8).collect();
    socket.write_all(&payload).await.unwrap();
    let mut reply = vec![0; payload.len()];
    timeout(WAIT, socket.read_exact(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(reply == payload);
}

#[tokio::test]
async fn local_forward_owns_its_listener_and_active_sockets() {
    let (ssh, _peer, _) = link().await;
    let mode = Mode::Local {
        host: "echo.test".into(),
        port: 1234,
    };
    let tunnel = ssh
        .forward(Rule {
            listen: 0,
            mode: mode.clone(),
        })
        .unwrap();
    let port = started(&tunnel).await;
    let duplicate = ssh.forward(Rule { listen: port, mode }).unwrap();
    assert_eq!(
        wait(&duplicate, |s| s.phase != Phase::Starting).await,
        Phase::Failed(Error::Bind)
    );
    let mut socket = TcpStream::connect((LOCAL, port)).await.unwrap();
    check_echo(&mut socket).await;
    assert_eq!(tunnel.status().active, 1);
    stop(&tunnel, Phase::Stopped).await;
    assert!(timeout(WAIT, socket.read_u8()).await.unwrap().is_err());
    let bound = TcpListener::bind((LOCAL, port)).await.unwrap();
    drop(bound);
    assert!(ssh.is_connected());
}

async fn socks(port: u16, target: &[u8], code: u8) -> TcpStream {
    let mut socket = TcpStream::connect((LOCAL, port)).await.unwrap();
    socket.write_all(&[5, 2, 2, 0]).await.unwrap();
    assert_eq!(
        timeout(WAIT, socket.read_u16()).await.unwrap().unwrap(),
        0x0500
    );
    socket.write_all(target).await.unwrap();
    let mut response = [0; 10];
    timeout(WAIT, socket.read_exact(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response, [5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
    socket
}

#[tokio::test]
async fn socks5_passes_names_and_addresses_to_ssh_and_rejects_unsupported_commands() {
    let (ssh, _peer, _) = link().await;
    let tunnel = ssh
        .forward(Rule {
            listen: 0,
            mode: Mode::Socks5,
        })
        .unwrap();
    let port = started(&tunnel).await;
    let mut denied = TcpStream::connect((LOCAL, port)).await.unwrap();
    denied.write_all(&[5, 1, 2]).await.unwrap();
    assert_eq!(
        timeout(WAIT, denied.read_u16()).await.unwrap().unwrap(),
        0x05ff
    );
    socks(port, &[5, 3, 0, 1], 7).await;
    socks(port, &[5, 2, 0, 1], 7).await;
    socks(port, &[5, 1, 0, 9], 8).await;
    socks(port, &[5, 1, 0, 3, 2, b'/', b'x', 4, 210], 8).await;
    socks(port, &[5, 1, 0, 1, 127, 0, 0, 1, 0, 1], 5).await;
    let mut ipv6 = vec![5, 1, 0, 4];
    ipv6.extend(1u128.to_be_bytes());
    ipv6.extend(1234u16.to_be_bytes());
    for address in [
        b"\x05\x01\x00\x03\x09echo.test\x04\xd2".as_slice(),
        &ipv6,
        &[5, 1, 0, 1, 127, 0, 0, 1, 4, 210],
    ] {
        check_echo(&mut socks(port, address, 0).await).await;
    }
    wait(&tunnel, |s| s.failed >= 6).await;
    let mut pending = TcpStream::connect((LOCAL, port)).await.unwrap();
    pending.write_all(&[5]).await.unwrap();
    ssh.disconnect(Disconnect::ByApplication, "test")
        .await
        .unwrap();
    assert_eq!(
        wait(&tunnel, |s| s.phase == Phase::Stopped).await,
        Phase::Stopped
    );
    assert!(timeout(WAIT, pending.read_u8()).await.unwrap().is_err());
}

#[tokio::test]
async fn remote_forward_checks_both_addresses_and_cancels_the_matching_port() {
    let (ssh, peer, mut cancels) = link().await;
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let rule = Rule {
        listen: 4444,
        mode: Mode::Remote { port },
    };
    let tunnel = ssh.forward(rule.clone()).unwrap();
    assert_eq!(started(&tunnel).await, 4444);
    let duplicate = ssh.forward(rule.clone()).unwrap();
    assert_eq!(
        wait(&duplicate, |s| s.phase != Phase::Starting).await,
        Phase::Failed(Error::Bind)
    );
    for (addr, listen, from) in [
        (LOCAL, 4443, LOCAL),
        ("0.0.0.0", 4444, LOCAL),
        (LOCAL, 4444, "192.0.2.1"),
        (LOCAL, 70000, LOCAL),
    ] {
        assert!(
            timeout(
                WAIT,
                peer.channel_open_forwarded_tcpip(addr, listen, from, 3000)
            )
            .await
            .unwrap()
            .is_err()
        );
    }
    let mut channel = timeout(
        WAIT,
        peer.channel_open_forwarded_tcpip(LOCAL, 4444, LOCAL, 3000),
    )
    .await
    .unwrap()
    .unwrap()
    .into_stream();
    let (mut client, source) = timeout(WAIT, listener.accept()).await.unwrap().unwrap();
    assert!(source.ip().is_loopback());
    channel.write_all(b"from-server").await.unwrap();
    let mut received = [0; 11];
    timeout(WAIT, client.read_exact(&mut received))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received, *b"from-server");
    client.write_all(b"from-client").await.unwrap();
    timeout(WAIT, channel.read_exact(&mut received))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received, *b"from-client");
    stop(&tunnel, Phase::Stopped).await;
    assert_eq!(cancels.try_recv().unwrap(), 4444);
    assert!(
        timeout(
            WAIT,
            peer.channel_open_forwarded_tcpip(LOCAL, 4444, LOCAL, 3000)
        )
        .await
        .unwrap()
        .is_err()
    );
    let second = ssh.forward(rule).unwrap();
    assert_eq!(started(&second).await, 4444);
    let mut state = second.subscribe();
    drop(second);
    timeout(WAIT, state.wait_for(|s| s.phase == Phase::Stopped))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cancels.try_recv().unwrap(), 4444);
}

#[tokio::test]
async fn remote_rejections_do_not_leave_a_live_route() {
    let (ssh, peer, _) = link().await;
    let request = |listen| {
        ssh.forward(Rule {
            listen,
            mode: Mode::Remote { port: 1234 },
        })
        .unwrap()
    };
    assert_eq!(
        wait(&request(4443), |s| s.phase != Phase::Starting).await,
        Phase::Failed(Error::RemoteDenied)
    );
    let tunnel = request(4445);
    assert_eq!(started(&tunnel).await, 4445);
    stop(&tunnel, Phase::Failed(Error::CancelUnconfirmed)).await;
    assert!(
        timeout(
            WAIT,
            peer.channel_open_forwarded_tcpip(LOCAL, 4445, LOCAL, 3000)
        )
        .await
        .unwrap()
        .is_err()
    );
    assert_eq!(
        wait(&request(4445), |s| s.phase != Phase::Starting).await,
        Phase::Failed(Error::Bind)
    );
}

#[tokio::test]
async fn incomplete_socks_greetings_are_bounded_and_do_not_block_other_rules() {
    let (ssh, _peer, _) = link().await;
    let dynamic = ssh
        .forward(Rule {
            listen: 0,
            mode: Mode::Socks5,
        })
        .unwrap();
    let port = started(&dynamic).await;
    let mut pending = Vec::new();
    for _ in 0..17 {
        let socket = timeout(WAIT, TcpStream::connect((LOCAL, port)))
            .await
            .unwrap()
            .unwrap();
        pending.push(socket);
    }
    wait(&dynamic, |s| s.active == 16).await;
    let other = ssh
        .forward(Rule {
            listen: 0,
            mode: Mode::Local {
                host: LOCAL.into(),
                port: 1234,
            },
        })
        .unwrap();
    let mut socket = TcpStream::connect((LOCAL, started(&other).await))
        .await
        .unwrap();
    check_echo(&mut socket).await;
    assert_eq!(dynamic.status().active, 16);
    stop(&dynamic, Phase::Stopped).await;
    check_echo(&mut socket).await;
    stop(&other, Phase::Stopped).await;
}

#[test]
fn rejects_empty_or_unsafe_endpoints() {
    for host in [
        "",
        "a..b",
        "host:22",
        "foo/bar",
        "a\nb",
        "0.0.0.0",
        "::",
        "ff02::1",
        &"a".repeat(64),
    ] {
        assert!(
            !Rule {
                listen: 0,
                mode: Mode::Local {
                    host: host.into(),
                    port: 1234
                }
            }
            .valid()
        );
    }
    assert!(
        !Rule {
            listen: 0,
            mode: Mode::Remote { port: 22 }
        }
        .valid()
    );
    assert!(
        !Rule {
            listen: 22,
            mode: Mode::Remote { port: 0 }
        }
        .valid()
    );
}

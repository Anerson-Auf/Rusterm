use russh::{
    Channel, ChannelId, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use rusterm_session::{Event, Profile, SessionEvents, SessionManager, SessionState, Target};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, time::timeout};

const SERVERS: usize = 3;
const PER_SERVER: usize = 10;
const STEP: Duration = Duration::from_secs(5);

struct Echo {
    channel: Option<Channel<Msg>>,
    token: Arc<str>,
}

impl server::Handler for Echo {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        Ok(if user == "loopback" && password == self.token.as_ref() {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)
    }

    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = None;
        session.channel_success(id)
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(id, data.to_vec())
    }
}

async fn start_server(
    manager: &SessionManager,
    tabs: &mut Vec<(rusterm_session::Session, SessionEvents)>,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let token: Arc<str> = format!("{:032x}", rand::random::<u128>()).into();
    for _ in 0..PER_SERVER {
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "loopback".into(),
                key: None,
            },
            pin: Some(pin.clone()),
            secret: token.to_string(),
        };
        tabs.push(manager.start(target, Default::default()));
    }
    tokio::spawn(async move {
        for _ in 0..PER_SERVER {
            let (socket, _) = listener.accept().await.unwrap();
            let config = config.clone();
            let handler = Echo {
                channel: None,
                token: token.clone(),
            };
            tokio::spawn(async move {
                let server = server::run_stream(config, socket, handler).await.unwrap();
                let _ = server.await;
            });
        }
    });
    Ok(())
}

async fn expect_echo(events: &SessionEvents, mut remaining: &[u8]) -> anyhow::Result<()> {
    while !remaining.is_empty() {
        let Event::Output(bytes) = events.recv().await? else {
            anyhow::bail!("unexpected session event")
        };
        anyhow::ensure!(
            !bytes.is_empty() && remaining.starts_with(&bytes),
            "unexpected output"
        );
        remaining = &remaining[bytes.len()..];
    }
    Ok(())
}

#[tokio::test]
#[ignore = "30 loopback sessions, set RUSTERM_SOAK_SECONDS=28800 for eight hours"]
async fn thirty_sessions() -> anyhow::Result<()> {
    let seconds = match std::env::var("RUSTERM_SOAK_SECONDS") {
        Ok(value) => value.parse::<u64>()?,
        Err(std::env::VarError::NotPresent) => 10,
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!((1..=86400).contains(&seconds));
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let mut tabs = Vec::new();
    for _ in 0..SERVERS {
        start_server(&manager, &mut tabs).await?;
    }
    timeout(Duration::from_secs(30), async {
        for (_, events) in &tabs {
            loop {
                match events.recv().await? {
                    Event::State(SessionState::Ready) => break,
                    Event::State(state) if !state.closed() => {}
                    _ => anyhow::bail!("failed to open shell"),
                }
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;

    let started = Instant::now();
    let mut previous = started;
    let mut longest = Duration::ZERO;
    let mut verified = 0u64;
    let mut tick = 0u64;
    loop {
        let now = Instant::now();
        longest = longest.max(now - previous);
        previous = now;
        let done = started.elapsed().as_secs() >= seconds;
        let sweep = tick % 12 == 0 || done;
        assert_eq!(manager.active(), SERVERS * PER_SERVER);
        let mut batch = Vec::new();
        for (i, (tab, events)) in tabs.iter().enumerate() {
            if sweep || i % PER_SERVER == 0 {
                let bytes = format!("session {i:02} batch {tick:06} output\r\n")
                    .repeat(if i % PER_SERVER == 0 { 128 } else { 1 })
                    .into_bytes();
                tab.write(bytes.clone()).unwrap();
                batch.push((events, bytes));
            }
        }
        timeout(Duration::from_secs(15), async {
            for (events, bytes) in batch {
                expect_echo(events, &bytes).await?;
                verified += 1;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        if sweep {
            let mut max_wait = 0;
            for (session, _) in &tabs {
                let stats = session.input_stats();
                assert_eq!((stats.pending_bytes, stats.discarded_bytes), (0, 0));
                max_wait = max_wait.max(stats.wait_p95_us.unwrap());
            }
            eprintln!(
                "elapsed_s={} active={} verified={verified} max_queue_p95_us={} longest_gap_ms={}",
                started.elapsed().as_secs(),
                manager.active(),
                max_wait,
                longest.as_millis()
            );
        }
        if done {
            break;
        }
        tick += 1;
        tokio::time::sleep(
            STEP.min(Duration::from_secs(seconds).saturating_sub(started.elapsed())),
        )
        .await;
    }
    timeout(Duration::from_secs(10), manager.shutdown()).await?;
    assert_eq!(manager.active(), 0);
    Ok(())
}

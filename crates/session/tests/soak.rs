use anyhow::Context;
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

async fn start_server() -> anyhow::Result<impl Fn() -> Target> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let token: Arc<str> = format!("{:032x}", rand::random::<u128>()).into();
    let secret = token.clone();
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
    Ok(move || Target::Ssh {
        profile: Profile {
            host: "127.0.0.1".into(),
            port,
            user: "loopback".into(),
            key: None,
        },
        pin: Some(pin.clone()),
        secret: secret.to_string(),
    })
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

async fn wait_for_shell(events: &SessionEvents) -> anyhow::Result<()> {
    loop {
        match events.recv().await? {
            Event::State(SessionState::Ready) => return Ok(()),
            Event::State(SessionState::Failed(error)) => anyhow::bail!("SSH {:?}", error.kind),
            Event::State(state) if state.closed() => anyhow::bail!("{state:?}"),
            Event::State(_) => {}
            _ => anyhow::bail!("unexpected event before shell readiness"),
        }
    }
}

async fn open_tabs(
    manager: &SessionManager,
) -> anyhow::Result<Vec<(rusterm_session::Session, SessionEvents)>> {
    let mut servers = Vec::with_capacity(SERVERS);
    for _ in 0..SERVERS {
        servers.push(start_server().await?);
    }
    // Both peers share the runtime. Refill slots in launch order without
    // waiting for an entire batch to finish.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let total = SERVERS * PER_SERVER;
    let mut tabs = Vec::with_capacity(total);
    let mut targets = servers.iter().cycle().take(total);
    for target in targets.by_ref().take(2 * SERVERS) {
        tabs.push(manager.start(target(), Default::default()));
    }
    for i in 0..total {
        tokio::time::timeout_at(deadline, wait_for_shell(&tabs[i].1))
            .await
            .context("30 second startup deadline elapsed")
            .and_then(|result| result)
            .with_context(|| format!("server {}, shell {}", i % SERVERS + 1, i / SERVERS + 1))?;
        if let Some(target) = targets.next() {
            tabs.push(manager.start(target(), Default::default()));
        }
    }
    Ok(tabs)
}

async fn verify_tabs(tabs: &[(rusterm_session::Session, SessionEvents)]) -> anyhow::Result<()> {
    timeout(Duration::from_secs(15), async {
        for (tab, _) in tabs {
            tab.write(tab.id.0.to_be_bytes().to_vec()).unwrap();
        }
        for (tab, events) in tabs {
            expect_echo(events, &tab.id.0.to_be_bytes()).await?;
            let stats = tab.input_stats();
            assert_eq!((stats.pending_bytes, stats.discarded_bytes), (0, 0));
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "set RUSTERM_IDLE_SECONDS=60 to sample the process with 30 idle SSH sessions"]
async fn idle_session_resources() -> anyhow::Result<()> {
    let seconds = match std::env::var("RUSTERM_IDLE_SECONDS") {
        Ok(value) => value.parse::<u64>()?,
        Err(std::env::VarError::NotPresent) => 1,
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!((1..=600).contains(&seconds));
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let checkpoint = |stage: &str| {
        println!(
            "idle_window={stage} pid={} active={}",
            std::process::id(),
            manager.active()
        );
    };
    checkpoint("before");
    tokio::time::sleep(Duration::from_millis(500)).await;

    let tabs = open_tabs(&manager).await?;
    let screens: Vec<_> = tabs
        .iter()
        .map(|_| rusterm_terminal::Screen::default())
        .collect();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(manager.active(), SERVERS * PER_SERVER);
    checkpoint("start");
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    checkpoint("end");
    assert_eq!(manager.active(), SERVERS * PER_SERVER);
    tokio::time::sleep(Duration::from_millis(500)).await;

    verify_tabs(&tabs).await?;
    drop(screens);
    timeout(Duration::from_secs(10), manager.shutdown()).await?;
    assert_eq!(manager.active(), 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "opens and drops ten batches of 30 loopback SSH sessions"]
async fn repeated_tab_close() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Handle::current();
    let manager = SessionManager::new(runtime.clone());
    let tasks = runtime.metrics().num_alive_tasks();
    for round in 1..=10 {
        let tabs = open_tabs(&manager).await?;
        assert_eq!(manager.active(), SERVERS * PER_SERVER);
        verify_tabs(&tabs).await?;
        eprintln!(
            "round={round} pid={} active={}",
            std::process::id(),
            manager.active()
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
        // Closing tabs drops both handles. Keep the manager alive for the next round.
        drop(tabs);
        timeout(Duration::from_secs(10), async {
            while manager.active() != 0 || runtime.metrics().num_alive_tasks() != tasks {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "round {round} left {} sessions and {} tasks, started with {tasks} tasks",
                manager.active(),
                runtime.metrics().num_alive_tasks()
            )
        })?;
        eprintln!("round={round} active=0 tasks={tasks}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "30 loopback sessions, set RUSTERM_SOAK_SECONDS=28800 for eight hours"]
async fn thirty_sessions() -> anyhow::Result<()> {
    let seconds = match std::env::var("RUSTERM_SOAK_SECONDS") {
        Ok(value) => value.parse::<u64>()?,
        Err(std::env::VarError::NotPresent) => 10,
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!((1..=86400).contains(&seconds));
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let tabs = open_tabs(&manager).await?;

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
            if sweep || i < SERVERS {
                let bytes = format!("session {i:02} batch {tick:06} output\r\n")
                    .repeat(if i < SERVERS { 128 } else { 1 })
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

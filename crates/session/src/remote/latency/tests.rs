use super::*;
use russh::{
    keys::{Algorithm, HashAlg, PrivateKey},
    server,
};
use rusterm_ssh_engine::{AuthMethod, Config, KeepAliveConfig};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{Notify, Semaphore},
    time::timeout,
};

impl Resume for Arc<Notify> {
    async fn resumed(&mut self) {
        self.notified().await;
    }
}

struct Server;

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
}

struct Gate {
    hold: AtomicBool,
    waiting: Notify,
    replies: Semaphore,
}

async fn connect(gate: Arc<Gate>) -> anyhow::Result<SshSession> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let (stream, bridge) = tokio::io::duplex(128 * 1024);
    tokio::spawn(async move {
        if let Ok(server) = server::run_stream(config, stream, Server).await {
            let _ = server.await;
        }
    });
    tokio::spawn(async move {
        let (mut client, _) = listener.accept().await?;
        let (mut receive, mut send) = client.split();
        let (mut from_server, mut to_server) = tokio::io::split(bridge);
        let replies = async {
            let mut data = [0; 8192];
            loop {
                let n = from_server.read(&mut data).await?;
                if n == 0 {
                    return std::io::Result::Ok(());
                }
                if gate.hold.load(Ordering::Acquire) {
                    gate.waiting.notify_one();
                    gate.replies.acquire().await.unwrap().forget();
                }
                send.write_all(&data[..n]).await?;
            }
        };
        tokio::select! {
            result = tokio::io::copy(&mut receive, &mut to_server) => result.map(|_| ()),
            result = replies => result,
        }
    });
    Ok(SshSession::connect(Config {
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        auth: AuthMethod::WithPassword {
            password: String::new(),
        },
        fingerprint: Some(pin),
        connect_timeout: Duration::from_secs(3),
        auth_timeout: Duration::from_secs(3),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::ZERO,
            max_attempts: 3,
        },
    })
    .await?)
}

#[tokio::test]
async fn resume_requires_a_fresh_reply_and_bounds_a_stalled_transport() -> anyhow::Result<()> {
    timeout(Duration::from_secs(8), async {
        let gate = Arc::new(Gate {
            hold: AtomicBool::new(false),
            waiting: Notify::new(),
            replies: Semaphore::new(0),
        });
        let session = connect(gate.clone()).await?;
        let (timing, mut samples) = watch::channel(None);
        let wake = Arc::new(Notify::new());
        let signal = wake.clone();
        let monitor = tokio::spawn(async move {
            monitor(&session, 600, &timing, signal, Duration::from_secs(1)).await;
        });

        samples.wait_for(Option::is_some).await?;
        gate.hold.store(true, Ordering::Release);
        wake.notify_one();
        samples.wait_for(Option::is_none).await?;
        gate.waiting.notified().await;

        // A second sleep during a request makes that reply stale.
        wake.notify_one();
        samples.changed().await?;
        gate.replies.add_permits(1);
        gate.waiting.notified().await;
        assert!(samples.borrow().is_none());
        gate.replies.add_permits(1);
        samples.wait_for(Option::is_some).await?;

        wake.notify_one();
        gate.waiting.notified().await;
        assert!(samples.borrow().is_none());
        timeout(Duration::from_secs(3), monitor).await??;
        anyhow::Ok(())
    })
    .await?
}

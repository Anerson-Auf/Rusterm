use super::super::{Direction, Progress, Protocol, Request, Status, zmodem};
use crate::{Event, Profile, SessionManager, SessionState, Target};
use anyhow::Result;
use russh::{
    Channel, ChannelId, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use std::sync::Arc;
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::TcpListener,
    time::{Duration, timeout},
};

#[derive(Default)]
struct Peer {
    channel: Option<Channel<Msg>>,
    shell: Option<ChannelId>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        ch: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(ch);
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
        s: &mut Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
    async fn shell_request(&mut self, id: ChannelId, s: &mut Session) -> Result<(), Self::Error> {
        self.channel = None;
        self.shell = Some(id);
        s.channel_success(id)
    }
    async fn data(&mut self, id: ChannelId, _: &[u8], _: &mut Session) -> Result<(), Self::Error> {
        assert_ne!(self.shell, Some(id));
        Ok(())
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        cmd: &[u8],
        s: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_ne!(Some(id), self.shell);
        let upload = cmd.ends_with(b"exec rz -b -p");
        let bad = cmd.starts_with(b"cd './bad'");
        if !upload && !cmd.ends_with(b"exec sz -b './abc.bin'") {
            return s.channel_failure(id);
        }
        let mut wire = BufReader::new(self.channel.take().unwrap().into_stream());
        s.channel_success(id)?;
        let handle = s.handle();
        tokio::spawn(async move {
            let progress = Progress::new(tokio::sync::watch::channel(Status::Starting).0);
            let data = payload();
            if upload {
                let mut out = vec![];
                wire.write_all(b"**\x18B01000000039a32\r\x8a\x11")
                    .await
                    .unwrap();
                zmodem::download(&mut wire, "abc.bin", &mut out, &progress)
                    .await
                    .unwrap();
                assert_eq!(out, data);
            } else {
                wire.write_all(b"**\x18B00000000000000\r\x8a\x11")
                    .await
                    .unwrap();
                zmodem::upload(
                    &mut wire,
                    "abc.bin",
                    &mut data.as_slice(),
                    data.len() as u64,
                    &progress,
                )
                .await
                .unwrap();
            }
            handle
                .exit_status_request(id, u32::from(bad))
                .await
                .unwrap();
            handle.eof(id).await.unwrap();
            handle.close(id).await.unwrap();
        });
        Ok(())
    }
}

fn payload() -> Vec<u8> {
    (0..=255).cycle().take(16387).collect()
}

#[tokio::test]
async fn separate_channels_require_a_successful_exit_and_never_replace_local_data() -> Result<()> {
    timeout(Duration::from_secs(12), exercise()).await?
}

async fn exercise() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let config = Arc::new(server::Config {
            keys: vec![key],
            ..Default::default()
        });
        let _ = server::run_stream(config, socket, Peer::default())
            .await
            .unwrap()
            .await;
    });
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "test".into(),
                key: None,
            },
            secret: "test".into(),
            pin: Some(pin),
        },
        Default::default(),
    );
    loop {
        if let Event::State(state) = events.recv().await? {
            if matches!(state, SessionState::Ready) {
                break;
            }
            assert!(!state.closed());
        }
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("download");
    for (mode, remote, expected) in [
        (Direction::Download, "bad/abc.bin", Status::Failed),
        (Direction::Download, "abc.bin", Status::Finished),
        (Direction::Download, "abc.bin", Status::Failed),
        (Direction::Upload, "abc.bin", Status::Finished),
    ] {
        let request = Request::new(Protocol::Zmodem, mode, path.clone(), remote).unwrap();
        let mut job = tab.transfer_file(request).unwrap();
        let state = *job
            .status
            .wait_for(|s| !matches!(s, Status::Running { .. } | Status::Starting))
            .await?;
        assert_eq!(state, expected, "{remote}");
        if remote.starts_with("bad/") {
            assert!(!path.exists());
        } else {
            assert_eq!(std::fs::read(&path)?, payload());
        }
    }
    assert_eq!(tab.input_stats().batches, 0);
    tab.disconnect();
    Ok(())
}

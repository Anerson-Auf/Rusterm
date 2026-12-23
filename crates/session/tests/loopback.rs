use russh::{
    Channel, ChannelId, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode,
};
use rusterm_sftp_engine::Files;
use rusterm_ssh_engine::{AuthMethod, Config, Disconnect, KeepAliveConfig, SshError, SshSession};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{net::TcpListener, time::timeout};

#[path = "loopback/batch.rs"]
mod batch;
#[path = "loopback/folders.rs"]
mod folders;
#[path = "loopback/relay.rs"]
mod relay;
use std::sync::Mutex;

#[derive(Default)]
struct Server(
    HashMap<ChannelId, Option<Channel<Msg>>>,
    Arc<Mutex<folders::Disk>>,
);

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        if password == "invalid" {
            return Ok(server::Auth::reject());
        }
        assert_eq!((user, password), ("test", "test"));
        Ok(server::Auth::Accept)
    }
    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        assert_eq!(user, key.public_key.fingerprint(HashAlg::Sha256).to_string());
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.insert(channel.id(), Some(channel));
        reply.accept().await;
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(term, "xterm-256color");
        assert!(matches!((cols, rows), (80, 24) | (100, 30)));
        session.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Echo uses Handler::data. Keeping the duplicate reader would stall
        // russh once its bounded channel fills.
        self.0.insert(id, None);
        session.channel_success(id)
    }
    async fn window_change_request(
        &mut self,
        id: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(id, format!("{cols}x{rows}").into_bytes())
    }
    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(name, "sftp");
        session.channel_success(id)?;
        russh_sftp::server::run(
            self.0.remove(&id).flatten().unwrap().into_stream(),
            Directory {
                disk: self.1.clone(),
                ..Default::default()
            },
        )
        .await;
        Ok(())
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match command {
            b"tmux new-session -A -s service-1" => {
                self.0.insert(id, None);
                session.channel_success(id)?;
                return session.data(id, b"attached".to_vec());
            }
            b"tmux new-session -A -s denied" | b"reject" => {
                return session.channel_failure(id);
            }
            _ => {}
        }
        session.channel_success(id)?;
        if command != b"missing-status" {
            session.exit_status_request(id, if command == b"check" { 0 } else { 1 })?;
        }
        session.eof(id)?;
        session.close(id)
    }
    async fn data(
        &mut self,
        id: ChannelId,
        bytes: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if bytes == b"drop" {
            return session.disconnect(Disconnect::ByApplication, "test", "en");
        }
        if let Some(None) = self.0.get(&id) {
            if bytes == b"large-reply" {
                let mut reply = vec![0x5a; 63 * 1024];
                reply.extend_from_slice(b"tail");
                return session.data(id, reply);
            }
            session.data(id, bytes.to_vec())?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Directory {
    listed: bool,
    remaining: std::vec::IntoIter<File>,
    disk: Arc<Mutex<folders::Disk>>,
}

impl Directory {
    fn attrs(&self, id: u32, name: &[u8]) -> Result<Attrs, StatusCode> {
        Ok(Attrs {
            id,
            attrs: self.disk.lock().unwrap().attrs(name)?,
        })
    }
}
fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Directory {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy(if path == "." { "/".into() } else { path })],
        })
    }
    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        if path.as_bytes() == b"/inbox" {
            return Err(StatusCode::PermissionDenied);
        }
        self.disk.lock().unwrap().opens += 1;
        self.remaining = Default::default();
        self.listed = false;
        Ok(Handle {
            id,
            handle: path.into_bytes().into(),
        })
    }
    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        if handle.as_bytes() != b"/" {
            if !self.listed {
                self.listed = true;
                let reply = self.disk.lock().unwrap().listing(id, handle.as_bytes())?;
                self.remaining = reply.files.into_iter();
            }
            if self.remaining.len() == 0 {
                return Err(StatusCode::Eof);
            }
            return Ok(Name {
                id,
                files: self.remaining.by_ref().take(256).collect(),
            });
        }
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        let mut home = File::dummy("home");
        home.attrs.permissions = Some(0o040755);
        Ok(Name {
            id,
            files: vec![home, File::dummy("../escape")],
        })
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }
    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        if path == "/" || path == "/inbox" {
            let mut attrs = FileAttributes::empty();
            attrs.set_dir(true);
            return Ok(Attrs { id, attrs });
        }
        self.attrs(id, path.as_bytes())
    }
    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        if !self.disk.lock().unwrap().dirs.insert(path.into_bytes()) {
            return Err(StatusCode::Failure);
        }
        Ok(ok(id))
    }
    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.attrs(id, path.as_bytes())
    }
    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        self.attrs(id, handle.as_bytes())
    }
    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        if flags.contains(OpenFlags::CREATE) {
            assert!(flags.contains(OpenFlags::EXCLUDE));
            assert!(path.to_str().unwrap().ends_with(".part"));
            self.disk
                .lock()
                .unwrap()
                .files
                .insert(path.as_bytes().to_vec(), Vec::new());
        }
        Ok(Handle {
            id,
            handle: path.into_bytes().into(),
        })
    }
    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut disk = self.disk.lock().unwrap();
        let file = disk
            .files
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        assert_eq!(file.len(), offset as usize);
        file.extend(data);
        if let Some(socket) = disk.cut.take() {
            socket.shutdown(std::net::Shutdown::Both).unwrap();
        }
        Ok(ok(id))
    }
    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let disk = self.disk.lock().unwrap();
        let file = disk
            .files
            .get(handle.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= file.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: file[start..file.len().min(start + len as usize)].to_vec(),
        })
    }
    async fn rename(
        &mut self,
        id: u32,
        old: SftpString,
        new: SftpString,
    ) -> Result<Status, StatusCode> {
        let mut disk = self.disk.lock().unwrap();
        let file = disk
            .files
            .remove(old.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        assert!(disk.files.insert(new.into_bytes(), file).is_none());
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        self.disk
            .lock()
            .unwrap()
            .files
            .remove(path.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }
}

#[tokio::test]
async fn verifies_host_and_multiplexes_shell_and_files() -> anyhow::Result<()> {
    timeout(Duration::from_secs(12), exercise_connection()).await?
}

async fn loopback_server() -> anyhow::Result<(u16, String, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, socket, Server::default()).await {
                    let _ = session.await;
                }
            });
        }
    });
    Ok((port, fingerprint, server))
}

#[tokio::test]
async fn idle_ssh_traffic_follows_the_selected_keepalive() -> anyhow::Result<()> {
    timeout(Duration::from_secs(15), async {
        tokio::try_join!(check_idle_traffic(0), check_idle_traffic(1))?;
        anyhow::Ok(())
    })
    .await?
}

async fn check_idle_traffic(interval: u16) -> anyhow::Result<()> {
    use rusterm_session::{Event, SessionManager, SessionState, Target};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
        time::sleep,
    };

    let (port, pin, server) = loopback_server().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let local = listener.local_addr()?.port();
    let count = Arc::new(AtomicUsize::new(0));
    let bytes = count.clone();
    let relay = tokio::spawn(async move {
        let (mut client, _) = listener.accept().await?;
        let mut ssh = TcpStream::connect(("127.0.0.1", port)).await?;
        let (mut from_client, mut to_client) = client.split();
        let (mut from_server, mut to_server) = ssh.split();
        let upstream = async {
            let mut buf = [0; 8192];
            loop {
                let n = from_client.read(&mut buf).await?;
                if n == 0 {
                    return std::io::Result::Ok(());
                }
                bytes.fetch_add(n, Ordering::Relaxed);
                sleep(Duration::from_millis(30)).await;
                to_server.write_all(&buf[..n]).await?;
            }
        };
        tokio::try_join!(upstream, tokio::io::copy(&mut from_server, &mut to_client))?;
        std::io::Result::Ok(())
    });
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start_with_keepalive(
        Target::Ssh {
            profile: profile(local),
            secret: "test".into(),
            pin: Some(pin),
        },
        Default::default(),
        interval,
    );
    loop {
        match events.recv().await? {
            Event::State(SessionState::Ready) => break,
            Event::State(state) if !state.closed() => {}
            _ => anyhow::bail!("session did not become ready"),
        }
    }
    sleep(Duration::from_millis(100)).await;
    if interval > 0 {
        let mut latency = tab.watch_latency();
        let measured = latency.wait_for(Option::is_some).await?.unwrap();
        assert!(
            measured >= Duration::from_millis(30),
            "measured {measured:?}"
        );
    }
    let before = count.load(Ordering::Relaxed);
    sleep(Duration::from_millis(1600)).await;
    assert_eq!(count.load(Ordering::Relaxed) > before, interval > 0);
    assert_eq!(tab.latency().is_some(), interval > 0);
    tab.write(b"ok".to_vec()).unwrap();
    assert!(matches!(events.recv().await?, Event::Output(bytes) if bytes.as_ref() == b"ok"));
    manager.shutdown().await;
    assert!(tab.latency().is_none());
    relay.abort();
    server.abort();
    Ok(())
}

async fn expect_shell(events: &rusterm_session::SessionEvents) -> anyhow::Result<()> {
    use rusterm_session::{Event, SessionState};
    for expected in [
        SessionState::Connecting,
        SessionState::Authenticating,
        SessionState::OpeningShell,
        SessionState::Ready,
    ] {
        let Event::State(state) = events.recv().await? else {
            anyhow::bail!("Expected {expected:?}")
        };
        assert_eq!(
            std::mem::discriminant(&state),
            std::mem::discriminant(&expected),
            "Expected {expected:?}, got {state:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn encrypted_file_key_survives_first_host_confirmation() -> anyhow::Result<()> {
    use rusterm_session::{Event, LoginKey, SessionManager, Target};

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("id_ed25519");
    let passphrase = uuid::Uuid::new_v4().to_string();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let user = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let encrypted = key.encrypt(&mut rand::rng(), &passphrase)?;
    let (port, pin, server) = loopback_server().await?;
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let mut profile = profile(port);
    profile.user = user;
    profile.key = Some(LoginKey::File(path.clone()));
    let (tab, events) = manager.start(
        Target::Ssh {
            profile,
            secret: passphrase,
            pin: None,
        },
        rusterm_terminal::Size::default(),
    );
    timeout(Duration::from_secs(30), async {
        let Event::Verify(actual, accept) = events.recv().await? else {
            anyhow::bail!("Expected host verification before loading the private key")
        };
        assert_eq!(actual, pin);
        encrypted.write_openssh_file(&path, russh::keys::ssh_key::LineEnding::LF)?;
        accept.send(()).unwrap();
        expect_shell(&events).await
    })
    .await??;
    drop(tab);
    manager.shutdown().await;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn password_lookup_waits_for_the_pinned_host() -> anyhow::Result<()> {
    use rusterm_session::{
        Event, Failure, Profiles, ServerChange, SessionManager, SessionState, Target,
        credentials::{CredentialData, CredentialId, CredentialStore},
    };
    use std::{
        io,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[derive(Default)]
    struct Vault {
        reads: AtomicUsize,
        blob: Mutex<Option<CredentialData>>,
    }

    impl CredentialStore for Vault {
        fn get(&self, _: CredentialId) -> io::Result<Option<CredentialData>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            Ok(self.blob.lock().unwrap().clone())
        }
        fn save(&self, _: CredentialId, blob: &[u8]) -> io::Result<()> {
            *self.blob.lock().unwrap() = Some(blob.to_vec().into());
            Ok(())
        }
        fn remove(&self, _: CredentialId) -> io::Result<()> {
            self.blob.lock().unwrap().take();
            Ok(())
        }
    }

    let (port, pin, server) = loopback_server().await?;
    let login = profile(port);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("id_ed25519");
    let user = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    user.write_openssh_file(&path, russh::keys::ssh_key::LineEnding::LF)?;
    let mut identity = login.clone();
    identity.user = user.public_key().fingerprint(HashAlg::Sha256).to_string();
    identity.key = Some(rusterm_session::LoginKey::File(path.clone()));
    let vault = Arc::new(Vault::default());
    let mut writer = Profiles::open_with_store(dir.path(), Some(vault.clone()))?
        .writer
        .unwrap();
    writer.trust(&identity, &pin)?;
    let (profiles, _) = writer.edit(ServerChange::Save(
        None,
        rusterm_session::Server {
            name: "Key".into(),
            folder: String::new(),
            tags: vec![],
            color: None,
            favorite: false,
            options: Default::default(),
            profile: identity.clone(),
        },
    ))?;
    let pending = profiles.save_on_login(1, &identity, "")?;
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(pending.key_target().unwrap(), Default::default());
    timeout(Duration::from_secs(10), async {
        loop {
            match events.recv().await? {
                Event::State(SessionState::Ready) => break anyhow::Ok(()),
                Event::State(state) if !state.closed() => (),
                _ => anyhow::bail!("key login failed"),
            }
        }
    })
    .await??;
    drop(tab);
    manager.shutdown().await;
    assert!(vault.blob.lock().unwrap().is_none());
    std::fs::remove_file(path)?;
    let saved = writer.remember_login(&identity, &pin, Some(pending))?;
    let stored_key = Target::Saved(saved.saved_login(1, &identity).unwrap());
    let mut attempts = vec![(stored_key, vault, None, 1)];
    let imported = Arc::new(Vault::default());
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("bookmarks.json");
    let json = serde_json::json!({"bookmarks":[{"host":"127.0.0.1","port":port,"username":"test","password":"test"}]});
    std::fs::write(&file, json.to_string())?;
    let mut profiles = Profiles::open_with_store(folder.path(), Some(imported.clone()))?;
    let mut db = profiles.writer.take().unwrap();
    let review = rusterm_session::server_file::preview_file(&file, &profiles, "")?;
    let (profiles, _) = db.edit(review.select_with_passwords(&[true]))?;
    timeout(Duration::from_secs(12), async {
        let manager = SessionManager::new(tokio::runtime::Handle::current());
        let target = Target::Saved(profiles.saved_login(1, &login).unwrap());
        let (tab, events) = manager.start(target, Default::default());
        let Event::Verify(actual, approve) = events.recv().await? else {
            anyhow::bail!("expected host verification")
        };
        assert_eq!(imported.reads.load(Ordering::Relaxed), 0);
        assert_eq!(actual, pin);
        db.trust(&login, &actual)?;
        approve.send(()).unwrap();
        loop {
            match events.recv().await? {
                Event::State(SessionState::Ready) => break,
                Event::State(s) if !s.closed() => (),
                _ => anyhow::bail!("imported login failed"),
            }
        }
        drop(tab);
        manager.shutdown().await;
        anyhow::Ok(())
    })
    .await??;
    for manual in [true, false] {
        for (fingerprint, expected, reads) in [
            ("different", Some(Failure::HostKeyChanged), 0),
            (pin.as_str(), Some(Failure::SavedPassword), 1),
            (pin.as_str(), None, 1),
        ] {
            let vault = Arc::new(Vault::default());
            let dir = tempfile::tempdir()?;
            let mut writer = Profiles::open_with_store(dir.path(), Some(vault.clone()))?
                .writer
                .unwrap();
            writer.trust(&login, fingerprint)?;
            let (profiles, _) = writer.edit(ServerChange::Save(
                None,
                rusterm_session::Server {
                    name: "Loopback".into(),
                    folder: String::new(),
                    tags: Vec::new(),
                    color: None,
                    favorite: false,
                    options: Default::default(),
                    profile: login.clone(),
                },
            ))?;
            let pending = if manual {
                profiles.remember_account(&login, "test")?
            } else {
                profiles.save_on_login(1, &login, "test")?
            };
            let profiles = writer.remember_login(&login, fingerprint, Some(pending))?;
            if expected == Some(Failure::SavedPassword) {
                vault.blob.lock().unwrap().take();
            }
            let target = Target::Saved(if manual {
                profiles.account_login(&login).unwrap()
            } else {
                profiles.saved_login(1, &login).unwrap()
            });
            attempts.push((target, vault, expected, reads));
        }
    }

    timeout(Duration::from_secs(12), async {
        let manager = SessionManager::new(tokio::runtime::Handle::current());
        for (target, vault, expected, reads) in attempts {
            assert_eq!(vault.reads.load(Ordering::Relaxed), 0);
            let (tab, events) = manager.start(target, Default::default());
            let failure = loop {
                match events.recv().await? {
                    Event::State(SessionState::Ready) => break None,
                    Event::State(SessionState::Failed(e)) => break Some(e.kind),
                    Event::State(s) if !s.closed() => (),
                    _ => anyhow::bail!("unexpected login event"),
                }
            };
            assert_eq!(failure, expected);
            assert_eq!(vault.reads.load(Ordering::Relaxed), reads);
            if failure.is_none() {
                tab.write(b"echo".to_vec()).unwrap();
                assert!(
                    matches!(events.recv().await?,Event::Output(data) if data.as_ref()==b"echo")
                );
            }
            drop(tab);
        }
        manager.shutdown().await;
        server.abort();
        anyhow::Ok(())
    })
    .await?
}

async fn exercise_connection() -> anyhow::Result<()> {
    let (port, fingerprint, server) = loopback_server().await?;
    let loads = std::cell::Cell::new(0);
    let config = |fingerprint| Config {
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        auth: || {
            loads.set(loads.get() + 1);
            AuthMethod::WithPassword {
                password: "test".into(),
            }
        },
        fingerprint,
        connect_timeout: Duration::from_secs(3),
        auth_timeout: Duration::from_secs(3),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(10),
            max_attempts: 3,
        },
    };
    assert!(
        matches!(SshSession::connect(config(None)).await, Err(SshError::UnknownHost(key)) if key==fingerprint)
    );
    assert!(matches!(
        SshSession::connect(config(Some("other".into()))).await,
        Err(SshError::HostKeyChanged { .. })
    ));
    assert_eq!(loads.get(), 0);
    let ssh = SshSession::connect(config(Some(fingerprint.clone()))).await?;
    assert_eq!(loads.get(), 1);
    let mut shell = ssh.open_shell(80, 24).await?;
    shell.input.resize(120, 40).await?;
    assert_eq!(shell.output.read().await.unwrap().as_ref(), b"120x40");
    let files = Files::connect(&ssh).await?;
    let listing = files.list(".").await?;
    assert_eq!(listing.entries[0].name, "home");
    assert_eq!(listing.skipped, 1);
    exercise_transfers(&files).await?;
    // The loopback peer splits a single write at the advertised channel limit.
    shell.input.write(b"large-reply".to_vec()).await?;
    let first = shell.output.recv().await?.unwrap();
    assert_eq!(first.len(), 63 * 1024);
    assert!(first.iter().all(|&b| b == 0x5a));
    assert_eq!(shell.output.recv().await?.unwrap().as_ref(), b"tail");
    shell.input.write(vec![0, 255, 1]).await?;
    assert_eq!(shell.output.read().await.unwrap().as_ref(), &[0, 255, 1]);
    shell.input.close().await?;
    ssh.disconnect(Disconnect::ByApplication, "test").await?;
    exercise_tab(port, &fingerprint).await?;
    exercise_cancel(port).await?;
    exercise_equipment(port, &fingerprint).await?;
    server.abort();
    Ok(())
}

fn device_job(index: usize, port: u16, pin: &str) -> rusterm_session::equipment::Check {
    use rusterm_session::{Profiles, equipment::Check};
    let device = profile(port);
    let known: Profiles = serde_json::from_value(serde_json::json!({
        "recent": [device], "known": {(device.endpoint()): pin},
        "accounts": [[device.endpoint(), device.user]]
    }))
    .unwrap();
    Check::new(index, device, &known).unwrap()
}

#[tokio::test]
async fn stopping_during_backoff_finishes_without_another_attempt() -> anyhow::Result<()> {
    use rusterm_session::equipment::{self, Status::*};
    use tokio_util::sync::CancellationToken;

    timeout(Duration::from_secs(5), async {
        let offline = TcpListener::bind("127.0.0.1:0").await?;
        let job = device_job(0, offline.local_addr()?.port(), "unused");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let stop = CancellationToken::new();
        let task = tokio::spawn(equipment::run(
            vec![job],
            "test".into(),
            vec!["check".into()],
            tx,
            stop.clone(),
        ));
        drop(offline.accept().await?);
        assert_eq!(rx.recv().await, Some((0, Connecting)));
        assert_eq!(rx.recv().await, Some((0, Offline)));
        stop.cancel();
        task.await?;
        assert_eq!(rx.recv().await, None);
        anyhow::Ok(())
    })
    .await?
}

#[tokio::test]
#[ignore = "uses the full 30-second equipment retry interval"]
async fn only_offline_devices_return_in_the_next_round() -> anyhow::Result<()> {
    use rusterm_session::equipment::{self, Status::*};
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    timeout(Duration::from_secs(50), async {
        let recovering = TcpListener::bind("127.0.0.1:0").await?;
        let online = TcpListener::bind("127.0.0.1:0").await?;
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
        let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = Arc::new(server::Config {
            keys: vec![key],
            ..Default::default()
        });
        let jobs = vec![
            device_job(0, recovering.local_addr()?.port(), &pin),
            device_job(1, online.local_addr()?.port(), &pin),
        ];
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let task = tokio::spawn(equipment::run(
            jobs,
            "test".into(),
            vec!["check".into()],
            tx,
            CancellationToken::new(),
        ));

        // Drop the first socket before SSH negotiation, keeping the same port for recovery.
        let first = recovering.accept().await?;
        let mut since = Instant::now();
        drop(first);
        for (listener, delay) in [(&online, 2), (&recovering, 30)] {
            let (socket, _) = listener.accept().await?;
            assert!(since.elapsed() >= Duration::from_secs(delay));
            since = Instant::now();
            let session = server::run_stream(config.clone(), socket, Server::default()).await?;
            tokio::spawn(session);
        }
        task.await?;
        let mut actual = Vec::new();
        while let Some(event) = rx.recv().await {
            actual.push(event);
        }
        assert_eq!(
            actual,
            [
                (0, Connecting),
                (0, Offline),
                (1, Connecting),
                (1, Executing(1)),
                (1, Checked),
                (0, Connecting),
                (0, Executing(1)),
                (0, Checked),
            ]
        );
        anyhow::Ok(())
    })
    .await?
}

async fn exercise_transfers(files: &Files) -> anyhow::Result<()> {
    use tokio_util::sync::CancellationToken;
    let source = tempfile::tempdir()?;
    let destination = tempfile::tempdir()?;
    let filename = "payload.bin";
    let path = source.path().join(filename);
    let output = destination.path().join(filename);
    let data: Vec<u8> = (0..180000).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &data)?;
    let cancel = CancellationToken::new();
    let path = rusterm_sftp_engine::UploadSource::inspect(path)?;
    files
        .upload("/", &path, &cancel, Default::default(), |_, _| {})
        .await?;
    assert!(
        files
            .upload("/", &path, &cancel, Default::default(), |_, _| {})
            .await
            .is_err()
    );
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(
        files
            .download(
                "/",
                filename,
                destination.path(),
                &cancelled,
                Default::default(),
                |_, _| {}
            )
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_dir(destination.path())?.count(), 0);
    files
        .download(
            "/",
            filename,
            destination.path(),
            &cancel,
            Default::default(),
            |_, _| {},
        )
        .await?;
    assert_eq!(std::fs::read(&output)?, data);
    assert!(
        files
            .download(
                "/",
                filename,
                destination.path(),
                &cancel,
                Default::default(),
                |_, _| {}
            )
            .await
            .is_err()
    );
    use rusterm_sftp_engine::{Conflict, CopyOutcome};
    let other = source.path().join("another");
    std::fs::create_dir(&other)?;
    let alternate = other.join(filename);
    std::fs::write(&alternate, b"second version")?;
    let new = rusterm_sftp_engine::UploadSource::inspect(alternate)?;
    assert_eq!(
        files
            .upload("/", &new, &cancel, Conflict::Skip, |_, _| {})
            .await?,
        CopyOutcome::Skipped
    );
    for index in 1..=2 {
        let expected = format!("payload ({index}).bin");
        assert_eq!(
            files
                .upload("/", &new, &cancel, Conflict::KeepBoth, |_, _| {})
                .await?,
            CopyOutcome::Renamed(expected.clone())
        );
        files
            .download(
                "/",
                &expected,
                destination.path(),
                &cancel,
                Conflict::Stop,
                |_, _| {},
            )
            .await?;
        assert_eq!(
            std::fs::read(destination.path().join(&expected))?,
            b"second version"
        );
    }
    assert_eq!(
        files
            .download(
                "/",
                filename,
                destination.path(),
                &cancel,
                Conflict::Skip,
                |_, _| {}
            )
            .await?,
        CopyOutcome::Skipped
    );
    assert_eq!(
        files
            .download(
                "/",
                filename,
                destination.path(),
                &cancel,
                Conflict::KeepBoth,
                |_, _| {}
            )
            .await?,
        CopyOutcome::Renamed("payload (3).bin".into())
    );
    assert_eq!(
        std::fs::read(destination.path().join("payload (3).bin"))?,
        data
    );
    assert_eq!(std::fs::read(&output)?, data);
    Ok(())
}

#[tokio::test]
async fn tmux_exec_reconnect_and_refusal_do_not_fall_back_to_shell() -> anyhow::Result<()> {
    use rusterm_session::{
        DisconnectReason, Event, Failure, SessionManager, SessionState, Target, TmuxSession,
    };
    timeout(Duration::from_secs(15), async {
        let (port, pin, server) = loopback_server().await?;
        let manager = SessionManager::new(tokio::runtime::Handle::current());
        let start = |name: &str| {
            manager.start_routed(
                Target::Ssh {
                    profile: profile(port),
                    secret: "test".into(),
                    pin: Some(pin.clone()),
                },
                Default::default(),
                0,
                None,
                rusterm_session::RemoteProgram::Shell(Some(TmuxSession::new(name).unwrap())),
            )
        };
        for _ in 0..2 {
            let (session, events) = start("service-1");
            loop {
                match events.recv().await? {
                    Event::State(SessionState::Ready) => break,
                    Event::State(s) if !s.closed() => {}
                    _ => anyhow::bail!("tmux PTY unavailable"),
                }
            }
            assert!(
                matches!(events.recv().await?,Event::Output(data) if data.as_ref()==b"attached")
            );
            assert_eq!(session.input_stats().peak_bytes, 0);
            session.write(b"ping".to_vec()).unwrap();
            assert!(matches!(events.recv().await?,Event::Output(data) if data.as_ref()==b"ping"));
            session.disconnect();
            while !matches!(events.recv().await?, Event::State(s) if s.closed()) {}
        }
        for name in ["denied", "missing"] {
            let (_session, events) = start(name);
            loop {
                match events.recv().await? {
                    Event::State(SessionState::Ready) if name == "denied" => {
                        anyhow::bail!("unexpected shell")
                    }
                    Event::State(SessionState::Failed(e))
                        if name == "denied" && e.kind == Failure::Tmux =>
                    {
                        break;
                    }
                    Event::State(SessionState::Disconnected(DisconnectReason::TmuxFailed))
                        if name == "missing" =>
                    {
                        break;
                    }
                    Event::State(s) if !s.closed() => {}
                    _ => anyhow::bail!("unexpected tmux state"),
                }
            }
        }
        manager.shutdown().await;
        server.abort();
        anyhow::Ok(())
    })
    .await?
}

async fn exercise_tab(port: u16, fingerprint: &str) -> anyhow::Result<()> {
    use rusterm_session::{
        DisconnectReason, Event, FileAction, Job, Profile, SessionManager, SessionState, Target,
    };
    use rusterm_terminal::Size;
    use tokio_util::sync::CancellationToken;
    let profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "test".into(),
        key: None,
    };
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile,
            secret: "test".into(),
            pin: None,
        },
        Size::default(),
    );
    let Event::Verify(key, answer) = events.recv().await? else {
        anyhow::bail!("Missing host verification")
    };
    assert_eq!(key, fingerprint);
    answer.send(()).unwrap();
    expect_shell(&events).await?;
    tab.write(b"test".to_vec()).unwrap();
    tab.files
        .send(Job {
            waiting: None,
            conflict: Default::default(),
            pause: None,
            directory: ".".into(),
            action: FileAction::List,
            cancel: CancellationToken::new(),
        })
        .await
        .unwrap();
    let mut echoed = false;
    let mut listed = false;
    let mut preview = false;
    for _ in 0..3 {
        match events.recv().await? {
            Event::Output(data) => echoed = data.as_ref() == b"test",
            Event::FilePage(page) => {
                assert!(!listed);
                preview = page.entries.len() == 1 && page.entries[0].name == "home";
            }
            Event::Files(list) => listed = list.entries.len() == 1 && list.skipped == 1,
            _ => anyhow::bail!("Unexpected event"),
        }
    }
    assert!(preview && listed && echoed);
    assert_eq!(
        tab.folders("/".into()).await,
        Some(vec!["home".to_string()])
    );
    assert!(events.try_recv().is_err());
    drop(tab);
    assert!(matches!(
        events.recv().await?,
        Event::State(SessionState::Disconnecting)
    ));
    assert!(matches!(
        events.recv().await?,
        Event::State(SessionState::Disconnected(DisconnectReason::User))
    ));
    manager.shutdown().await;
    assert_eq!(manager.active(), 0);
    Ok(())
}

fn profile(port: u16) -> rusterm_session::Profile {
    rusterm_session::Profile {
        host: "127.0.0.1".into(),
        port,
        user: "test".into(),
        key: None,
    }
}

async fn exercise_cancel(port: u16) -> anyhow::Result<()> {
    use rusterm_session::{DisconnectReason, Event, SessionManager, SessionState, Target};
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (waiting, events) = manager.start(
        Target::Ssh {
            profile: profile(port),
            secret: "test".into(),
            pin: None,
        },
        Default::default(),
    );
    let Event::Verify(_, answer) = events.recv().await? else {
        anyhow::bail!("missing trust prompt")
    };
    waiting.write(vec![1; 2 * 1024 * 1024]).unwrap();
    let pending = waiting.input_stats().pending_bytes;
    assert_eq!(pending, 2 * 1024 * 1024);
    waiting.disconnect();
    let stats = waiting.input_stats();
    assert_eq!(stats.pending_bytes, 0);
    assert_eq!(stats.discarded_bytes, pending);
    assert_eq!(stats.batches, 0);
    assert_eq!(stats.wait_p95_us, None);
    assert!(matches!(
        events.recv().await?,
        Event::State(SessionState::Disconnected(DisconnectReason::User))
    ));
    assert!(answer.send(()).is_err());
    assert_eq!(waiting.input_stats(), stats);
    manager.shutdown().await;
    assert_eq!(manager.active(), 0);
    Ok(())
}

#[tokio::test]
async fn reconnect_keeps_thirty_sessions_isolated() -> anyhow::Result<()> {
    timeout(Duration::from_secs(45), exercise_reconnect(0)).await?
}

#[tokio::test]
#[ignore = "measures 256 input batches on each of 30 SSH sessions"]
async fn measure_input_wait_under_load() -> anyhow::Result<()> {
    timeout(Duration::from_secs(120), exercise_reconnect(256)).await?
}

async fn exercise_reconnect(extra_batches: usize) -> anyhow::Result<()> {
    use rusterm_session::{
        DisconnectReason, Event, InputError, SessionManager, SessionState, Target,
    };
    const COUNT: usize = 30;
    const LOST: usize = 14;
    let servers = [
        loopback_server().await?,
        loopback_server().await?,
        loopback_server().await?,
    ];
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let start = |i: usize| {
        let (port, pin, _) = &servers[i % servers.len()];
        manager.start(
            Target::Ssh {
                profile: profile(*port),
                secret: "test".into(),
                pin: Some(pin.clone()),
            },
            Default::default(),
        )
    };
    let mut ids = std::collections::HashSet::new();
    let mut tabs: Vec<_> = (0..COUNT).map(start).collect();
    for round in 0..=1 {
        for (i, (tab, events)) in tabs.iter().enumerate() {
            if round == 0 || i == LOST {
                assert!(ids.insert(tab.id), "reused session ID in tab {i}");
                loop {
                    match events.recv().await? {
                        Event::State(SessionState::Ready) => break,
                        Event::State(state) if !state.closed() => {}
                        Event::State(state) => anyhow::bail!("tab {i}: {state:?}"),
                        _ => anyhow::bail!("unexpected event before tab {i} was ready"),
                    }
                }
            }
        }
        assert_eq!(manager.active(), COUNT);
        for (i, (tab, _)) in tabs.iter().enumerate() {
            tab.write(vec![round * COUNT as u8 + i as u8]).unwrap();
        }
        for (i, (_, events)) in tabs.iter().enumerate() {
            let Event::Output(bytes) = events.recv().await? else {
                anyhow::bail!("missing echo on tab {i}");
            };
            assert_eq!(bytes.as_ref(), [round * COUNT as u8 + i as u8], "tab {i}");
        }
        if round == 0 {
            if extra_batches > 0 {
                measure_input(&tabs, extra_batches).await?;
            }
            let (lost, events) = &tabs[LOST];
            lost.write(b"drop".to_vec()).unwrap();
            assert!(matches!(
                events.recv().await?,
                Event::State(SessionState::Disconnecting)
            ));
            assert!(matches!(
                events.recv().await?,
                Event::State(SessionState::Disconnected(DisconnectReason::TransportLost))
            ));
            assert_eq!(lost.write(b"stale".to_vec()), Err(InputError::Closed));
            tabs[LOST] = start(LOST);
        }
    }
    manager.shutdown().await;
    assert_eq!(manager.active(), 0);
    for (_, _, server) in servers {
        server.abort();
    }
    Ok(())
}

async fn measure_input(
    tabs: &[(rusterm_session::Session, rusterm_session::SessionEvents)],
    batches: usize,
) -> anyhow::Result<()> {
    for round in 0..batches {
        let marker = |i: usize| [(round + i) as u8];
        for (i, (tab, _)) in tabs.iter().enumerate() {
            tab.write(marker(i).to_vec()).unwrap();
        }
        for (i, (_, events)) in tabs.iter().enumerate() {
            let rusterm_session::Event::Output(bytes) = events.recv().await? else {
                anyhow::bail!("missing echo on tab {i} in round {round}");
            };
            assert_eq!(bytes.as_ref(), marker(i), "tab {i} in round {round}");
        }
    }
    let mut waits = Vec::new();
    for (tab, _) in tabs {
        let stats = tab.input_stats();
        assert_eq!(stats.batches, batches as u64 + 1);
        assert_eq!(stats.pending_bytes, 0);
        assert_eq!(stats.discarded_bytes, 0);
        waits.push(stats.wait_p95_us.unwrap());
    }
    waits.sort_unstable();
    eprintln!(
        "Input wait p95 per session in us, min {}, max {}",
        waits[0],
        waits.last().unwrap()
    );
    Ok(())
}

#[tokio::test]
async fn device_report_survives_reopen_without_replaying_an_unconfirmed_command()
-> anyhow::Result<()> {
    use rusterm_session::{
        Profiles,
        equipment::{
            self, Check, Device, Status,
            history::{Row, Snapshot},
        },
    };
    use tokio_util::sync::CancellationToken;
    let (port, pin, server) = loopback_server().await?;
    let profile = profile(port);
    let profiles = serde_json::from_value::<Profiles>(serde_json::json!({
        "recent":[profile],"known":{(profile.endpoint()):pin},
        "accounts":[[profile.endpoint(),profile.user]]
    }))?;
    let dir = tempfile::tempdir()?;
    let open = || -> anyhow::Result<_> {
        Ok(Profiles::open_with_store(dir.path(), None)?
            .writer
            .unwrap()
            .device_history()
            .unwrap())
    };
    let jobs = || vec![Check::new(0, profile.clone(), &profiles).unwrap()];
    let device = Device {
        ip: profile.host.parse()?,
        name: "Router".into(),
    };
    let snapshot = Snapshot {
        revision: None,
        rows: vec![Row {
            device,
            status: Status::Pending,
            updated: None,
        }],
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let id = equipment::run_recorded(
        jobs(),
        "test".into(),
        vec!["check".into(), "missing-status".into()],
        tx,
        CancellationToken::new(),
        open()?,
        snapshot,
    )
    .await?;
    let mut states = Vec::new();
    while let Some((_, s)) = rx.recv().await {
        states.push(s)
    }
    assert_eq!(
        states,
        [
            Status::Connecting,
            Status::Executing(1),
            Status::Executing(2),
            Status::Uncertain(2)
        ]
    );
    let restored = open()?.last()?.unwrap();
    assert_eq!(restored.rows[0].status, Status::Uncertain(2));
    assert_eq!(restored.revision.as_ref(), Some(&id));
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    assert!(
        equipment::run_recorded(
            jobs(),
            "test".into(),
            vec!["check".into()],
            tx,
            CancellationToken::new(),
            open()?,
            restored
        )
        .await
        .is_err()
    );
    assert_eq!(rx.recv().await, None);
    assert!(
        !std::fs::read(dir.path().join("devices.sqlite3"))?
            .windows(b"missing-status".len())
            .any(|s| s == b"missing-status")
    );
    server.abort();
    Ok(())
}

async fn exercise_equipment(port: u16, pin: &str) -> anyhow::Result<()> {
    use rusterm_session::{
        Profiles,
        equipment::{self, Check, Status::*},
    };
    use tokio_util::sync::CancellationToken;
    let profile = profile(port);
    let profiles = |key: &str| {
        serde_json::from_value::<Profiles>(serde_json::json!({
            "recent":[profile],"known":{(profile.endpoint()):key},
            "accounts": [[profile.endpoint(), profile.user]]
        }))
        .unwrap()
    };
    assert!(Check::new(0, profile.clone(), &Profiles::default()).is_none());
    let mut other = profile.clone();
    other.user = "other".into();
    assert!(Check::new(0, other, &profiles(pin)).is_none());
    for (key, password, cmd, expected) in [
        (
            pin,
            "test",
            "check",
            vec![Connecting, Executing(1), Executing(2), Checked],
        ),
        (
            pin,
            "test",
            "fail",
            vec![Connecting, Executing(1), CommandFailed(1, 1)],
        ),
        (
            pin,
            "test",
            "reject",
            vec![Connecting, Executing(1), ExecRejected(1)],
        ),
        (
            pin,
            "test",
            "missing-status",
            vec![Connecting, Executing(1), Uncertain(1)],
        ),
        ("other", "test", "check", vec![Connecting, ChangedKey]),
        (pin, "invalid", "check", vec![Connecting, AuthFailed]),
    ] {
        let (tx, mut rx) = tokio::sync::mpsc::channel(10);
        let mut jobs = vec![Check::new(0, profile.clone(), &profiles(key)).unwrap()];
        if expected.last() != Some(&Checked) {
            jobs.push(Check::new(1, profile.clone(), &profiles(key)).unwrap());
        }
        equipment::run(
            jobs,
            password.into(),
            vec![cmd.into(), "check".into()],
            tx,
            CancellationToken::new(),
        )
        .await;
        let mut actual = Vec::new();
        while let Some((i, state)) = rx.recv().await {
            assert_eq!(i, 0);
            actual.push(state);
        }
        assert_eq!(actual, expected);
    }
    Ok(())
}

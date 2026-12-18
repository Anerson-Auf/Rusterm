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

#[derive(Default)]
struct Server(HashMap<ChannelId, Channel<Msg>>);

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        assert_eq!((user, password), ("test", "test"));
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.insert(channel.id(), channel);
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
            self.0.remove(&id).unwrap().into_stream(),
            Directory::default(),
        )
        .await;
        Ok(())
    }
    async fn data(
        &mut self,
        id: ChannelId,
        bytes: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.0.contains_key(&id) {
            session.data(id, bytes.to_vec())?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Directory {
    listed: bool,
    files: HashMap<Vec<u8>, Vec<u8>>,
}

impl Directory {
    fn attrs(&self, id: u32, name: &[u8]) -> Result<Attrs, StatusCode> {
        let file = self.files.get(name).ok_or(StatusCode::NoSuchFile)?;
        let mut attrs = FileAttributes::empty();
        attrs.size = Some(file.len() as u64);
        Ok(Attrs { id, attrs })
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
    async fn realpath(&mut self, id: u32, _: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy("/")],
        })
    }
    async fn opendir(&mut self, id: u32, _: SftpString) -> Result<Handle, StatusCode> {
        self.listed = false;
        Ok(Handle {
            id,
            handle: "dir".into(),
        })
    }
    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, StatusCode> {
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        Ok(Name {
            id,
            files: vec![File::dummy("home"), File::dummy("../escape")],
        })
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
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
            self.files.insert(path.as_bytes().to_vec(), Vec::new());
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
        let file = self
            .files
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        assert_eq!(file.len(), offset as usize);
        file.extend(data);
        Ok(ok(id))
    }
    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let file = self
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
        let file = self
            .files
            .remove(old.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        assert!(self.files.insert(new.into_bytes(), file).is_none());
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        self.files
            .remove(path.as_bytes())
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }
}

#[tokio::test]
async fn verifies_host_and_multiplexes_shell_and_files() -> anyhow::Result<()> {
    timeout(Duration::from_secs(12), exercise_connection()).await?
}

async fn exercise_connection() -> anyhow::Result<()> {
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
    let config = |fingerprint| Config {
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        auth: AuthMethod::WithPassword {
            password: "test".into(),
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
    let ssh = SshSession::connect(config(Some(fingerprint.clone()))).await?;
    let mut shell = ssh.open_shell(80, 24).await?;
    shell.input.resize(120, 40).await?;
    assert_eq!(shell.output.read().await.unwrap().as_ref(), b"120x40");
    let files = Files::connect(&ssh).await?;
    let listing = files.list(".").await?;
    assert_eq!(listing.entries[0].name, "home");
    assert_eq!(listing.skipped, 1);
    exercise_transfers(&files).await?;
    shell.input.write(vec![0, 255, 1]).await?;
    assert_eq!(shell.output.read().await.unwrap().as_ref(), &[0, 255, 1]);
    shell.input.close().await?;
    ssh.disconnect(Disconnect::ByApplication, "test").await?;
    exercise_tab(port, &fingerprint).await?;
    server.abort();
    Ok(())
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
    files.upload("/", &path, &cancel, |_, _| {}).await?;
    assert!(files.upload("/", &path, &cancel, |_, _| {}).await.is_err());
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(
        files
            .download("/", filename, destination.path(), &cancelled, |_, _| {})
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_dir(destination.path())?.count(), 0);
    files
        .download("/", filename, destination.path(), &cancel, |_, _| {})
        .await?;
    assert_eq!(std::fs::read(&output)?, data);
    assert!(
        files
            .download("/", filename, destination.path(), &cancel, |_, _| {})
            .await
            .is_err()
    );
    Ok(())
}

async fn exercise_tab(port: u16, fingerprint: &str) -> anyhow::Result<()> {
    use rusterm_session::{Event, FileAction, Job, Profile, Session, Target};
    use rusterm_terminal::Input;
    use tokio_util::sync::CancellationToken;
    let profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "test".into(),
        key: None,
    };
    let (tab, events) = Session::start(
        &tokio::runtime::Handle::current(),
        Target::Ssh {
            profile,
            secret: "test".into(),
            pin: None,
        },
    );
    let Event::Verify(key, answer) = events.recv().await? else {
        anyhow::bail!("Missing host verification")
    };
    assert_eq!(key, fingerprint);
    answer.send(()).unwrap();
    assert!(matches!(events.recv().await?, Event::Ready));
    tab.input.send(Input::Data(b"test".to_vec())).await.unwrap();
    tab.files
        .send(Job {
            directory: ".".into(),
            action: FileAction::List,
            cancel: CancellationToken::new(),
        })
        .await
        .unwrap();
    let mut echoed = false;
    let mut listed = false;
    for _ in 0..2 {
        match events.recv().await? {
            Event::Output(data) => echoed = data == b"test",
            Event::Files(list) => listed = list.entries.len() == 1,
            _ => anyhow::bail!("Unexpected event"),
        }
    }
    assert!(listed && echoed);
    drop(tab);
    assert!(matches!(events.recv().await?, Event::Closed(None)));
    Ok(())
}

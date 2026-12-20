use super::SIZE;
use russh::{
    Channel, ChannelId, Pty,
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Msg, Session},
};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode,
};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};

#[derive(Default)]
pub(super) struct Upload {
    pub writes: AtomicUsize,
    pub partial: Notify,
    pub source: AtomicBool,
    pub staged: std::sync::Mutex<Vec<u8>>,
    pub resumed_at: OnceLock<usize>,
    pub lose_rename: AtomicBool,
    pub renamed: Notify,
    pub occupied: AtomicBool,
    pub changed: AtomicBool,
    pub cleaned: AtomicBool,
    pub published: OnceLock<Vec<u8>>,
}

pub(super) struct Endpoint {
    listener: Arc<TcpListener>,
    config: Arc<server::Config>,
    pub port: u16,
    pub pin: String,
    pub upload: Arc<Upload>,
}

impl Endpoint {
    pub async fn bind() -> anyhow::Result<Self> {
        let listener = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
        let port = listener.local_addr()?.port();
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
        let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = Arc::new(server::Config {
            keys: vec![key],
            ..Default::default()
        });
        Ok(Self {
            listener,
            config,
            port,
            pin,
            upload: Arc::default(),
        })
    }

    pub fn accept(&self, resume: Option<Arc<Notify>>) -> JoinHandle<anyhow::Result<()>> {
        let listener = self.listener.clone();
        let config = self.config.clone();
        let host = Host {
            channel: None,
            resume,
            upload: self.upload.clone(),
        };
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await?;
            // start_stream accepts an existing stream and leaves Nagle enabled.
            // A short echo can otherwise wait for an ACK of an SFTP reply.
            socket.set_nodelay(true)?;
            // This task owns the socket. Aborting it closes TCP without an SSH disconnect.
            let (_handle, session) = server::start_stream(config, socket, host).await?;
            Ok(session.await?)
        })
    }
}

struct Host {
    channel: Option<Channel<Msg>>,
    resume: Option<Arc<Notify>>,
    upload: Arc<Upload>,
}

impl server::Handler for Host {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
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
        let mut shell = self.channel.take().unwrap();
        tokio::spawn(async move {
            while let Some(message) = shell.wait().await {
                if let russh::ChannelMsg::Data { data } = message {
                    if shell.data_bytes(data).await.is_err() {
                        break;
                    }
                }
            }
        });
        session.channel_success(id)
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
            self.channel.take().unwrap().into_stream(),
            Payload {
                resume: self.resume.take(),
                upload: self.upload.clone(),
                ..Default::default()
            },
        )
        .await;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Payload {
    resume: Option<Arc<Notify>>,
    upload: Arc<Upload>,
    resumed: bool,
    reading: bool,
    index: usize,
    data_requests: u8,
}

impl Payload {
    // Buffered requests can keep the server loop ready across a whole
    // window. Give the shell a turn before handling the next burst.
    async fn before_data_request(&mut self) {
        if self.data_requests == 8 {
            self.data_requests = 0;
            tokio::task::yield_now().await;
        }
        self.data_requests += 1;
    }
}

pub(super) fn bytes(offset: usize, len: usize) -> Vec<u8> {
    // Generate one period at the requested offset. Repeating it keeps large
    // reads from spending a whole SSH worker turn on per-byte arithmetic.
    const PERIOD: usize = 251;
    let mut data = Vec::with_capacity(len);
    let start = offset % PERIOD;
    data.extend((start..start + len.min(PERIOD)).map(|i| (i % PERIOD) as u8));
    while data.len() < len {
        let n = data.len().min(len - data.len());
        data.extend_from_within(..n);
    }
    data
}

fn payload_attrs(changed: bool) -> FileAttributes {
    let mut attrs = FileAttributes::empty();
    attrs.set_regular(true);
    attrs.size = Some(SIZE as u64);
    attrs.atime = Some(42);
    attrs.mtime = Some(42 + u32::from(changed));
    attrs
}

impl russh_sftp::server::Handler for Payload {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        if path == "/" {
            let mut attrs = FileAttributes::empty();
            attrs.set_dir(true);
            return Ok(Attrs { id, attrs });
        }
        if path.to_str().unwrap().ends_with(".part") {
            let size = self.upload.staged.lock().unwrap().len();
            if size == 0 {
                return Err(StatusCode::NoSuchFile);
            }
            let mut attrs = payload_attrs(false);
            attrs.size = Some(size as u64);
            return Ok(Attrs { id, attrs });
        }
        assert_eq!(path.to_str().unwrap(), "/payload.bin");
        if self.upload.published.get().is_some() {
            return Ok(Attrs {
                id,
                attrs: payload_attrs(false),
            });
        }
        if self.reading || self.upload.source.load(Ordering::Acquire) {
            return Ok(Attrs {
                id,
                attrs: payload_attrs(self.upload.changed.load(Ordering::Acquire)),
            });
        }
        if self.upload.occupied.load(Ordering::Acquire) {
            return Ok(Attrs {
                id,
                attrs: FileAttributes::empty(),
            });
        }
        Err(StatusCode::NoSuchFile)
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        let path = path.to_str().unwrap();
        assert!(path.starts_with("/.rusterm-") && path.ends_with(".part"));
        self.upload.staged.lock().unwrap().clear();
        self.upload.cleaned.store(true, Ordering::Release);
        Ok(ok(id))
    }

    async fn stat(&mut self, _: u32, _: SftpString) -> Result<Attrs, StatusCode> {
        Err(StatusCode::NoSuchFile)
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let name = path.to_str().unwrap();
        if flags.contains(OpenFlags::WRITE) {
            if flags.contains(OpenFlags::READ) {
                assert!(
                    !flags.intersects(OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::TRUNCATE)
                );
                self.resumed = true;
            } else {
                assert!(flags.contains(OpenFlags::CREATE | OpenFlags::EXCLUDE));
                // The final 17 bytes of the timing payload cross a power of two.
                // Avoid copying the entire upload on the SSH worker at that point.
                let mut staged = self.upload.staged.lock().unwrap();
                staged.clear();
                staged.reserve_exact(SIZE);
            }
            assert!(name.starts_with("/.rusterm-") && name.ends_with(".part"));
        } else {
            self.reading = true;
            assert_eq!(name, "/payload.bin");
        }
        Ok(Handle {
            id,
            handle: path.into_bytes().into(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        _: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        self.before_data_request().await;
        let size = {
            let mut staged = self.upload.staged.lock().unwrap();
            assert_eq!(offset as usize, staged.len());
            if self.resumed {
                let _ = self.upload.resumed_at.set(offset as usize);
            }
            staged.extend_from_slice(&data);
            self.upload.writes.fetch_add(1, Ordering::Relaxed);
            staged.len()
        };
        if size >= 128 * 1024
            && let Some(resume) = self.resume.take()
        {
            assert!(size < SIZE);
            self.upload.partial.notify_one();
            resume.notified().await;
        }
        Ok(ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        old: SftpString,
        new: SftpString,
    ) -> Result<Status, StatusCode> {
        assert!(old.to_str().unwrap().ends_with(".part"));
        assert_eq!(new.to_str().unwrap(), "/payload.bin");
        assert!(
            self.upload
                .published
                .set(std::mem::take(&mut *self.upload.staged.lock().unwrap()))
                .is_ok()
        );
        if self.upload.lose_rename.load(Ordering::Acquire) {
            self.upload.renamed.notify_one();
            return std::future::pending().await;
        }
        Ok(ok(id))
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        let mut attrs = payload_attrs(false);
        if handle.as_bytes().ends_with(b".part") {
            attrs.size = Some(self.upload.staged.lock().unwrap().len() as u64);
        }
        Ok(Attrs { id, attrs })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        self.before_data_request().await;
        if handle.as_bytes().ends_with(b".part") {
            let staged = self.upload.staged.lock().unwrap();
            let start = offset as usize;
            if start >= staged.len() {
                return Err(StatusCode::Eof);
            }
            return Ok(Data {
                id,
                data: staged[start..(start + len as usize).min(staged.len())].to_vec(),
            });
        }
        if offset >= SIZE as u64 {
            return Err(StatusCode::Eof);
        }
        if offset >= 128 * 1024
            && let Some(resume) = self.resume.take()
        {
            resume.notified().await;
        }
        let start = offset as usize;
        Ok(Data {
            id,
            data: bytes(start, (len as usize).min(SIZE - start)),
        })
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        self.index = 0;
        Ok(Handle {
            id,
            handle: path.into_bytes().into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        const COUNT: usize = 100_000;
        if handle.as_bytes() != b"/large" || self.index >= COUNT {
            return Err(StatusCode::Eof);
        }
        if self.index > 0
            && let Some(resume) = self.resume.take()
        {
            resume.notified().await;
        }
        let end = (self.index + 256).min(COUNT);
        let files = (self.index..end)
            .map(|i| File::dummy(format!("dir-{:06}", COUNT - i)))
            .collect();
        self.index = end;
        Ok(Name { id, files })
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

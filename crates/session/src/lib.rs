pub mod appearance;
pub mod broadcast;
pub mod credentials;
pub mod equipment;
mod events;
pub mod serial;
pub mod forwarding;
mod jumps;
pub use jumps::{Gateway, Hop};
pub use events::SessionEvents;
mod input;
mod local;
pub mod monitor;
mod recording;
pub use recording::Recording;
mod state;
mod tmux;
use input::InputReader;
pub use input::{InputError, InputStats};
use rusterm_terminal::Size;
pub use state::{DisconnectReason, Failure, HostKeyChange, SessionError, SessionState};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};
use tokio::sync::watch;
use tokio_util::bytes::Bytes;

pub mod modem;
mod profiles;
mod relay;
pub use relay::{Relay, SftpPeer};
mod remote;

use async_channel::{Receiver, Sender, bounded};
pub use profiles::bundle;
pub use profiles::layout;
pub use profiles::{bookmarks, server_file, settings, snippets};
pub use profiles::{
    AgentProvider, ForgetPassword, LoginKey, PasswordSave, Profile, ProfileWriter, Profiles,
    SavedLogin, SavedServer, Server, ServerChange, ServerOptions,
};
use rusterm_sftp_engine::{
    Listing,
    recovery::{Inspection, Interrupted},
};
pub use rusterm_ssh_engine::{AgentKey, Challenge, Proxy, TmuxSession};
use rusterm_terminal::Input;
use std::path::PathBuf;
use tokio::{runtime::Handle, sync::oneshot};
use tokio_util::sync::CancellationToken;

pub enum RemoteProgram {
    Shell(Option<TmuxSession>),
    Sftp,
}

pub enum Target {
    Serial(serial::Config),
    Local,
    Saved(SavedLogin),
    RememberKey {
        profile: Profile,
        secret: zeroize::Zeroizing<String>,
        pin: Option<String>,
        copy: std::sync::Arc<std::sync::OnceLock<zeroize::Zeroizing<String>>>,
    },
    Ssh {
        profile: Profile,
        secret: String,
        pin: Option<String>,
    },
}

pub enum FileAction {
    ReadLog {
        name: String,
        position: rusterm_sftp_engine::editor::log::Position,
        reply: oneshot::Sender<anyhow::Result<Option<rusterm_sftp_engine::editor::log::Page>>>,
    },
    List,
    Refresh,
    Change(rusterm_sftp_engine::Change),
    Properties {
        entry: rusterm_sftp_engine::Entry,
        change: Option<(rusterm_sftp_engine::Properties, u32)>,
        reply: oneshot::Sender<anyhow::Result<rusterm_sftp_engine::Properties>>,
    },
    Text {
        edit: rusterm_sftp_engine::editor::Edit,
        reply: oneshot::Sender<anyhow::Result<rusterm_sftp_engine::editor::Document>>,
    },
    Upload(rusterm_sftp_engine::UploadSource),
    Download(String, PathBuf),
    CopyFolder(rusterm_sftp_engine::FolderCopy),
    Resume(Box<Interrupted>),
    Relay(Box<Relay>),
    ReviewTransfer {
        item: Box<Interrupted>,
        forget: bool,
        reply: oneshot::Sender<anyhow::Result<Option<Inspection>>>,
    },
}

struct FolderQuery {
    path: String,
    reply: oneshot::Sender<Vec<String>>,
}

pub struct Job {
    pub waiting: Option<rusterm_sftp_engine::recovery::Waiting>,
    pub directory: String,
    pub action: FileAction,
    pub cancel: CancellationToken,
    pub pause: Option<Pause>,
    pub conflict: rusterm_sftp_engine::Conflict,
}

pub use rusterm_transfer::{Pause, Progress};

pub enum Event {
    Challenge(Challenge),
    Verify(String, oneshot::Sender<()>),
    State(SessionState),
    Output(Bytes),
    FilePage(Listing),
    DirectoryChanged(String),
    Files(Listing),
    Progress(Progress),
    TransferCancelled,
    Interrupted(Vec<Interrupted>),
    TransferOutcome(rusterm_sftp_engine::CopyOutcome),
    FileError(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

impl SessionId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

pub struct SessionManager {
    runtime: Handle,
    recovery: Option<PathBuf>,
    active: watch::Sender<usize>,
    shutdown: CancellationToken,
}

struct Running(watch::Sender<usize>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

impl SessionManager {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            active: watch::channel(0).0,
            recovery: None,
            shutdown: CancellationToken::new(),
        }
    }

    pub fn with_transfer_journal(mut self, root: PathBuf) -> Self {
        self.recovery = Some(root);
        self
    }

    pub fn active(&self) -> usize {
        *self.active.borrow()
    }

    pub fn shutdown(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut active = self.active.subscribe();
        self.shutdown.cancel();
        async move {
            let _ = active.wait_for(|count| *count == 0).await;
        }
    }

    pub fn start(&self, target: Target, size: Size) -> (Session, SessionEvents) {
        self.start_with_keepalive(target, size, ServerOptions::default().keepalive)
    }

    pub fn start_with_keepalive(
        &self,
        target: Target,
        size: Size,
        keepalive: u16,
    ) -> (Session, SessionEvents) {
        self.start_routed(target, size, keepalive, None, RemoteProgram::Shell(None))
    }

    pub fn start_routed(
        &self,
        target: Target,
        size: Size,
        keepalive: u16,
        via: Option<Gateway>,
        program: RemoteProgram,
    ) -> (Session, SessionEvents) {
        let id = SessionId::next();
        let stop = self.shutdown.child_token();
        let (input, rx) = input::channel(stop.clone(), size);
        let queue = input.queue.clone();
        let serial = match &target {
            Target::Serial(config) => Some(config.clone()),
            _ => None,
        };
        if matches!(program, RemoteProgram::Sftp)
            && !matches!(target, Target::Local | Target::Serial(_))
        {
            queue.close();
        }
        let (files, jobs) = bounded(1);
        let (folders, queries) = bounded(1);
        let (tx, finish, events) = SessionEvents::channel();
        let (timing, latency) = watch::channel(None);
        let loss = Arc::new(OnceLock::new());
        let report = loss.clone();
        let forwarding = forwarding::Link::default();
        let link = forwarding.clone();
        let recovery = self.recovery.clone();
        let cancel = stop.clone();
        let overflow = Arc::new(AtomicBool::new(false));
        let saturated = overflow.clone();
        let running = Running(self.active.clone());
        self.active.send_modify(|n| *n += 1);
        self.runtime.spawn(async move {
            let _running = running;
            let started = Instant::now();
            let device = matches!(target, Target::Serial(_));
            let local = matches!(target, Target::Local) || device;
            tracing::info!(target:"rusterm",session=id.0,local,"session_started");
            let result = match target {
                Target::Serial(port) => serial::run(port, rx, tx.clone(), cancel.clone()).await,
                Target::Local => local::run(rx, tx.clone(), cancel.clone()).await,
                target => {
                    let login = match target {
                        Target::Saved(login) => remote::Login::saved(login, keepalive),
                        Target::RememberKey {
                            profile,
                            mut secret,
                            pin,
                            copy,
                        } => {
                            let mut login = remote::Login::manual(
                                profile,
                                std::mem::take(&mut *secret),
                                pin,
                                keepalive,
                            );
                            login.copy = Some(copy);
                            login
                        }
                        Target::Ssh {
                            profile,
                            secret,
                            pin,
                        } => remote::Login::manual(profile, secret, pin, keepalive),
                        Target::Local | Target::Serial(_) => unreachable!(),
                    };
                    remote::run(
                        login.with_session(via, program, recovery),
                        rx,
                        (jobs, queries),
                        tx.clone(),
                        cancel.clone(),
                        timing,
                        link,
                        &report,
                    )
                    .await
                }
            };
            cancel.cancel();
            queue.close();
            let state = if saturated.load(Ordering::Acquire) {
                SessionState::Failed(SessionError {
                    kind: Failure::InputOverflow,
                    host_keys: None,
                    detail: "Input limit: 2 MiB".into(),
                })
            } else {
                match result {
                    Ok(reason) => SessionState::Disconnected(reason),
                    Err(error) if device => SessionState::Failed(SessionError {
                        kind: Failure::Serial,
                        host_keys: None,
                        detail: error.to_string(),
                    }),
                    Err(error) => SessionState::Failed(SessionError::from_error(error, local)),
                }
            };
            let reason = match &state {
                SessionState::Failed(error) => format!("{:?}", error.kind),
                SessionState::Disconnected(reason) => format!("{reason:?}"),
                _ => unreachable!(),
            };
            let stats = queue.stats();
            tracing::info!(target: "rusterm",
                session = id.0,
                elapsed_ms = started.elapsed().as_millis() as u64,
                reason,
                transport = ?report.get(),
                input_peak_bytes = stats.peak_bytes,
                input_discarded_bytes = stats.discarded_bytes,
                input_batches = stats.batches,
                input_wait_p95_us = stats.wait_p95_us,
                pending_events = tx.len(),
                "session_finished"
            );
            finish(state);
        });
        (
            Session {
                id,
                serial,
                input,
                files,
                folders,
                stop,
                overflow,
                latency,
                loss,
                forwarding,
            },
            events,
        )
    }
}

pub struct Session {
    pub id: SessionId,
    pub serial: Option<serial::Config>,
    input: input::InputSender,
    pub files: Sender<Job>,
    folders: Sender<FolderQuery>,
    stop: CancellationToken,
    overflow: Arc<AtomicBool>,
    latency: watch::Receiver<Option<std::time::Duration>>,
    loss: Arc<OnceLock<remote::Loss>>,
    forwarding: forwarding::Link,
}

impl Session {
    /// A restored tab has an identity but no transport, receiver or shell.
    pub fn dormant() -> Self {
        let stop = CancellationToken::new();
        stop.cancel();
        Self {
            serial: None,
            id: SessionId::next(),
            input: input::channel(stop.clone(), Size::default()).0,
            files: bounded(1).0,
            folders: bounded(1).0,
            stop,
            overflow: Arc::new(AtomicBool::new(false)),
            latency: watch::channel(None).1,
            loss: Default::default(),
            forwarding: forwarding::Link::default(),
        }
    }

    pub fn folders(&self, path: String) -> impl Future<Output = Option<Vec<String>>> + use<> {
        let requests = self.folders.clone();
        async move {
            let (reply, result) = oneshot::channel();
            requests.send(FolderQuery { path, reply }).await.ok()?;
            result.await.ok()
        }
    }

    pub fn try_paste(&self, data: Vec<u8>) -> Result<(), InputError> {
        self.input.write(data)
    }

    pub fn write(&self, data: Vec<u8>) -> Result<(), InputError> {
        let result = self.input.write(data);
        if matches!(result, Err(InputError::Full)) {
            self.overflow.store(true, Ordering::Release);
            self.disconnect();
        }
        result
    }
    pub fn resize(&self, size: Size) {
        self.input.resize(size);
    }
    pub fn latency(&self) -> Option<std::time::Duration> {
        if self.stop.is_cancelled() {
            return None;
        }
        *self.latency.borrow()
    }

    pub fn watch_latency(&self) -> watch::Receiver<Option<std::time::Duration>> {
        self.latency.clone()
    }

    pub fn loss_detail(&self) -> Option<&'static str> {
        self.loss.get().map(remote::Loss::message)
    }

    pub fn input_stats(&self) -> InputStats {
        self.input.queue.stats()
    }
    pub fn disconnect(&self) {
        self.stop.cancel();
        self.input.queue.close();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.disconnect();
        self.files.close();
    }
}

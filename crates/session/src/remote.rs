use super::*;
use anyhow::{Context, Result};
use rusterm_i18n as tr;
use rusterm_sftp_engine::{DirectoryReader, Files, Listing, recovery::Journal};
use rusterm_ssh_engine::{AuthMethod, Config, Disconnect, KeepAliveConfig, SshError, SshSession};
use rusterm_transfer::{Meter, Permit, TransferManager};
use std::{sync::LazyLock, time::Duration};

mod latency;
mod loss;
pub(super) use loss::Loss;
use loss::Source;

static TRANSFERS: LazyLock<TransferManager> = LazyLock::new(TransferManager::default);

pub(super) struct Login {
    profile: Profile,
    via: Option<Gateway>,
    program: RemoteProgram,
    recovery: Option<PathBuf>,
    secret: zeroize::Zeroizing<String>,
    password: Option<SavedLogin>,
    pub(super) copy: Option<std::sync::Arc<std::sync::OnceLock<zeroize::Zeroizing<String>>>>,
    pin: Option<String>,
    keepalive: u16,
}

impl Login {
    pub fn with_session(
        mut self,
        via: Option<Gateway>,
        program: RemoteProgram,
        recovery: Option<PathBuf>,
    ) -> Self {
        self.recovery = recovery;
        self.program = program;
        self.via = via;
        self
    }

    pub fn manual(profile: Profile, secret: String, pin: Option<String>, keepalive: u16) -> Self {
        Self {
            copy: None,
            via: None,
            program: RemoteProgram::Shell(None),
            recovery: None,
            profile,
            secret: secret.into(),
            pin,
            keepalive,
            password: None,
        }
    }

    pub fn saved(login: SavedLogin, keepalive: u16) -> Self {
        Self {
            copy: None,
            via: None,
            program: RemoteProgram::Shell(None),
            recovery: None,
            profile: login.profile().clone(),
            pin: (!login.pin().is_empty()).then(|| login.pin().to_owned()),
            password: Some(login),
            keepalive,
            secret: Default::default(),
        }
    }
}

fn load_key_copy(path: &std::path::Path) -> Option<zeroize::Zeroizing<String>> {
    use std::io::Read;
    const LIMIT: usize = 48 * 1024;
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT as u64 {
        return None;
    }
    let mut key = zeroize::Zeroizing::new(String::with_capacity(LIMIT + 1));
    file.take((LIMIT + 1) as u64)
        .read_to_string(&mut key)
        .ok()?;
    (!key.is_empty() && key.len() <= LIMIT && !key.contains('\0')).then_some(key)
}

async fn connect(
    Login {
        via,
        profile,
        mut secret,
        copy,
        password,
        pin,
        keepalive,
        ..
    }: Login,
    tx: &Sender<Event>,
) -> Result<SshSession> {
    profile.validate()?;
    if via.is_some() && (password.is_some() || copy.is_some()) {
        return Err(SshError::PasswordUnavailable.into());
    }
    let gateway = via
        .as_ref()
        .map(|jump| jump.connect(&profile))
        .transpose()?;
    let authenticating = || async {
        let _ = tx.send(Event::State(SessionState::Authenticating)).await;
    };
    let ask = |challenge| tx.try_send(Event::Challenge(challenge)).is_ok();
    let approved = std::sync::OnceLock::<String>::new();
    let mut credentials = || match (&profile.key, password.as_ref()) {
        (None, Some(login)) => {
            let login = login.clone();
            let accepted = approved.get().cloned();
            AuthMethod::SavedPassword(Box::new(move || match accepted {
                None => login.read(),
                Some(pin) => login.approved(&pin)?.read(),
            }))
        }
        (Some(LoginKey::File(path) | LoginKey::Certificate { key: path, .. }), login)
            if login.is_some() || copy.is_some() =>
        {
            let login = login.cloned();
            let copy = copy.clone();
            let path = path.clone();
            let phrase = std::mem::take(&mut secret);
            AuthMethod::SavedKey {
                certificate: match &profile.key {
                    Some(LoginKey::Certificate { certificate, .. }) => Some(certificate.clone()),
                    _ => None,
                },
                read: Box::new(move || {
                    if let Some(login) = login {
                        return login.read_key();
                    }
                    let copy = copy?;
                    let key = load_key_copy(&path)?;
                    copy.set(key.clone()).ok()?;
                    Some((key, phrase))
                }),
            }
        }
        (None, None) => AuthMethod::WithPassword {
            password: std::mem::take(&mut *secret),
        },
        (Some(LoginKey::Agent { agent, fingerprint }), _) => AuthMethod::Agent {
            agent: agent.agent(),
            fingerprint: fingerprint.clone(),
        },
        (Some(LoginKey::Interactive { .. }), _) => AuthMethod::KeyboardInteractive,
        (Some(LoginKey::Certificate { key, certificate }), _) => AuthMethod::Certificate {
            path: key.clone(),
            certificate: certificate.clone(),
            passphrase: (!secret.is_empty()).then(|| std::mem::take(&mut *secret)),
        },
        (Some(LoginKey::File(path)), _) => AuthMethod::PrivateKey {
            path: path.clone(),
            passphrase: (!secret.is_empty()).then(|| std::mem::take(&mut *secret)),
        },
    };
    let mut open = async |fingerprint| {
        let config = Config {
            host: profile.host.clone(),
            port: profile.port,
            username: profile.user.clone(),
            fingerprint,
            connect_timeout: Duration::from_secs(12),
            auth_timeout: Duration::from_secs(25),
            keep_alive_cfg: KeepAliveConfig {
                interval: Duration::from_secs(u64::from(keepalive)),
                max_attempts: 3,
            },
            auth: &mut credentials,
        };
        SshSession::connect_with_prompts(config, authenticating, Some(&ask), gateway.as_deref())
            .await
    };
    let unknown = pin.is_none();
    match open(pin).await {
        Err(SshError::UnknownHost(key)) if unknown => {
            let (reply, decision) = oneshot::channel();
            tx.send(Event::Verify(key.clone(), reply))
                .await
                .map_err(|_| anyhow::anyhow!(tr::tab_closed()))?;
            decision.await.context(tr::key_rejected())?;
            tx.send(Event::State(SessionState::Connecting))
                .await
                .map_err(|_| anyhow::anyhow!(tr::tab_closed()))?;
            let _ = approved.set(key.clone());
            Ok(open(Some(key)).await?)
        }
        result => Ok(result?),
    }
}

pub(super) async fn run(
    mut login: Login,
    mut rx: InputReader,
    jobs: (Receiver<Job>, Receiver<FolderQuery>),
    tx: Sender<Event>,
    stop: CancellationToken,
    timing: watch::Sender<Option<Duration>>,
    link: forwarding::Link,
    report: &OnceLock<Loss>,
) -> Result<DisconnectReason> {
    let interval = login.keepalive;
    let recovery = login.recovery.take();
    let program = std::mem::replace(&mut login.program, RemoteProgram::Shell(None));
    let mut path = login
        .via
        .as_ref()
        .map(|v| v.path().to_vec())
        .unwrap_or_default();
    path.push(Hop::from(&login.profile));
    let parent = login
        .via
        .as_ref()
        .map(|v| v.stop.clone())
        .unwrap_or_default();
    let started = Instant::now();
    let session = tokio::select! {
        biased;
        _=stop.cancelled()=>return Ok(DisconnectReason::User),
        _=parent.cancelled()=>return Err(SshError::JumpClosed.into()),
        result=connect(login,&tx)=>result?,
    };
    let (mut shell, reader) = match program {
        RemoteProgram::Shell(tmux) => {
            let _ = tx.send(Event::State(SessionState::OpeningShell)).await;
            let size = rx.initial_size();
            let shell = tokio::select! {
                _=stop.cancelled()=>return Ok(DisconnectReason::User),
                _=parent.cancelled()=>return Err(SshError::JumpClosed.into()),
                result=session.open_terminal(size.cols,size.rows,tmux.as_ref())=>result?,
            };
            (Some(shell), None)
        }
        RemoteProgram::Sftp => {
            let _ = tx.send(Event::State(SessionState::OpeningSftp)).await;
            let reader = tokio::select! {
                _=stop.cancelled()=>return Ok(DisconnectReason::User),
                _=parent.cancelled()=>return Err(SshError::JumpClosed.into()),
                result=DirectoryReader::connect(&session)=>result?,
            };
            (None, Some(reader))
        }
    };
    tracing::info!(target:"rusterm", elapsed_ms=started.elapsed().as_millis() as u64, sftp_only=shell.is_none(),"ssh_ready");
    let journal = if let Some(root) = recovery {
        // Scope recovery to the verified host, port, account and complete jump route.
        let scope = serde_json::to_vec(&(session.host_fingerprint(), &path))?;
        let key = ring::digest::digest(&ring::digest::SHA256, &scope);
        let folder: String = key.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Some(Journal::new(root.join(folder), stop.clone()))
    } else {
        None
    };
    let session = Arc::new(session);
    link.attach(&session, path, shell.is_some(), &tx);
    if tx.send(Event::State(SessionState::Ready)).await.is_err() {
        return Ok(DisconnectReason::User);
    }
    let (input, output) = match &mut shell {
        Some(shell) => (Some(&shell.input), Some(&mut shell.output)),
        None => (None, None),
    };
    let read = async {
        let Some(output) = output else {
            return std::future::pending().await;
        };
        loop {
            match output.recv().await {
                Ok(Some(data)) => {
                    if tx.send(Event::Output(data)).await.is_err() {
                        return DisconnectReason::User;
                    }
                }
                Ok(None) => return DisconnectReason::ShellExited,
                Err(SshError::RequestRejected("tmux")) => return DisconnectReason::TmuxFailed,
                Err(_) => return DisconnectReason::TransportLost,
            }
        }
    };
    let write = async {
        let Some(input) = input else {
            return std::future::pending().await;
        };
        while let Some(event) = rx.next().await {
            let result = match event {
                Input::Data(bytes) => input.write(bytes).await,
                Input::Resize(size) => input.resize(size.cols, size.rows).await,
            };
            if result.is_err() {
                return DisconnectReason::TransportLost;
            }
        }
        DisconnectReason::User
    };
    // A long file poll must not keep the shell from handling input or output.
    // The set owns the worker even if the session future is dropped.
    let mut files = tokio::task::JoinSet::new();
    {
        let session = session.clone();
        let tx = tx.clone();
        let stop = stop.clone();
        files.spawn(async move {
            file_worker(&session, reader, jobs, &tx, &stop, journal.as_ref()).await;
        });
    }
    let mut disconnected = session.subscribe();
    let (reason, source) = tokio::select! {
        biased;
        _ = stop.cancelled() => (DisconnectReason::User, None),
        _ = parent.cancelled() => (DisconnectReason::TransportLost, Some(Source::Gateway)),
        reason = read => (reason, Some(Source::Read)),
        reason = write => (reason, Some(Source::Write)),
        _ = disconnected.wait_for(|s| *s == rusterm_ssh_engine::SessionState::Disconnected) => (DisconnectReason::TransportLost, Some(Source::Ssh)),
        result = files.join_next() => match result {
            Some(Ok(())) => (DisconnectReason::User, None),
            _ => (DisconnectReason::TransportLost, Some(Source::FileWorker)),
        },
        _ = latency::watch_connection(&session, interval, &timing), if interval > 0 => (DisconnectReason::TransportLost, Some(Source::Resume)),
    };
    if reason == DisconnectReason::TransportLost && let Some(source) = source {
        let _ = report.set(Loss::new(source, session.transport_failure()));
    }
    stop.cancel();
    let _ = tx.try_send(Event::State(SessionState::Disconnecting));
    let _ = tokio::time::timeout(Duration::from_secs(3), files.join_next()).await;
    drop(files);
    if let Some(shell) = shell {
        let _ = tokio::time::timeout(Duration::from_secs(2), shell.input.close()).await;
    }
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        session.disconnect(Disconnect::ByApplication, "Closed"),
    )
    .await;
    Ok(reason)
}

struct Monitor<'a> {
    permit: Option<Permit<'static>>,
    meter: Meter,
    key: &'a str,
    peer: Option<&'a str>,
    tx: &'a Sender<Event>,
    cancel: &'a CancellationToken,
    pause: Option<&'a Pause>,
    journal: Option<&'a Journal>,
}

impl rusterm_sftp_engine::Monitor for Monitor<'_> {
    fn journal(&self) -> Option<&Journal> {
        self.journal
    }

    fn report(&mut self, done: u64, total: u64) {
        let _ = self
            .tx
            .try_send(Event::Progress(self.meter.update(done, total)));
    }

    fn pause_requested(&self) -> bool {
        self.pause.is_some_and(Pause::requested)
    }

    async fn wait(&mut self, done: u64, total: u64) -> Result<()> {
        let Some(pause) = self.pause else {
            return Ok(());
        };
        self.permit = None;
        self.tx
            .send(Event::Progress(Progress::Paused { done, total }))
            .await
            .map_err(|_| anyhow::anyhow!(tr::tab_closed()))?;
        pause.until_resumed().await;
        self.permit = Some(
            TRANSFERS
                .acquire_for(self.key, self.peer, self.cancel, || {
                    let _ = self.tx.try_send(Event::Progress(Progress::Waiting));
                })
                .await
                .context(tr::transfer_cancelled())?,
        );
        self.meter = Meter::default();
        Ok(())
    }
}

async fn interrupted(journal: Option<&Journal>, tx: &Sender<Event>, refresh: bool) {
    if let Some(store) = journal
        && let Ok(rows) = store.list().await
        && (refresh || !rows.is_empty())
    {
        let _ = tx.send(Event::Interrupted(rows)).await;
    }
}

async fn file_worker(
    session: &SshSession,
    mut reader: Option<DirectoryReader>,
    (jobs, queries): (Receiver<Job>, Receiver<FolderQuery>),
    tx: &Sender<Event>,
    stop: &CancellationToken,
    journal: Option<&Journal>,
) {
    interrupted(journal, tx, false).await;
    let mut files: Option<Files> = None;
    // Only file-only sessions open a directory reader before the worker starts.
    let dedicated = reader.is_some();
    let open_files = || async {
        if dedicated {
            Files::connect_dedicated(session).await
        } else {
            Files::connect(session).await
        }
    };
    loop {
        let job = tokio::select! {
            biased;
            _ = stop.cancelled()=>return,
            result=jobs.recv()=>match result {Ok(job)=>job,Err(_)=>return},
            query=queries.recv()=>{
                let Ok(FolderQuery{path,mut reply})=query else{return};
                if reply.is_closed(){continue;}
                files = None;
                let lookup = async {
                    if reader.is_none() {
                        reader = Some(DirectoryReader::connect(session).await?);
                    }
                    reader.as_ref().unwrap().list(&path, stop, |_, _| {}).await
                };
                let result = tokio::select! {
                    biased;
                    _ = stop.cancelled() => return,
                    _ = reply.closed() => None,
                    result = tokio::time::timeout(Duration::from_secs(5), lookup) => result.ok().and_then(Result::ok)
                };
                if let Some(list) = result {
                    let names = list.entries.into_iter().filter(|e| e.directory).map(|e| e.name).collect();
                    let _ = reply.send(names);
                } else {
                    // A cancelled READDIR can leave a handle open on this channel.
                    reader = None;
                }
                continue;
            }
        };
        if let FileAction::Properties { entry, change, reply } = job.action {
            files = None;
            let result = {
                let inspect = async {
                    if reader.is_none() {
                        reader = Some(DirectoryReader::connect(session).await?);
                    }
                    reader.as_ref().unwrap()
                        .properties(&job.directory, &entry, change, &job.cancel)
                        .await
                };
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => return,
                    result = inspect => result,
                }
            };
            if result.is_err() {
                reader = None;
            }
            let _ = reply.send(result);
            continue;
        }
        if let FileAction::Text { edit, reply } = job.action {
            reader = None;
            let result = {
                let edit = async {
                    if files.is_none() {
                        files = Some(open_files().await?);
                    }
                    files
                        .as_ref()
                        .unwrap()
                        .edit_text(&job.directory, edit, &job.cancel)
                        .await
                };
                tokio::pin!(edit);
                tokio::select! {
                    biased;
                    _=stop.cancelled()=>{
                        job.cancel.cancel();
                        let _=edit.await;
                        return;
                    }
                    result=&mut edit=>result,
                }
            };
            if result.is_err() {
                files = None;
            }
            let _ = reply.send(result);
            continue;
        }
        if let FileAction::ReadLog {
            name,
            position,
            mut reply,
        } = job.action
        {
            reader = None;
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => return,
                _ = reply.closed() => None,
                _ = job.cancel.cancelled() => Some(Err(anyhow::anyhow!(tr::transfer_cancelled()))),
                result = async {
                    if files.is_none() {
                        files = Some(open_files().await?);
                    }
                    files.as_ref().unwrap().log_page(&job.directory, &name, position).await
                } => Some(result),
            };
            if !matches!(result, Some(Ok(_))) {
                files = None;
            }
            if let Some(result) = result {
                let _ = reply.send(result);
            }
            continue;
        }
        if let FileAction::ReviewTransfer {
            item,
            forget,
            reply,
        } = job.action
        {
            let check = async {
                let journal = journal.context(tr::sftp_unavailable())?;
                if forget {
                    journal.forget(&item).await?;
                    return Ok(None);
                }
                reader = None;
                if files.is_none() {
                    files = Some(Files::connect(session).await?);
                }
                files
                    .as_ref()
                    .unwrap()
                    .inspect(journal, &item)
                    .await
                    .map(Some)
            };
            let result = tokio::select! {
                biased;
                _=stop.cancelled()=>return,
                _=job.cancel.cancelled()=>Err(anyhow::anyhow!(tr::transfer_cancelled())),
                result=check=>result,
            };
            if result.is_err() {
                files = None;
            }
            let _ = reply.send(result);
            continue;
        }
        if let (Some(waiting), Some(store)) = (&job.waiting, journal) {
            let name = match &job.action {
                FileAction::Upload(source) => source.name().ok(),
                FileAction::Download(name, _) => Some(name.as_str()),
                _ => None,
            };
            let remote = name.and_then(|n| rusterm_sftp_engine::join(&job.directory, n).ok());
            if let Err(error) = waiting.advance(store, remote.unwrap_or_default()).await {
                let _ = tx.send(Event::FileError(error.to_string())).await;
                continue;
            }
        }
        let resuming = matches!(job.action, FileAction::Resume(_));
        let peer = match &job.action {
            FileAction::Relay(transfer) => Some(&transfer.peer),
            _ => None,
        };
        let fingerprint = peer.and_then(SftpPeer::fingerprint);
        let transferring = resuming
            || peer.is_some()
            || matches!(
                job.action,
                FileAction::Upload(_) | FileAction::Download(..) | FileAction::CopyFolder(_)
            );
        let permit = if transferring {
            let destination_stop = peer.map_or(stop, |p| &p.stop);
            let slot = tokio::select! {
                biased;
                _=stop.cancelled()=>return,
                _ = destination_stop.cancelled(), if peer.is_some() => None,
                slot = TRANSFERS.acquire_for(session.host_fingerprint(), fingerprint.as_deref(), &job.cancel, || {
                    let _=tx.try_send(Event::Progress(Progress::Waiting));
                })=>slot
            };
            let Some(slot) = slot else {
                if job.cancel.is_cancelled() && !stop.is_cancelled()
                    && let Some(waiting) = job.waiting {
                    let _ = waiting.discard().await;
                }
                if tx.send(Event::TransferCancelled).await.is_err() {
                    return;
                }
                continue;
            };
            Some(slot)
        } else {
            None
        };
        let started = Instant::now();
        let result = {
            let request = async {
                // Use a single SFTP channel. Keep the low-level reader across folder hops
                // and the pipelined file client across a batch of transfers.
                if matches!(job.action, FileAction::List | FileAction::Refresh) {
                    files = None;
                    if reader.is_none() {
                        reader = Some(tokio::select! {
                            biased;
                            _ = job.cancel.cancelled() => anyhow::bail!(tr::folder_stopped()),
                            reader = DirectoryReader::connect(session) => reader?,
                        });
                    }
                    let mut preview = matches!(job.action, FileAction::List);
                    return reader
                        .as_ref()
                        .unwrap()
                        .list(&job.directory, &job.cancel, |path, page| {
                            if preview {
                                preview = tx
                                    .try_send(Event::FilePage(Listing {
                                        path: path.to_owned(),
                                        entries: page.to_vec(),
                                        skipped: 0,
                                    }))
                                    .is_ok();
                            }
                        })
                        .await
                        .map(Event::Files);
                }
                reader = None;
                let plan = if let FileAction::CopyFolder(copy) = &job.action {
                    files = None;
                    Some(copy.scan(session, &job.directory, &job.cancel).await?)
                } else {
                    None
                };
                if files.is_none() {
                    files = Some(open_files().await?);
                }
                let fs = files.as_ref().unwrap();
                let progress = Monitor {
                    permit,
                    meter: Meter::default(),
                    key: session.host_fingerprint(),
                    peer: fingerprint.as_deref(),
                    tx,
                    cancel: &job.cancel,
                    pause: job.pause.as_ref(),
                    journal,
                };
                let path = &job.directory;
                let outcome = match job.action {
                    FileAction::ReadLog { .. }
                    | FileAction::List
                    | FileAction::Refresh
                    | FileAction::Properties { .. }
                    | FileAction::Text { .. }
                    | FileAction::ReviewTransfer { .. } => {
                        unreachable!()
                    }
                    FileAction::Resume(item) => {
                        fs.resume(
                            journal.context(tr::sftp_unavailable())?,
                            &item,
                            &job.cancel,
                            progress,
                        )
                        .await?
                    }
                    FileAction::Relay(relay) => {
                        relay
                            .run(fs, path, &job.cancel, job.conflict, progress)
                            .await?
                    }
                    FileAction::Upload(source) => {
                        fs.upload(path, &source, &job.cancel, job.conflict, progress)
                            .await?
                    }
                    FileAction::Download(name, dest) => {
                        fs.download(path, &name, &dest, &job.cancel, job.conflict, progress)
                            .await?
                    }
                    FileAction::CopyFolder(_) => {
                        fs.copy_folder(
                            plan.context(tr::folder_changed())?,
                            &job.cancel,
                            job.conflict,
                            progress,
                        )
                        .await?
                    }
                    FileAction::Change(action) => {
                        fs.change(path, &action, &job.cancel).await?;
                        if stop.is_cancelled() {
                            anyhow::bail!(tr::session_closed());
                        }
                        return fs
                            .list(path)
                            .await
                            .map(Event::Files)
                            .map_err(|error| anyhow::anyhow!("{} {error}", tr::changed_refresh()));
                    }
                };
                if stop.is_cancelled() {
                    anyhow::bail!(tr::session_closed());
                }
                Ok(Event::TransferOutcome(outcome))
            };
            tokio::pin!(request);
            tokio::select! {
                _=stop.cancelled()=>{
                    job.cancel.cancel();
                    let _=request.await;
                    return;
                }
                result=&mut request=>result,
            }
        };
        tracing::info!(target:"rusterm", elapsed_ms=started.elapsed().as_millis() as u64, ok=result.is_ok(), "sftp_request");
        if job.cancel.is_cancelled() && !stop.is_cancelled()
            && let Some(waiting) = job.waiting
        {
            let _ = waiting.discard().await;
        }
        if resuming || (transferring && result.is_err()) {
            interrupted(journal, tx, true).await;
        }
        let event = match result {
            Ok(event) => event,
            Err(error) => {
                files = None;
                reader = None;
                if transferring && job.cancel.is_cancelled() {
                    Event::TransferCancelled
                } else {
                    Event::FileError(format!("{error:#}"))
                }
            }
        };
        if tx.send(event).await.is_err() {
            break;
        }
    }
}

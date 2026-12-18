mod local;
mod profiles;
mod remote;

use async_channel::{Receiver, Sender, bounded};
pub use profiles::{Profile, Profiles};
use rusterm_sftp_engine::Listing;
use rusterm_terminal::Input;
use std::path::PathBuf;
use tokio::{runtime::Handle, sync::oneshot};
use tokio_util::sync::CancellationToken;

pub enum Target {
    Local,
    Ssh {
        profile: Profile,
        secret: String,
        pin: Option<String>,
    },
}

pub enum FileAction {
    List,
    CreateDirectory(String),
    Upload(PathBuf),
    Download(String, PathBuf),
}

pub struct Job {
    pub directory: String,
    pub action: FileAction,
    pub cancel: CancellationToken,
}

pub enum Event {
    Verify(String, oneshot::Sender<()>),
    Ready,
    Output(Vec<u8>),
    Files(Listing),
    Progress(u64, u64),
    FileError(String),
    Closed(Option<String>),
}

pub struct Session {
    pub input: Sender<Input>,
    pub files: Sender<Job>,
    stop: CancellationToken,
}

impl Session {
    pub fn start(runtime: &Handle, target: Target) -> (Self, Receiver<Event>) {
        let (input, rx) = bounded(256);
        let (files, jobs) = bounded(1);
        let (tx, events) = bounded(64);
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        runtime.spawn(async move {
            let result = match target {
                Target::Local => local::run(rx, tx.clone(), cancel).await,
                Target::Ssh {
                    profile,
                    secret,
                    pin,
                } => remote::run(profile, secret, pin, rx, jobs, tx.clone(), cancel).await,
            };
            let _ = tx
                .send(Event::Closed(result.err().map(|e| format!("{e:#}"))))
                .await;
        });
        (Self { input, files, stop }, events)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.cancel();
        self.input.close();
        self.files.close();
    }
}

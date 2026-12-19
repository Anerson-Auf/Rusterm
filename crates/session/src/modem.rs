use crate::Session;
use anyhow::{Result, ensure};
use rusterm_ssh_engine::SshSession;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    fs::File,
    io::{AsyncWriteExt, BufReader, DuplexStream},
    sync::watch,
};
use tokio_util::sync::CancellationToken;

mod trzsz;
mod zmodem;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Zmodem,
    Trzsz,
}

const MAX_SIZE: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running { done: u64, total: u64 },
    Finished,
    Cancelled,
    Failed,
}

pub struct Job {
    stop: CancellationToken,
    pub status: watch::Receiver<Status>,
}

impl Job {
    pub fn cancel(&self) {
        self.stop.cancel();
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Progress {
    state: watch::Sender<Status>,
    last: std::sync::Mutex<Instant>,
}

impl Progress {
    fn new(state: watch::Sender<Status>) -> Self {
        Self {
            state,
            last: std::sync::Mutex::new(Instant::now()),
        }
    }

    fn update(&self, done: u64, total: u64) {
        let mut last = self.last.lock().unwrap();
        if done == total || last.elapsed() >= Duration::from_millis(100) {
            self.state.send_replace(Status::Running { done, total });
            *last = Instant::now();
        }
    }
}

pub struct Request {
    protocol: Protocol,
    command: String,
    local: PathBuf,
    name: String,
    direction: Direction,
}

impl Request {
    pub fn new(
        protocol: Protocol,
        direction: Direction,
        local: PathBuf,
        path: &str,
    ) -> Option<Self> {
        // Only a single quoted POSIX path is allowed in the remote command.
        let relative = path.strip_prefix('/').unwrap_or(path);
        if path.len() > 2048
            || !local.is_absolute()
            || relative.split('/').any(|p| {
                p.is_empty()
                    || p.len() > 255
                    || matches!(p, "." | "..")
                    || p.trim() != p
                    || p.starts_with('-')
                    || !p
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
            })
        {
            return None;
        }
        let (dir, name) = path.rsplit_once('/').unwrap_or((".", path));
        let folder = if dir.is_empty() {
            "/".into()
        } else if dir.starts_with('/') {
            dir.to_owned()
        } else {
            format!("./{dir}")
        };
        let (receiver, sender) = match protocol {
            Protocol::Zmodem => ("rz -b -p", "sz -b"),
            Protocol::Trzsz => ("trz -q -B 64K", "tsz -q -B 64K"),
        };
        let command = match direction {
            Direction::Upload => format!(
                "cd '{folder}' && test ! -e './{name}' && test ! -L './{name}' && exec {receiver}"
            ),
            Direction::Download => format!("cd '{folder}' && exec {sender} './{name}'"),
        };
        Some(Self {
            protocol,
            command,
            local,
            name: name.into(),
            direction,
        })
    }

    async fn transfer(
        &self,
        ssh: &SshSession,
        stop: CancellationToken,
        progress: &Progress,
    ) -> Result<()> {
        let mut staged = None;
        let mut file = match self.direction {
            Direction::Upload => {
                let meta = tokio::fs::symlink_metadata(&self.local).await?;
                ensure!(meta.is_file() && meta.len() <= MAX_SIZE, "Invalid source");
                File::open(&self.local).await?
            }
            Direction::Download => {
                ensure!(
                    !tokio::fs::try_exists(&self.local).await?,
                    "Destination exists"
                );
                let dir = self
                    .local
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("Missing folder"))?
                    .to_path_buf();
                let (temp, handle) = tokio::task::spawn_blocking(move || -> Result<_> {
                    let tmp = tempfile::NamedTempFile::new_in(dir)?;
                    let handle = tmp.reopen()?;
                    Ok((tmp, handle))
                })
                .await??;
                staged = Some(temp);
                File::from_std(handle)
            }
        };
        let (stream, bridge) = tokio::io::duplex(128 * 1024);
        let token = stop.child_token();
        let process = ssh.exchange(&self.command, bridge, token.clone());
        let client = async {
            let result = self.protocol(stream, &mut file, progress).await;
            if result.is_err() {
                token.cancel();
            }
            result
        };
        let (server, result) = tokio::join!(process, client);
        result?;
        server?;
        ensure!(!stop.is_cancelled(), "Cancelled");
        if let Some(temp) = staged {
            file.sync_all().await?;
            drop(file);
            let path = self.local.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                ensure!(!stop.is_cancelled(), "Cancelled");
                temp.persist_noclobber(path).map_err(|e| e.error)?;
                Ok(())
            })
            .await??;
        }
        Ok(())
    }

    async fn protocol(
        &self,
        stream: DuplexStream,
        file: &mut File,
        progress: &Progress,
    ) -> Result<()> {
        let mut wire = BufReader::new(stream);
        match self.direction {
            Direction::Upload => {
                let meta = file.metadata().await?;
                ensure!(meta.is_file() && meta.len() <= MAX_SIZE, "Invalid source");
                match self.protocol {
                    Protocol::Zmodem => {
                        zmodem::upload(&mut wire, &self.name, file, meta.len(), progress).await?
                    }
                    Protocol::Trzsz => {
                        trzsz::upload(&mut wire, &self.name, file, meta.len(), progress).await?
                    }
                }
            }
            Direction::Download => match self.protocol {
                Protocol::Zmodem => zmodem::download(&mut wire, &self.name, file, progress).await?,
                Protocol::Trzsz => trzsz::download(&mut wire, &self.name, file, progress).await?,
            },
        }
        wire.shutdown().await?;
        tokio::io::copy(&mut wire, &mut tokio::io::sink()).await?;
        Ok(())
    }
}

impl Session {
    pub fn transfer_file(&self, request: Request) -> Option<Job> {
        let link = self.forwarding.shell()?;
        let ssh = link.ssh.upgrade()?;
        if self.stop.is_cancelled() {
            return None;
        }
        let (send, status) = watch::channel(Status::Starting);
        let stop = self.stop.child_token();
        link.runtime.spawn(run(ssh, request, stop.clone(), send));
        Some(Job { status, stop })
    }
}

async fn run(
    ssh: Arc<SshSession>,
    request: Request,
    stop: CancellationToken,
    send: watch::Sender<Status>,
) {
    let progress = Progress::new(send.clone());
    let token = stop.child_token();
    let transfer = request.transfer(&ssh, token.clone(), &progress);
    tokio::pin!(transfer);
    let status = loop {
        tokio::select! {
            result=&mut transfer=>break if result.is_ok(){Status::Finished}else if stop.is_cancelled(){Status::Cancelled}else{Status::Failed},
            _=tokio::time::sleep(Duration::from_secs(30))=>{
                if progress.last.lock().unwrap().elapsed()>=Duration::from_secs(30){
                    token.cancel();
                    let _=transfer.await;
                    break Status::Failed;
                }
            }
        }
    };
    send.send_replace(status);
}

#[cfg(test)]
mod tests;

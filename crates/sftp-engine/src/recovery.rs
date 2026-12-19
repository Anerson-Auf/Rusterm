//! One record per interrupted single-file transfer. The verified SSH route owns the
//! directory. The part name is always derived from a locally generated UUID.
use super::{local, local_name};
use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
    time::SystemTime,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod queue;
mod resume;
pub use queue::{QueuedFile, Waiting};
#[cfg(test)]
mod tests;

const MAX_RECORD: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interrupted {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    queue: Option<String>,
    pub upload: bool,
    pub local: PathBuf,
    pub remote: String,
    pub total: u64,
    modified: SystemTime,
}

impl Interrupted {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn waiting(&self) -> bool {
        self.queue.is_some()
    }

    pub fn part_name(&self) -> String {
        format!(".rusterm-{}.part", self.id)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            Uuid::parse_str(&self.id)?.to_string() == self.id,
            tr::item_changed()
        );
        ensure!(local::absolute(&self.local), tr::local_root());
        if let Some(id) = &self.queue {
            ensure!(Uuid::parse_str(id)?.to_string() == *id, tr::invalid_file());
            ensure!(
                self.local.file_name().and_then(|s| s.to_str()) == self.remote.rsplit('/').next(),
                tr::invalid_file()
            );
        }
        local_name(
            self.local
                .file_name()
                .and_then(|n| n.to_str())
                .context(tr::invalid_file())?,
        )?;
        ensure!(
            self.remote.starts_with('/') && self.remote[1..].split('/').all(super::valid_name),
            tr::invalid_remote_path()
        );
        ensure!(
            self.local
                .to_str()
                .is_some_and(|s| !s.chars().any(char::is_control)),
            tr::invalid_local_name()
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub partial: Option<u64>,
    pub destination: Option<u64>,
    pub source_matches: bool,
}

impl Inspection {
    pub fn can_resume(self, transfer: &Interrupted) -> bool {
        self.source_matches
            && self.destination.is_none()
            && self.partial.is_some_and(|size| size <= transfer.total)
    }
}

#[derive(Clone)]
pub struct Journal {
    root: PathBuf,
    stop: CancellationToken,
}

// Keep the lock across both verification and publication. A second tab or
// process must not append to, forget, or offer the same live transfer.
pub(super) struct Pending {
    lock: queue::Lock,
    pub(super) entry: Interrupted,
    stop: CancellationToken,
}

impl Pending {
    pub(super) fn stopped(&self, cancel: &CancellationToken) -> bool {
        cancel.is_cancelled() && !self.stop.is_cancelled()
    }

    pub(super) async fn finish(self) -> Result<()> {
        self.lock.finish().await
    }
}

impl Journal {
    pub fn new(root: PathBuf, stop: CancellationToken) -> Self {
        Self { root, stop }
    }

    pub(super) fn disconnected(&self) -> bool {
        self.stop.is_cancelled()
    }

    pub(super) async fn begin(
        &self,
        upload: bool,
        local: PathBuf,
        remote: String,
        total: u64,
        modified: SystemTime,
    ) -> Result<Pending> {
        let journal = self.clone();
        tokio::task::spawn_blocking(move || {
            let entry = Interrupted {
                id: Uuid::new_v4().to_string(),
                queue: None,
                upload,
                local,
                remote,
                total,
                modified,
            };
            entry.validate()?;
            fs::create_dir_all(&journal.root)?;
            ensure!(
                local::metadata(&journal.root)?.is_dir(),
                tr::folder_changed()
            );
            let path = journal.root.join(format!("{}.json", entry.id));
            let mut file = tempfile::NamedTempFile::new_in(&journal.root)?;
            let bytes = serde_json::to_vec(&entry)?;
            ensure!(bytes.len() as u64 <= MAX_RECORD, tr::invalid_file());
            file.write_all(&bytes)?;
            file.as_file().sync_all()?;
            file.as_file().try_lock()?;
            let lock = file.persist_noclobber(&path)?;
            Ok(Pending {
                lock: queue::Lock::Single(lock, path),
                entry,
                stop: journal.stop,
            })
        })
        .await?
    }

    fn read(&self, path: PathBuf) -> Result<Pending> {
        let meta = local::metadata(&path)?;
        ensure!(
            meta.is_file() && meta.len() <= MAX_RECORD,
            tr::invalid_file()
        );
        let file = File::open(&path)?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!(tr::item_changed()))?;
        let mut bytes = vec![];
        (&file).take(MAX_RECORD + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == meta.len(), tr::item_changed());
        let entry: Interrupted =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!(tr::invalid_file()))?;
        entry.validate()?;
        ensure!(
            !entry.waiting() && path == self.root.join(format!("{}.json", entry.id)),
            tr::item_changed()
        );
        Ok(Pending {
            lock: queue::Lock::Single(file, path),
            entry,
            stop: self.stop.clone(),
        })
    }

    pub async fn list(&self) -> Result<Vec<Interrupted>> {
        let journal = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut rows = vec![];
            if !journal.root.try_exists()? {
                return Ok(rows);
            }
            ensure!(
                local::metadata(&journal.root)?.is_dir(),
                tr::folder_changed()
            );
            for item in fs::read_dir(&journal.root)? {
                let path = item?.path();
                if path.extension().is_some_and(|s| s == "queue") {
                    if let Ok(pending) = queue::list(path) {
                        rows.extend(pending);
                    }
                    continue;
                }
                if path.extension().is_some_and(|s| s == "json")
                    && let Ok(row) = journal.read(path)
                {
                    rows.push(row.entry);
                }
            }
            rows.sort_by(|a, b| a.id.cmp(&b.id));
            Ok(rows)
        })
        .await?
    }

    async fn acquire(&self, row: &Interrupted) -> Result<Pending> {
        row.validate()?;
        if row.waiting() {
            let root = self.root.clone();
            let stop = self.stop.clone();
            let row = row.clone();
            return tokio::task::spawn_blocking(move || queue::read(root, &row, stop)).await?;
        }
        let path = self.root.join(format!("{}.json", row.id));
        let journal = self.clone();
        let pending = tokio::task::spawn_blocking(move || journal.read(path)).await??;
        ensure!(&pending.entry == row, tr::item_changed());
        Ok(pending)
    }

    pub async fn forget(&self, row: &Interrupted) -> Result<()> {
        self.acquire(row).await?.finish().await
    }
}

use super::*;
use std::io::{Seek, SeekFrom};
use std::sync::Arc;

const LIMIT: usize = 100_000;
const MAX_PLAN: u64 = 64 * 1024 * 1024;

/// Metadata for a file that has not started yet. No credentials or commands.
#[derive(Clone, Debug)]
pub struct QueuedFile {
    pub upload: bool,
    pub local: PathBuf,
    pub remote: String,
    pub source: Option<(u64, SystemTime)>,
}

pub(super) struct Plan {
    path: PathBuf,
    file: File,
    rows: Vec<Interrupted>,
    remaining: usize,
}

impl Plan {
    fn create(root: &std::path::Path, items: Vec<QueuedFile>) -> Result<Option<Self>> {
        ensure!(items.len() <= LIMIT, tr::invalid_file());
        let id = Uuid::new_v4().to_string();
        let mut rows = Vec::new();
        let mut size = 0;
        for item in items {
            let source = if item.upload && item.source.is_none() {
                local::metadata(&item.local)
                    .ok()
                    .filter(|m| m.is_file())
                    .and_then(|m| Some((m.len(), m.modified().ok()?)))
            } else {
                item.source
            };
            let Some((total, modified)) = source else {
                continue;
            };
            let row = Interrupted {
                id: Uuid::new_v4().to_string(),
                queue: Some(id.clone()),
                upload: item.upload,
                local: item.local,
                remote: item.remote,
                total,
                modified,
            };
            if row.validate().is_err() {
                continue;
            }
            size += row.remote.len() + row.local.as_os_str().len() + 256;
            ensure!(size <= MAX_PLAN as usize, tr::invalid_file());
            rows.push(row);
        }
        if rows.is_empty() {
            return Ok(None);
        }
        fs::create_dir_all(root)?;
        ensure!(local::metadata(root)?.is_dir(), tr::folder_changed());
        let path = root.join(format!("{id}.queue"));
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        // One byte per row lets the worker mark a start without rewriting the remaining paths.
        tmp.write_all(&(rows.len() as u32).to_le_bytes())?;
        tmp.write_all(&vec![0; rows.len()])?;
        serde_json::to_writer(&mut tmp, &rows)?;
        ensure!(
            tmp.as_file().metadata()?.len() <= MAX_PLAN,
            tr::invalid_file()
        );
        tmp.as_file().sync_all()?;
        tmp.as_file().try_lock()?;
        let file = tmp.persist_noclobber(&path)?;
        Ok(Some(Self {
            path,
            file,
            remaining: rows.len(),
            rows,
        }))
    }

    fn open(path: PathBuf) -> Result<Self> {
        let meta = local::metadata(&path)?;
        ensure!(meta.is_file() && meta.len() <= MAX_PLAN, tr::invalid_file());
        let mut file = fs::OpenOptions::new().read(true).write(true).open(&path)?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!(tr::item_changed()))?;
        let mut count = [0; 4];
        file.read_exact(&mut count)?;
        let count = u32::from_le_bytes(count) as usize;
        ensure!((1..=LIMIT).contains(&count), tr::invalid_file());
        let mut done = vec![0; count];
        file.read_exact(&mut done)?;
        let mut bytes = vec![];
        (&file).take(MAX_PLAN + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() + count + 4 == meta.len() as usize,
            tr::item_changed()
        );
        let mut rows: Vec<Interrupted> = serde_json::from_slice(&bytes)?;
        ensure!(rows.len() == count, tr::item_changed());
        let mut remaining = 0;
        for (row, flag) in rows.iter_mut().zip(done) {
            row.validate()?;
            ensure!(
                row.queue.as_deref() == path.file_stem().and_then(|s| s.to_str()),
                tr::item_changed()
            );
            match flag {
                0 => remaining += 1,
                1 => row.id.clear(),
                _ => anyhow::bail!(tr::item_changed()),
            }
        }
        Ok(Self {
            path,
            file,
            rows,
            remaining,
        })
    }

    fn mark(&mut self, index: usize) -> Result<()> {
        ensure!(!self.rows[index].id.is_empty(), tr::item_changed());
        self.file.seek(SeekFrom::Start(4 + index as u64))?;
        self.file.write_all(&[1])?;
        self.rows[index].id.clear();
        self.remaining -= 1;
        if self.remaining == 0 {
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}

pub(super) fn list(path: PathBuf) -> Result<Vec<Interrupted>> {
    Ok(Plan::open(path)?
        .rows
        .into_iter()
        .filter(|r| !r.id.is_empty())
        .collect())
}

pub(super) fn read(root: PathBuf, row: &Interrupted, stop: CancellationToken) -> Result<Pending> {
    let queue = row.queue.as_ref().context(tr::item_changed())?;
    ensure!(
        Uuid::parse_str(queue)?.to_string() == *queue,
        tr::item_changed()
    );
    ensure!(local::metadata(&root)?.is_dir(), tr::folder_changed());
    let plan = Plan::open(root.join(format!("{queue}.queue")))?;
    let index = plan
        .rows
        .iter()
        .position(|r| r == row)
        .context(tr::item_changed())?;
    Ok(Pending {
        lock: Lock::Queue(plan, index),
        entry: row.clone(),
        stop,
    })
}

pub(super) enum Lock {
    Single(File, PathBuf),
    Queue(Plan, usize),
}

impl Lock {
    pub(super) async fn finish(self) -> Result<()> {
        match self {
            Self::Single(_lock, path) => tokio::fs::remove_file(path).await?,
            Self::Queue(mut plan, index) => {
                tokio::task::spawn_blocking(move || plan.mark(index)).await??
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct State {
    initial: Option<Vec<QueuedFile>>,
    plan: Option<Plan>,
    next: usize,
}

/// Shared by jobs in one queue. The final owner releases the recovery file lock.
#[derive(Clone, Default)]
pub struct Waiting(Arc<std::sync::Mutex<State>>);

impl Waiting {
    pub fn new(files: Vec<QueuedFile>) -> Self {
        Self(Arc::new(std::sync::Mutex::new(State {
            initial: Some(files),
            ..Default::default()
        })))
    }

    pub async fn advance(&self, journal: &Journal, name: String) -> Result<()> {
        let state = self.0.clone();
        let root = journal.root.clone();
        tokio::task::spawn_blocking(move || {
            let mut state = state
                .lock()
                .map_err(|_| anyhow::anyhow!(tr::item_changed()))?;
            if let Some(items) = state.initial.take() {
                state.plan = Plan::create(&root, items)?;
            }
            let State {
                plan: Some(plan),
                next,
                ..
            } = &mut *state
            else {
                return Ok(());
            };
            if let Some(i) = plan.rows[*next..].iter().position(|r| r.remote == name) {
                for j in *next..=*next + i {
                    if !plan.rows[j].id.is_empty() {
                        plan.mark(j)?;
                    }
                }
                *next += i + 1;
            }
            Ok(())
        })
        .await?
    }

    pub async fn remove(&self, remote: String) -> Result<()> {
        let state = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut state = state
                .lock()
                .map_err(|_| anyhow::anyhow!(tr::item_changed()))?;
            if let Some(items) = &mut state.initial {
                items.retain(|i| i.remote != remote);
            } else if let Some(plan) = &mut state.plan
                && let Some(i) = plan
                    .rows
                    .iter()
                    .position(|r| r.remote == remote && !r.id.is_empty())
            {
                plan.mark(i)?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }

    pub async fn discard(self) -> Result<()> {
        tokio::task::spawn_blocking(move || {
            let mut state = self
                .0
                .lock()
                .map_err(|_| anyhow::anyhow!(tr::item_changed()))?;
            state.initial = None;
            if let Some(plan) = state.plan.take().filter(|p| p.remaining > 0) {
                fs::remove_file(&plan.path)?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }
}

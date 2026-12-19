use super::*;
use std::{fs, path::PathBuf};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Clone, Debug)]
pub struct FolderCopy {
    pub direction: Direction,
    pub local: PathBuf,
    pub item: Entry,
}

struct Directory {
    relative: String,
    entry: Entry,
}

pub struct FolderPlan {
    direction: Direction,
    local: PathBuf,
    remote: String,
    folders: Vec<Directory>,
    files: Vec<(usize, Entry)>,
    omitted: usize,
    bytes: u64,
    names: usize,
}

fn active(cancel: &CancellationToken) -> Result<()> {
    ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
    Ok(())
}

impl FolderCopy {
    pub async fn scan(
        &self,
        session: &SshSession,
        remote: &str,
        cancel: &CancellationToken,
    ) -> Result<FolderPlan> {
        active(cancel)?;
        let mut plan = FolderPlan::new(self.clone(), remote)?;
        match self.direction {
            Direction::Upload => {
                let cancel = cancel.clone();
                tokio::task::spawn_blocking(move || plan.scan_local(&cancel)).await?
            }
            Direction::Download => {
                let reader = DirectoryReader::connect(session).await?;
                plan.scan_remote(&reader, cancel).await?;
                Ok(plan)
            }
        }
    }
}

impl FolderPlan {
    fn new(copy: FolderCopy, remote: &str) -> Result<Self> {
        ensure!(copy.item.directory, tr::item_changed());
        local_name(&copy.item.name)?;
        ensure!(
            remote == "/" || remote.starts_with('/') && remote[1..].split('/').all(valid_name),
            tr::invalid_remote_path()
        );
        Ok(Self {
            direction: copy.direction,
            local: copy.local,
            remote: remote.to_owned(),
            folders: vec![Directory {
                relative: String::new(),
                entry: copy.item,
            }],
            files: Vec::new(),
            bytes: 0,
            names: 0,
            omitted: 0,
        })
    }

    fn check_limits(&self) -> Result<()> {
        ensure!(
            self.folders.len() + self.files.len() + self.omitted <= 100_000
                && self.names <= 16 * 1024 * 1024,
            tr::tree_limit()
        );
        Ok(())
    }

    fn append(&mut self, parent: usize, entry: Entry) -> Result<()> {
        local_name(&entry.name)?;
        if entry.directory {
            let base = &self.folders[parent].relative;
            let relative = format!("{base}{}/", entry.name);
            ensure!(relative.matches('/').count() <= 64, tr::tree_limit());
            self.names += relative.len() + entry.name.len();
            self.folders.push(Directory { relative, entry });
        } else {
            self.bytes = self
                .bytes
                .checked_add(entry.size)
                .context(tr::tree_limit())?;
            self.names += entry.name.len();
            self.files.push((parent, entry));
        }
        self.check_limits()
    }

    fn scan_local(mut self, cancel: &CancellationToken) -> Result<Self> {
        let root = self.local.join(&self.folders[0].entry.name);
        let mut index = 0;
        while let Some(dir) = self.folders.get(index) {
            active(cancel)?;
            let path = root.join(&dir.relative);
            local::folder(&path)?;
            #[cfg(windows)]
            if let Some(stamp) = dir.entry.stamp {
                ensure!(
                    local::metadata(&path)?.created()? == stamp,
                    tr::folder_changed()
                );
            }
            for item in fs::read_dir(path)? {
                active(cancel)?;
                let item = item?;
                let meta = fs::symlink_metadata(item.path())?;
                if local::check_links(&meta).is_err() || !(meta.is_dir() || meta.is_file()) {
                    self.omitted += 1;
                    self.check_limits()?;
                    continue;
                }
                let name = item
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!(tr::invalid_local_name()))?;
                let stamp = if cfg!(windows) && meta.is_dir() {
                    meta.created()?
                } else {
                    meta.modified()?
                };
                self.append(
                    index,
                    Entry {
                        hidden: name.starts_with('.'),
                        name,
                        stamp: Some(stamp),
                        size: meta.len(),
                        directory: meta.is_dir(),
                    },
                )?;
            }
            index += 1;
        }
        Ok(self)
    }

    async fn scan_remote(
        &mut self,
        reader: &DirectoryReader,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let root = join(&self.remote, &self.folders[0].entry.name)?;
        let mut index = 0;
        while let Some(dir) = self.folders.get(index) {
            active(cancel)?;
            let path = remote_folder(&root, &dir.relative);
            let listing = reader.tree_entries(&path, &dir.entry, cancel).await?;
            self.omitted += listing.skipped;
            self.check_limits()?;
            for item in listing.entries {
                active(cancel)?;
                self.append(index, item)?;
            }
            index += 1;
        }
        Ok(())
    }
}

fn remote_folder(root: &str, relative: &str) -> String {
    if relative.is_empty() {
        root.to_string()
    } else {
        format!("{root}/{}", relative.trim_end_matches('/'))
    }
}

struct FolderProgress<'a, M> {
    progress: &'a mut M,
    offset: u64,
    total: u64,
}

impl<M: Monitor + Send> Monitor for FolderProgress<'_, M> {
    fn journal(&self) -> Option<&recovery::Journal> {
        self.progress.journal()
    }

    fn report(&mut self, done: u64, _: u64) {
        self.progress
            .report(self.offset.saturating_add(done), self.total)
    }
    fn pause_requested(&self) -> bool {
        self.progress.pause_requested()
    }
    async fn wait(&mut self, done: u64, _: u64) -> Result<()> {
        self.progress
            .wait(self.offset.saturating_add(done), self.total)
            .await
    }
}

async fn create_local(path: PathBuf) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        local::folder(path.parent().context(tr::invalid_local_name())?)?;
        fs::create_dir(&path)?;
        local::folder(&path)
    })
    .await?
}

impl Files {
    pub async fn copy_folder(
        &self,
        plan: FolderPlan,
        cancel: &CancellationToken,
        policy: Conflict,
        mut progress: impl Monitor + Send,
    ) -> Result<CopyOutcome> {
        active(cancel)?;
        let upload = plan.direction == Direction::Upload;
        let original = &plan.folders[0].entry.name;
        self.checked_folder(&plan.remote).await?;
        let root = if upload {
            let parent = &plan.remote;
            policy
                .choose(original, true, cancel, |name| async move {
                    self.remote_occupied(&join(parent, &name)?).await
                })
                .await?
        } else {
            let local = plan.local.clone();
            tokio::task::spawn_blocking(move || local::folder(&local)).await??;
            policy
                .choose(original, true, cancel, |name| {
                    conflict::local_occupied(plan.local.join(name))
                })
                .await?
        };
        let Some(chosen) = root.destination(original) else {
            return Ok(CopyOutcome::Skipped);
        };
        local_name(chosen)?;
        let local = plan.local.join(if upload { original } else { chosen });
        let remote = join(&plan.remote, if upload { chosen } else { original })?;
        for dir in &plan.folders {
            active(cancel)?;
            if upload {
                let path = remote_folder(&remote, &dir.relative);
                let (parent, name) = path.rsplit_once('/').context(tr::invalid_remote_path())?;
                let parent = if parent.is_empty() { "/" } else { parent };
                self.change(parent, &Change::NewFolder(name.to_string()), cancel)
                    .await?;
            } else {
                create_local(local.join(&dir.relative)).await?;
            }
        }
        progress.report(0, plan.bytes);
        let mut offset = 0;
        let journal = progress.journal().cloned();
        let waiting = if journal.is_some() && plan.files.len() > 1 {
            let items = plan
                .files
                .iter()
                .skip(1)
                .filter_map(|(index, item)| {
                    let relative = &plan.folders[*index].relative;
                    Some(recovery::QueuedFile {
                        upload,
                        local: local.join(relative).join(&item.name),
                        remote: join(&remote_folder(&remote, relative), &item.name).ok()?,
                        source: Some((item.size, item.stamp?)),
                    })
                })
                .collect();
            Some(recovery::Waiting::new(items))
        } else {
            None
        };
        let run = async {
            for (index, item) in &plan.files {
                active(cancel)?;
                let relative = &plan.folders[*index].relative;
                let here = local.join(relative);
                let there = remote_folder(&remote, relative);
                if let (Some(waiting), Some(journal)) = (&waiting, progress.journal()) {
                    waiting.advance(journal, join(&there, &item.name)?).await?;
                }
                let report = FolderProgress {
                    progress: &mut progress,
                    offset,
                    total: plan.bytes,
                };
                if upload {
                    let source = UploadSource::from_scan(
                        here.join(&item.name),
                        item.size,
                        item.stamp.context(tr::item_changed())?,
                    );
                    self.upload(&there, &source, cancel, Conflict::Stop, report)
                        .await?;
                } else {
                    self.checked_folder(&there).await?;
                    self.check_item(&join(&there, &item.name)?, item).await?;
                    self.download(&there, &item.name, &here, cancel, Conflict::Stop, report)
                        .await?;
                }
                offset += item.size;
            }
            Ok::<_, anyhow::Error>(())
        };
        let result = run.await;
        if cancel.is_cancelled()
            && journal.as_ref().is_some_and(|j| !j.disconnected())
            && let Some(waiting) = waiting
        {
            waiting.discard().await?;
        }
        result?;
        Ok(CopyOutcome::Folder {
            name: chosen.to_owned(),
            files: plan.files.len(),
            omitted: plan.omitted,
        })
    }
}

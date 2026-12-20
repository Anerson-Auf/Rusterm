use super::{Inspection, Interrupted, Journal, local};
use crate::{CopyOutcome, Files, Monitor, UploadSource, conflict, join, transfer};
use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::error::Error,
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use rusterm_i18n as tr;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
};
use tokio_util::sync::CancellationToken;

fn metadata(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            local::check_links(&meta)?;
            ensure!(meta.is_file(), tr::regular_file());
            Ok(Some(meta))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Interrupted {
    fn remote_dir(&self) -> &str {
        match self.remote.rsplit_once('/') {
            Some((dir, _)) if !dir.is_empty() => dir,
            _ => "/",
        }
    }

    fn local_part(&self) -> PathBuf {
        self.local.with_file_name(self.part_name())
    }

    fn remote_part(&self) -> Result<String> {
        join(self.remote_dir(), &self.part_name())
    }

    fn matches_remote(&self, meta: &FileAttributes) -> bool {
        meta.file_type().is_file()
            && meta.size == Some(self.total)
            && meta.modified().ok() == Some(self.modified)
    }

    async fn local_source(&self) -> Result<File> {
        UploadSource::from_scan(self.local.clone(), self.total, self.modified)
            .open_file()
            .await
    }

    async fn open_partial(&self, length: u64) -> Result<File> {
        let path = self.local_part();
        tokio::task::spawn_blocking(move || {
            let before = local::metadata(&path)?;
            let mut opts = std::fs::OpenOptions::new();
            opts.read(true).write(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt as _;
                opts.custom_flags(0x0020_0000).share_mode(1);
            }
            let file = opts.open(&path)?;
            let meta = file.metadata()?;
            local::check_links(&meta)?;
            ensure!(
                meta.is_file()
                    && meta.len() == length
                    && before.len() == length
                    && meta.modified()? == before.modified()?,
                tr::item_changed()
            );
            Ok(File::from_std(file))
        })
        .await?
    }
}

// Read from the same handles used for the rest of the copy. A matching length
// or timestamp alone does not establish that the saved prefix belongs to it.
async fn verify_prefix(
    source: &mut (impl AsyncRead + Unpin),
    part: &mut (impl AsyncRead + Unpin),
    mut remaining: u64,
) -> Result<()> {
    let mut a = vec![0; 65536];
    let mut b = vec![0; a.len()];
    while remaining > 0 {
        let n = remaining.min(a.len() as u64) as usize;
        tokio::try_join!(source.read_exact(&mut a[..n]), part.read_exact(&mut b[..n]))?;
        ensure!(a[..n] == b[..n], tr::partial_mismatch());
        remaining -= n as u64;
    }
    Ok(())
}

impl Files {
    async fn remote_file(&self, path: &str) -> Result<Option<FileAttributes>> {
        match self.0.symlink_metadata(path).await {
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(error) => Err(error.into()),
            Ok(attrs) => {
                ensure!(
                    attrs.file_type().is_file() && attrs.size.is_some(),
                    tr::regular_file()
                );
                Ok(Some(attrs))
            }
        }
    }

    async fn inspect_files(&self, item: &Interrupted) -> Result<Inspection> {
        self.checked_folder(item.remote_dir()).await?;
        let row = item.clone();
        let (local, part) = tokio::task::spawn_blocking(move || {
            local::folder(row.local.parent().context(tr::invalid_file())?)?;
            let local = metadata(&row.local)?;
            let part = if row.upload || row.waiting() {
                None
            } else {
                metadata(&row.local_part())?
            };
            Ok::<_, anyhow::Error>((local, part))
        })
        .await??;
        let remote = self.remote_file(&item.remote).await?;
        Ok(if item.upload {
            Inspection {
                source_matches: local.is_some_and(|m| {
                    m.len() == item.total && m.modified().ok() == Some(item.modified)
                }),
                partial: if item.waiting() {
                    Some(0)
                } else {
                    self.remote_file(&item.remote_part()?)
                        .await?
                        .and_then(|m| m.size)
                },
                destination: remote.and_then(|m| m.size),
            }
        } else {
            Inspection {
                source_matches: remote.is_some_and(|m| item.matches_remote(&m)),
                partial: if item.waiting() {
                    Some(0)
                } else {
                    part.map(|m| m.len())
                },
                destination: local.map(|m| m.len()),
            }
        })
    }

    pub async fn inspect(&self, journal: &Journal, item: &Interrupted) -> Result<Inspection> {
        let pending = journal.acquire(item).await?;
        self.inspect_files(&pending.entry).await
    }

    pub async fn resume(
        &self,
        journal: &Journal,
        item: &Interrupted,
        cancel: &CancellationToken,
        monitor: impl Monitor,
    ) -> Result<CopyOutcome> {
        let pending = journal.acquire(item).await?;
        if item.waiting() {
            ensure!(
                self.inspect_files(item).await?.can_resume(item),
                tr::item_changed()
            );
            let directory = item.remote_dir();
            let name = item.remote.rsplit('/').next().context(tr::invalid_file())?;
            let result = if item.upload {
                let source = UploadSource::from_scan(item.local.clone(), item.total, item.modified);
                self.upload(directory, &source, cancel, crate::Conflict::Stop, monitor)
                    .await?
            } else {
                let local = item.local.parent().context(tr::invalid_file())?;
                self.download(
                    directory,
                    name,
                    local,
                    cancel,
                    crate::Conflict::Stop,
                    monitor,
                )
                .await?
            };
            pending.finish().await?;
            return Ok(result);
        }
        let resume = async {
            let inspection = self.inspect_files(item).await?;
            ensure!(inspection.can_resume(item), tr::item_changed());
            let offset = inspection.partial.context(tr::item_changed())?;
            if item.upload {
                self.resume_upload(item, offset, cancel, monitor).await
            } else {
                self.resume_download(item, offset, cancel, monitor).await
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!(tr::transfer_cancelled()),
            result = resume => result?,
        }
        pending.finish().await?;
        Ok(CopyOutcome::Copied)
    }

    async fn resume_upload(
        &self,
        item: &Interrupted,
        offset: u64,
        cancel: &CancellationToken,
        monitor: impl Monitor,
    ) -> Result<()> {
        let temp = item.remote_part()?;
        let mut input = item.local_source().await?;
        let mut output = self
            .0
            .open_with_flags(temp.as_str(), OpenFlags::READ | OpenFlags::WRITE)
            .await?;
        let attrs = output.metadata().await?;
        ensure!(
            attrs.file_type().is_file() && attrs.size == Some(offset),
            tr::item_changed()
        );
        verify_prefix(&mut input, &mut output, offset).await?;
        ensure!(
            output.metadata().await?.size == Some(offset),
            tr::item_changed()
        );
        transfer(
            &mut input,
            &mut output,
            offset..item.total,
            cancel,
            monitor,
            || async {
                item.local_source().await?;
                self.require_free_name(&item.remote).await
            },
        )
        .await?;
        output.shutdown().await?;
        item.local_source().await?;
        let current = input.metadata().await?;
        ensure!(
            current.len() == item.total && current.modified()? == item.modified,
            tr::item_changed()
        );
        self.checked_folder(item.remote_dir()).await?;
        ensure!(
            self.remote_file(&temp).await?.and_then(|m| m.size) == Some(item.total),
            tr::item_changed()
        );
        self.require_free_name(&item.remote).await?;
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        self.0.rename(temp.as_str(), item.remote.as_str()).await?;
        Ok(())
    }

    async fn resume_download(
        &self,
        item: &Interrupted,
        offset: u64,
        cancel: &CancellationToken,
        monitor: impl Monitor,
    ) -> Result<()> {
        let mut input = self.0.open(item.remote.as_str()).await?;
        ensure!(
            item.matches_remote(&input.metadata().await?),
            tr::item_changed()
        );
        let mut output = item.open_partial(offset).await?;
        verify_prefix(&mut input, &mut output, offset).await?;
        let recheck = || async {
            let named = self.0.symlink_metadata(item.remote.as_str()).await?;
            ensure!(item.matches_remote(&named), tr::item_changed());
            ensure!(
                !conflict::local_occupied(item.local.clone()).await?,
                tr::file_exists()
            );
            Ok(())
        };
        transfer(
            &mut input,
            crate::local_writer::download(&mut output, item.total - offset),
            offset..item.total,
            cancel,
            monitor,
            recheck,
        )
        .await?;
        output.sync_all().await?;
        ensure!(
            output.metadata().await?.len() == item.total,
            tr::item_changed()
        );
        drop(output);
        ensure!(
            item.matches_remote(&input.metadata().await?),
            tr::item_changed()
        );
        recheck().await?;
        let path = item.local_part();
        let mut temp = tempfile::TempPath::try_from_path(&path)?;
        temp.disable_cleanup(true);
        local::folder(path.parent().context(tr::invalid_file())?)?;
        ensure!(
            local::metadata(&path)?.len() == item.total,
            tr::item_changed()
        );
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        temp.persist_noclobber(&item.local)
            .context(tr::save_download())?;
        Ok(())
    }
}

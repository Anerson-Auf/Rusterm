use super::{Entry, Listing};
use anyhow::{Result, ensure};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{SftpHandle, StatusCode},
};
use rusterm_i18n as tr;
use rusterm_ssh_engine::SshSession;
use std::time::{Duration, Instant};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

pub struct DirectoryReader(pub(super) RawSftpSession);

impl DirectoryReader {
    pub async fn connect(session: &SshSession) -> Result<Self> {
        let raw = RawSftpSession::new(session.open_sftp().await?);
        timeout(Duration::from_secs(15), raw.init()).await??;
        Ok(Self(raw))
    }

    pub async fn list(
        &self,
        directory: &str,
        cancel: &CancellationToken,
        publish: impl FnMut(&str, &[Entry]),
    ) -> Result<Listing> {
        self.read(directory, cancel, publish, None).await
    }

    pub(super) async fn tree_entries(
        &self,
        directory: &str,
        expected: &Entry,
        cancel: &CancellationToken,
    ) -> Result<Listing> {
        self.read(directory, cancel, |_, _| {}, Some(expected))
            .await
    }

    async fn read(
        &self,
        directory: &str,
        cancel: &CancellationToken,
        mut publish: impl FnMut(&str, &[Entry]),
        expected: Option<&Entry>,
    ) -> Result<Listing> {
        let resolved = tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!(tr::folder_stopped()),
            reply = self.0.realpath(directory) => reply?,
        };
        let path = resolved
            .files
            .first()
            .ok_or_else(|| anyhow::anyhow!(tr::invalid_remote_path()))?
            .filename
            .to_str()?;
        ensure!(
            path.starts_with('/') && !path.chars().any(char::is_control),
            tr::invalid_remote_path()
        );
        ensure!(!cancel.is_cancelled(), tr::folder_stopped());
        if let Some(expected) = expected {
            ensure!(path == directory, tr::folder_changed());
            let attrs = self.0.lstat(path).await?.attrs;
            ensure!(
                attrs.file_type().is_dir()
                    && expected
                        .stamp
                        .is_none_or(|stamp| attrs.modified().ok() == Some(stamp)),
                tr::folder_changed()
            );
        }
        let handle = self.0.opendir(path).await?.handle;
        let mut list = Listing {
            path: path.to_owned(),
            entries: Vec::new(),
            skipped: 0,
        };
        let read = self.pages(&handle, cancel, &mut list, &mut publish).await;
        let close = self.0.close(handle).await;
        read?;
        close?;
        ensure!(!cancel.is_cancelled(), tr::folder_stopped());
        if list.entries.len() > 4096 {
            list.entries = tokio::task::spawn_blocking(move || {
                let mut entries = list.entries;
                entries.sort_unstable_by(Entry::by_name);
                entries
            })
            .await?;
        } else {
            list.entries.sort_unstable_by(Entry::by_name);
        }
        ensure!(!cancel.is_cancelled(), tr::folder_stopped());
        Ok(list)
    }

    async fn pages(
        &self,
        handle: &SftpHandle,
        cancel: &CancellationToken,
        list: &mut Listing,
        publish: &mut impl FnMut(&str, &[Entry]),
    ) -> Result<()> {
        let mut sent = 0;
        let mut last = Instant::now();
        let mut size = 0;
        loop {
            let response = tokio::select! {
                biased;
                _ = cancel.cancelled() => anyhow::bail!(tr::folder_stopped()),
                response = self.0.readdir(handle.clone()) => response,
            };
            let batch = match response {
                Err(Error::Status(status)) if status.status_code == StatusCode::Eof => {
                    return Ok(());
                }
                other => other?,
            };
            ensure!(!batch.files.is_empty(), tr::folder_empty_packet());
            for file in batch.files {
                size += size_of::<Entry>() + file.filename.as_bytes().len();
                ensure!(size <= 64 * 1024 * 1024, tr::folder_too_large());
                list.append(file.filename, file.attrs);
            }
            // The first reply can be painted immediately. Coalesce later packets for the UI.
            if list.entries.len() > sent
                && (sent == 0
                    || last.elapsed() >= Duration::from_millis(50)
                    || list.entries.len() - sent >= 4096)
            {
                publish(&list.path, &list.entries[sent..]);
                sent = list.entries.len();
                last = Instant::now();
            }
        }
    }
}

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, SftpString, StatusCode},
};
use rusterm_i18n as tr;
use rusterm_ssh_engine::SshSession;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

mod change;
mod conflict;
pub use conflict::{Conflict, CopyOutcome};
mod directory;
mod download;
pub mod editor;
pub mod local;
mod local_writer;
mod properties;
pub use properties::Properties;
pub mod recovery;
mod relay;
mod tree;
pub use change::{Change, local_name};
pub use directory::DirectoryReader;
pub use local::UploadSource;
pub use tree::{Direction, FolderCopy, FolderPlan};

pub struct Files(SftpSession);

impl From<SftpSession> for Files {
    fn from(session: SftpSession) -> Self {
        Self(session)
    }
}

pub trait Monitor {
    fn report(&mut self, done: u64, total: u64);

    fn journal(&self) -> Option<&recovery::Journal> {
        None
    }

    fn pause_requested(&self) -> bool {
        false
    }
    fn wait(&mut self, _done: u64, _total: u64) -> impl Future<Output = Result<()>> + Send {
        std::future::ready(Ok(()))
    }
}

impl<F: FnMut(u64, u64)> Monitor for F {
    fn report(&mut self, done: u64, total: u64) {
        self(done, total)
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub hidden: bool,
    /// Last write, or the creation time for a local Windows directory.
    pub stamp: Option<std::time::SystemTime>,
    pub directory: bool,
    pub size: u64,
}

impl Entry {
    /// Directories first, then files, each group ordered by name.
    pub fn by_name(&self, other: &Self) -> std::cmp::Ordering {
        other
            .directory
            .cmp(&self.directory)
            .then_with(|| self.name.cmp(&other.name))
    }
}

pub struct Listing {
    pub path: String,
    pub entries: Vec<Entry>,
    pub skipped: usize,
}

impl Listing {
    fn append(&mut self, filename: SftpString, attrs: FileAttributes) {
        if filename == "." || filename == ".." {
            return;
        }
        let kind = attrs.file_type();
        let Ok(name) = String::from_utf8(filename.into_bytes()) else {
            self.skipped += 1;
            return;
        };
        if !valid_name(&name) || !(kind.is_dir() || kind.is_file()) {
            self.skipped += 1;
            return;
        }
        self.entries.push(Entry {
            hidden: name.starts_with('.'),
            stamp: attrs.modified().ok(),
            name,
            directory: kind.is_dir(),
            size: attrs.len(),
        });
    }
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', '\0'])
        && !name.chars().any(char::is_control)
}

pub fn join(directory: &str, name: &str) -> Result<String> {
    ensure!(valid_name(name), tr::invalid_file());
    Ok(format!("{}/{name}", directory.trim_end_matches('/')))
}

fn safe_local_name(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    ensure!(
        !name.contains([':', '*', '?', '"', '<', '>', '|'])
            && !name.ends_with([' ', '.'])
            && !matches!(
                stem.as_str(),
                "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
            )
            && !["COM", "LPT"]
                .iter()
                .any(|prefix| stem
                    .strip_prefix(prefix)
                    .is_some_and(|s| s.chars().count() == 1 && s.chars().all(char::is_numeric))),
        tr::invalid_local_name()
    );
    Ok(())
}

impl Files {
    pub async fn connect(session: &SshSession) -> Result<Self> {
        Self::open(session, Default::default()).await
    }

    /// Allow up to 1 MiB of write packets when no shell shares this connection.
    pub async fn connect_dedicated(session: &SshSession) -> Result<Self> {
        let config = russh_sftp::client::Config {
            max_concurrent_writes: 32,
            ..Default::default()
        };
        Self::open(session, config).await
    }

    async fn open(session: &SshSession, config: russh_sftp::client::Config) -> Result<Self> {
        let stream = session.open_sftp().await?;
        Ok(Self(
            timeout(
                Duration::from_secs(15),
                SftpSession::new_with_config(stream, config),
            )
            .await??,
        ))
    }

    pub async fn list(&self, directory: &str) -> Result<Listing> {
        let path = self.0.canonicalize(directory).await?.to_str()?.to_owned();
        ensure!(
            path.starts_with('/') && !path.chars().any(char::is_control),
            tr::invalid_remote_path()
        );
        let mut list = Listing {
            path,
            entries: Vec::new(),
            skipped: 0,
        };
        for item in self.0.read_dir(list.path.as_str()).await? {
            list.append(item.file_name(), item.metadata());
        }
        list.entries.sort_unstable_by(Entry::by_name);
        Ok(list)
    }

    pub async fn download(
        &self,
        directory: &str,
        name: &str,
        destination: &Path,
        cancel: &CancellationToken,
        policy: Conflict,
        progress: impl Monitor,
    ) -> Result<CopyOutcome> {
        let remote = join(directory, name)?;
        safe_local_name(name)?;
        let folder = destination.to_owned();
        tokio::task::spawn_blocking(move || local::folder(&folder)).await??;
        let outcome = policy
            .resolve(name, cancel, |candidate| {
                conflict::local_occupied(destination.join(candidate))
            })
            .await?;
        let Some(chosen) = outcome.destination(name) else {
            return Ok(outcome);
        };
        safe_local_name(chosen)?;
        let target = destination.join(chosen);
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        let mut input = self.0.open(remote.as_str()).await?;
        let initial = input.metadata().await?;
        let size = initial.len();
        let pending = match (progress.journal(), initial.size, initial.modified()) {
            (Some(journal), Some(total), Ok(stamp)) => Some(
                journal
                    .begin(false, target.clone(), remote.clone(), total, stamp)
                    .await?,
            ),
            _ => None,
        };
        let part = pending.as_ref().map(|record| record.entry.part_name());
        let (file, temp) = match download::create(destination, part, cancel).await {
            Ok(temp) => temp.into_parts(),
            Err(error) => {
                if let Some(record) = pending {
                    record.finish().await?;
                }
                return Err(error);
            }
        };
        let mut output = File::from_std(file);
        let matches = |attrs: &FileAttributes| {
            initial.size.is_some()
                && initial.mtime.is_some()
                && attrs.size == initial.size
                && attrs.mtime == initial.mtime
        };
        let result = transfer_blocks::<DOWNLOAD_BLOCK, _>(
            &mut input,
            local_writer::download(&mut output, size),
            0..size,
            cancel,
            progress,
            || async {
                let named = self.0.symlink_metadata(remote.as_str()).await?;
                ensure!(
                    named.file_type().is_file() && matches(&named),
                    tr::item_changed()
                );
                ensure!(
                    !conflict::local_occupied(target.clone()).await?,
                    tr::file_exists()
                );
                Ok(())
            },
        )
        .await;
        if let Some(record) = pending.as_ref()
            && record.stopped(cancel)
        {
            tokio::task::spawn_blocking(move || {
                drop(output);
                temp.close()
            })
            .await??;
            pending.unwrap().finish().await?;
            bail!(tr::transfer_cancelled());
        }
        let saved = async {
            if result? || pending.is_some() {
                ensure!(matches(&input.metadata().await?), tr::item_changed());
            }
            output.sync_all().await?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if let Err(error) = saved {
            tokio::task::spawn_blocking(move || drop((output, temp))).await?;
            return Err(error);
        }
        download::publish(output, temp, target, size, cancel).await?;
        if let Some(record) = pending {
            record.finish().await?;
        }
        Ok(outcome)
    }

    async fn remote_occupied(&self, path: &str) -> Result<bool> {
        // LSTAT also detects dangling symlinks. Permission errors do not imply absence.
        match self.0.symlink_metadata(path).await {
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(false),
            Err(error) => Err(error.into()),
            Ok(_) => Ok(true),
        }
    }

    async fn require_free_name(&self, path: &str) -> Result<()> {
        ensure!(!self.remote_occupied(path).await?, tr::file_exists());
        Ok(())
    }

    pub async fn upload(
        &self,
        directory: &str,
        local: &UploadSource,
        cancel: &CancellationToken,
        policy: Conflict,
        progress: impl Monitor,
    ) -> Result<CopyOutcome> {
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        let name = local.name()?;
        self.checked_folder(directory).await?;
        let outcome = policy
            .resolve(name, cancel, |candidate| async move {
                self.remote_occupied(&join(directory, &candidate)?).await
            })
            .await?;
        let Some(chosen) = outcome.destination(name) else {
            return Ok(outcome);
        };
        let target = join(directory, chosen)?;
        let (mut input, metadata) = local.open_file().await?;
        let pending = if let Some(journal) = progress.journal() {
            Some(
                journal
                    .begin(
                        true,
                        local.path().to_owned(),
                        target.clone(),
                        metadata.len(),
                        metadata.modified()?,
                    )
                    .await?,
            )
        } else {
            None
        };
        let part = pending
            .as_ref()
            .map(|r| r.entry.part_name())
            .unwrap_or_else(|| format!(".rusterm-{}.part", uuid::Uuid::new_v4()));
        let temp = join(directory, &part)?;
        let mut output = match self
            .0
            .open_with_flags(
                temp.as_str(),
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            )
            .await
        {
            Ok(file) => file,
            Err(error) => {
                if let Some(record) = pending {
                    record.finish().await?;
                }
                return Err(error.into());
            }
        };
        let result = async {
            transfer(
                local::upload_reader(&mut input, metadata.len()),
                &mut output,
                0..metadata.len(),
                cancel,
                progress,
                || async {
                    let (_, named) = local.open_file().await?;
                    ensure!(
                        named.len() == metadata.len()
                            && named.modified()? == metadata.modified()?,
                        tr::item_changed()
                    );
                    self.require_free_name(&target).await?;
                    Ok(())
                },
            )
            .await?;
            output.shutdown().await?;
            let current = input.metadata().await?;
            ensure!(
                metadata.len() == current.len() && metadata.modified()? == current.modified()?,
                tr::item_changed()
            );
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            self.require_free_name(&target).await?;
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            // Use standard SFTP RENAME. The POSIX extension can replace an existing target.
            self.0.rename(temp.as_str(), target).await?;
            Ok(outcome)
        }
        .await;
        drop(output);
        if let Some(record) = pending {
            if result.is_ok() || (record.stopped(cancel) && self.0.remove_file(temp).await.is_ok())
            {
                record.finish().await?;
            }
        } else if result.is_err() {
            let _ = self.0.remove_file(temp).await;
        }
        result
    }
}

const DOWNLOAD_BLOCK: usize = 64 * 1024;
// Two standard SFTP packets must also fit their WRITE headers and handles.
// A full 64 KiB payload would need a third request and acknowledgement.
const UPLOAD_BLOCK: usize = 63 * 1024;

async fn transfer<F: Future<Output = Result<()>>>(
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin,
    range: std::ops::Range<u64>,
    cancel: &CancellationToken,
    progress: impl Monitor,
    recheck: impl FnMut() -> F,
) -> Result<bool> {
    transfer_blocks::<UPLOAD_BLOCK, _>(input, output, range, cancel, progress, recheck).await
}

async fn transfer_blocks<const BLOCK: usize, F: Future<Output = Result<()>>>(
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
    range: std::ops::Range<u64>,
    cancel: &CancellationToken,
    mut progress: impl Monitor,
    mut recheck: impl FnMut() -> F,
) -> Result<bool> {
    let mut resumed = false;
    let mut buffer = vec![0; BLOCK];
    let (mut count, total) = (range.start, range.end);
    let mut blocks = 0;
    let mut last = Instant::now();
    let mut turn = last;
    progress.report(count, total);
    tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!(tr::transfer_cancelled()),
        result = async {
            loop {
                while count < total && progress.pause_requested() {
                    output.flush().await?;
                    progress.wait(count, total).await?;
                    recheck().await?;
                    resumed = true;
                    last = Instant::now();
                    progress.report(count, total);
                }
                let n = input.read(&mut buffer).await?;
                if n == 0 { break; }
                count += n as u64;
                ensure!(count <= total, tr::source_grew());
                output.write_all(&buffer[..n]).await?;
                // A ready block can still take time under CPU pressure. Let the
                // shell and cancellation run before starting another expensive block.
                blocks += 1;
                let now = Instant::now();
                if now.duration_since(last) >= Duration::from_millis(100) {
                    progress.report(count, total);
                    last = now;
                }
                let yield_due = blocks == 8 || now.duration_since(turn) >= Duration::from_millis(2);
                if count < total && yield_due {
                    blocks = 0;
                    tokio::task::yield_now().await;
                    turn = Instant::now();
                }
            }
            ensure!(count == total, tr::incomplete_transfer());
            output.flush().await?;
            progress.report(count, total);
            Ok(resumed)
        } => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_path_components_and_devices() {
        for name in ["..", ".", "", "a/b", r"a\b", "a\nb"] {
            assert!(join("/", name).is_err());
        }
        for name in ["nul.txt", "COM1", "f:stream", "a."] {
            assert!(safe_local_name(name).is_err());
        }
        assert_eq!(join("/", "данные.txt").unwrap(), "/данные.txt");
    }

    #[tokio::test]
    async fn a_slow_ready_block_gives_the_shell_a_turn_before_the_next_read() {
        struct SlowFirstRead(u8);
        impl AsyncRead for SlowFirstRead {
            fn poll_read(
                mut self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
                buf: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<std::io::Result<()>> {
                if self.0 == 0 {
                    std::thread::sleep(Duration::from_millis(4));
                }
                if self.0 < 3 {
                    self.0 += 1;
                    buf.put_slice(&[self.0]);
                }
                std::task::Poll::Ready(Ok(()))
            }
        }

        let cancel = CancellationToken::new();
        let mut dst = Vec::new();
        {
            let copy = transfer_blocks::<1, _>(
                SlowFirstRead(0),
                &mut dst,
                0..3,
                &cancel,
                |_, _| {},
                || async { Ok(()) },
            );
            tokio::pin!(copy);
            tokio::select! {
                biased;
                _ = &mut copy => panic!("a second block ran before the shell"),
                _ = std::future::ready(()) => cancel.cancel(),
            }
            assert_eq!(
                copy.await.unwrap_err().to_string(),
                tr::transfer_cancelled()
            );
        }
        assert_eq!(dst, [1]);
    }

    #[tokio::test]
    async fn a_ready_copy_yields_before_it_can_starve_cancellation() {
        let bytes = vec![0x5a; 1024 * 1024];
        let mut dst = Vec::new();
        let cancel = CancellationToken::new();
        {
            let copy = transfer(
                &bytes[..],
                &mut dst,
                0..bytes.len() as u64,
                &cancel,
                |_, _| {},
                || async { Ok(()) },
            );
            tokio::pin!(copy);
            tokio::select! {
                biased;
                _ = &mut copy => panic!("copy finished in one poll"),
                _ = std::future::ready(()) => cancel.cancel(),
            }
            assert_eq!(
                copy.await.unwrap_err().to_string(),
                tr::transfer_cancelled()
            );
        }
        assert!((1..=512 * 1024).contains(&dst.len()));
        assert_eq!(dst, &bytes[..dst.len()]);
    }

    #[tokio::test]
    async fn pause_after_the_final_block_does_not_wait_for_resume() {
        struct LatePause(std::cell::Cell<u8>);

        impl Monitor for LatePause {
            fn report(&mut self, _: u64, _: u64) {}
            fn pause_requested(&self) -> bool {
                self.0.replace(1) != 0
            }
            async fn wait(&mut self, _: u64, _: u64) -> Result<()> {
                panic!("no data left to transfer");
            }
        }

        let mut dst = Vec::new();
        let resumed = transfer(
            &b"done"[..],
            &mut dst,
            0..4,
            &CancellationToken::new(),
            LatePause(std::cell::Cell::new(0)),
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_eq!(dst, b"done");
        assert!(!resumed);
    }

    #[tokio::test]
    async fn binary_transfer_and_incomplete_source() {
        let bytes = vec![0xff; 130000];
        let mut dst = Vec::new();
        let cancel = CancellationToken::new();
        transfer(
            &bytes[..],
            &mut dst,
            0..bytes.len() as u64,
            &cancel,
            |_, _| {},
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_eq!(bytes, dst);
        assert!(
            transfer(
                &[][..],
                &mut dst,
                0..1,
                &cancel,
                |_, _| {},
                || async { Ok(()) }
            )
            .await
            .is_err()
        );
        cancel.cancel();
        assert!(
            transfer(
                &bytes[..],
                &mut dst,
                0..130000,
                &cancel,
                |_, _| {},
                || async { Ok(()) }
            )
            .await
            .is_err()
        );
        assert_eq!(bytes, dst);
    }
}

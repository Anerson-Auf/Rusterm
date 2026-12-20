use super::local_name;
use anyhow::{Context as _, Result, ensure};
use rusterm_i18n as tr;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
use tokio::io::{AsyncRead, BufReader};
use tokio_util::either::Either;

#[cfg(windows)]
pub fn absolute(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
}

#[cfg(not(windows))]
pub fn absolute(path: &Path) -> bool {
    path.is_absolute()
}

pub(super) fn check_links(m: &fs::Metadata) -> Result<()> {
    ensure!(!m.is_symlink(), tr::item_changed());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        ensure!(m.file_attributes() & REPARSE_POINT == 0, tr::item_changed());
    }
    Ok(())
}

pub fn metadata(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    check_links(&m)?;
    Ok(m)
}

pub fn folder(path: &Path) -> Result<()> {
    let raw = path.to_str().context(tr::invalid_local_name())?;
    ensure!(!raw.chars().any(char::is_control), tr::path_controls());
    ensure!(absolute(path), tr::local_root());
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        match component {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(name) => {
                local_name(name.to_str().context(tr::invalid_local_name())?)?
            }
            _ => anyhow::bail!(tr::invalid_local_name()),
        }
        ensure!(metadata(&prefix)?.is_dir(), tr::folder_changed());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct UploadSource {
    path: PathBuf,
    expected: Option<(u64, SystemTime)>,
}

#[derive(Clone, Debug)]
pub enum Dropped {
    File(UploadSource),
    Folder(super::FolderCopy),
}

impl Dropped {
    pub fn inspect(path: PathBuf) -> Result<(String, Self)> {
        let mut source = UploadSource::chosen(path);
        let meta = source.inspect_path(true)?;
        let name = source.name()?.to_owned();
        if meta.is_dir() {
            let stamp = if cfg!(windows) {
                meta.created()?
            } else {
                meta.modified()?
            };
            let copy = super::FolderCopy {
                direction: super::Direction::Upload,
                local: source
                    .path
                    .parent()
                    .context(tr::invalid_file())?
                    .to_path_buf(),
                item: super::Entry {
                    hidden: name.starts_with('.'),
                    name: name.clone(),
                    directory: true,
                    size: 0,
                    stamp: Some(stamp),
                },
            };
            Ok((name, Self::Folder(copy)))
        } else {
            source.expected = Some((meta.len(), meta.modified()?));
            Ok((name, Self::File(source)))
        }
    }
}

impl UploadSource {
    pub fn chosen(path: PathBuf) -> Self {
        Self {
            path,
            expected: None,
        }
    }

    pub fn inspect(path: PathBuf) -> Result<Self> {
        let mut source = Self::chosen(path);
        let meta = source.inspect_path(false)?;
        source.expected = Some((meta.len(), meta.modified()?));
        Ok(source)
    }

    pub(super) fn from_scan(path: PathBuf, size: u64, stamp: SystemTime) -> Self {
        Self {
            path,
            expected: Some((size, stamp)),
        }
    }

    pub fn expected(&self) -> Option<(u64, SystemTime)> {
        self.expected
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> Result<&str> {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .context(tr::invalid_file())
    }

    fn inspect_path(&self, allow_folder: bool) -> Result<fs::Metadata> {
        let parent = self.path.parent().context(tr::invalid_file())?;
        folder(parent)?;
        local_name(self.name()?)?;
        let meta = metadata(&self.path)?;
        ensure!(
            meta.is_file() || (allow_folder && meta.is_dir()),
            tr::regular_file()
        );
        Ok(meta)
    }

    pub(super) fn open(&self) -> Result<(fs::File, fs::Metadata)> {
        let before = self.inspect_path(false)?;
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.open(&self.path)?;
        let meta = file.metadata()?;
        check_links(&meta)?;
        let snapshot = (meta.len(), meta.modified()?);
        ensure!(
            meta.is_file()
                && snapshot == (before.len(), before.modified()?)
                && self.expected.is_none_or(|s| s == snapshot),
            tr::item_changed()
        );
        Ok((file, meta))
    }

    pub(super) async fn open_file(&self) -> Result<(tokio::fs::File, fs::Metadata)> {
        let source = self.clone();
        let (file, meta) = tokio::task::spawn_blocking(move || source.open()).await??;
        Ok((tokio::fs::File::from_std(file), meta))
    }
}

pub(super) fn upload_reader<R: AsyncRead>(input: R, remaining: u64) -> Either<R, BufReader<R>> {
    // Four 63 KiB writes drain a batch without a separate 4 KiB tail.
    const BATCH: usize = 4 * 63 * 1024;
    if remaining < BATCH as u64 {
        Either::Left(input)
    } else {
        Either::Right(BufReader::with_capacity(BATCH, input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upload_reads_a_bounded_batch_from_the_resume_offset() -> Result<()> {
        use tokio::io::AsyncReadExt;

        let bytes = (0..512 * 1024 + 17)
            .map(|i| (i % 251) as u8)
            .collect::<Vec<_>>();
        let tail = &bytes[13..];
        let Either::Right(mut reader) = upload_reader(tail, tail.len() as u64) else {
            panic!("large uploads should read ahead");
        };
        let mut block = vec![0; 63 * 1024];
        let batch = 4 * block.len();
        for (i, expected) in tail[..2 * batch].chunks_exact(block.len()).enumerate() {
            assert_eq!(reader.read(&mut block).await?, block.len());
            assert_eq!(block, expected);
            assert_eq!(reader.get_ref().len(), tail.len() - (1 + i / 4) * batch);
        }
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).await?;
        assert_eq!(rest, tail[2 * batch..]);
        Ok(())
    }

    #[test]
    fn empty_files_and_short_upload_tails_skip_read_ahead() {
        for size in [0, 1, 65536, 252 * 1024 - 1] {
            assert!(matches!(
                upload_reader(tokio::io::empty(), size),
                Either::Left(_)
            ));
        }
    }

    #[test]
    fn rejects_changed_files_and_non_files_before_upload() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("input");
        fs::write(&file, b"first")?;
        let source = UploadSource::inspect(file.clone())?;
        let (_, initial) = source.open()?;
        assert_eq!(initial.len(), 5);
        fs::write(&file, b"changed")?;
        assert!(source.open().is_err());
        assert!(UploadSource::inspect(dir.path().into()).is_err());
        assert!(UploadSource::inspect(dir.path().join("..").join("input")).is_err());
        assert!(UploadSource::inspect(PathBuf::from("input")).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn upload_keeps_the_snapshot_checked_when_opening_the_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input");
        fs::write(&path, b"initial")?;
        let source = UploadSource::inspect(path.clone())?;
        let (file, initial) = source.open_file().await?;
        fs::write(&path, b"changed length")?;
        let snapshot = (initial.len(), initial.modified()?);
        assert_eq!(Some(snapshot), source.expected());
        assert_ne!(file.metadata().await?.len(), initial.len());
        assert!(source.open_file().await.is_err());
        Ok(())
    }
}

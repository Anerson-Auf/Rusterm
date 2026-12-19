use super::{DirectoryReader, Entry, FileAttributes, OpenFlags, join};
use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Properties {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub mode: u32,
    size: Option<u64>,
    modified: Option<u32>,
}

impl Properties {
    fn read(entry: &Entry, attrs: &FileAttributes) -> Result<Self> {
        let kind = attrs.file_type();
        let same = if entry.directory {
            kind.is_dir()
        } else {
            kind.is_file() && attrs.size == Some(entry.size)
        };
        ensure!(
            same && entry
                .stamp
                .is_none_or(|stamp| attrs.modified().ok() == Some(stamp)),
            tr::item_changed()
        );
        Ok(Self {
            uid: attrs.uid,
            gid: attrs.gid,
            mode: attrs.permissions.context(tr::item_changed())? & 0o7777,
            size: attrs.size,
            modified: attrs.mtime,
        })
    }

    pub fn editable(&self) -> bool {
        self.mode <= 0o777 && self.uid.is_some() && self.gid.is_some() && self.modified.is_some()
    }
}

impl DirectoryReader {
    pub async fn properties(
        &self,
        directory: &str,
        entry: &Entry,
        change: Option<(Properties, u32)>,
        cancel: &CancellationToken,
    ) -> Result<Properties> {
        ensure!(
            directory.starts_with('/') && !directory.chars().any(char::is_control),
            tr::invalid_remote_path()
        );
        let path = join(directory, &entry.name)?;
        let canonical = self.0.realpath(path.as_str()).await?;
        ensure!(
            canonical
                .files
                .first()
                .is_some_and(|item| item.filename.to_str().ok() == Some(&path)),
            tr::item_changed()
        );
        let current = Properties::read(entry, &self.0.lstat(path.as_str()).await?.attrs)?;
        let Some((seen, mode)) = change else {
            return Ok(current);
        };
        ensure!(seen == current, tr::item_changed());
        ensure!(seen.editable() && mode <= 0o777, tr::mode_read_only());
        if mode == seen.mode {
            return Ok(current);
        }
        // Change only a handle that still matches the preview. Never fall back
        // to path-based SETSTAT when a server cannot inspect a directory handle.
        let handle = if entry.directory {
            self.0.opendir(path.as_str()).await?
        } else {
            self.0
                .open(path.as_str(), OpenFlags::READ, FileAttributes::default())
                .await?
        }
        .handle;
        let result = async {
            let opened = Properties::read(entry, &self.0.fstat(handle.clone()).await?.attrs)?;
            ensure!(opened == seen, tr::item_changed());
            ensure!(
                Properties::read(entry, &self.0.lstat(path.as_str()).await?.attrs)? == seen,
                tr::item_changed()
            );
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            self.0
                .fsetstat(
                    handle.clone(),
                    FileAttributes {
                        permissions: Some(mode),
                        ..Default::default()
                    },
                )
                .await
                .context(tr::mode_unconfirmed())?;
            let expected = Properties { mode, ..seen };
            let after = self
                .0
                .fstat(handle.clone())
                .await
                .context(tr::mode_unconfirmed())?
                .attrs;
            let named = self
                .0
                .lstat(path.as_str())
                .await
                .context(tr::mode_unconfirmed())?
                .attrs;
            ensure!(
                Properties::read(entry, &after).ok() == Some(expected)
                    && Properties::read(entry, &named).ok() == Some(expected),
                tr::mode_unconfirmed()
            );
            Ok(expected)
        }
        .await;
        let close = self.0.close(handle).await;
        let confirmed = result?;
        close.context(tr::mode_unconfirmed())?;
        Ok(confirmed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn special_bits_and_missing_attributes_are_read_only() {
        let regular = Properties {
            uid: Some(5),
            gid: Some(8),
            mode: 0o755,
            size: Some(5),
            modified: Some(37),
        };
        assert!(regular.editable());
        for bit in [0o1000, 0o2000, 0o4000] {
            assert!(
                !Properties {
                    mode: regular.mode | bit,
                    ..regular
                }
                .editable()
            );
        }
        assert!(
            !Properties {
                uid: None,
                ..regular
            }
            .editable()
        );
        assert!(
            !Properties {
                gid: None,
                ..regular
            }
            .editable()
        );
        assert!(
            !Properties {
                modified: None,
                ..regular
            }
            .editable()
        );
    }
}

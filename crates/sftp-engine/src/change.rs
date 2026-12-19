use super::*;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub enum Change {
    NewFile(String),
    NewFolder(String),
    Rename(Entry, String),
    Move(Entry, String),
    Delete(Entry),
}

pub fn local_name(name: &str) -> Result<()> {
    ensure!(valid_name(name), tr::invalid_file());
    safe_local_name(name)
}

fn check_path(path: &str) -> Result<&str> {
    let path = path.trim_end_matches('/');
    ensure!(
        path.starts_with('/') && path[1..].split('/').all(valid_name),
        tr::invalid_remote_path()
    );
    Ok(path)
}

impl Files {
    pub(super) async fn checked_folder<'a>(&self, path: &'a str) -> Result<&'a str> {
        let path = if path == "/" { path } else { check_path(path)? };
        ensure!(
            self.0.canonicalize(path).await?.to_str()? == path
                && self.0.symlink_metadata(path).await?.file_type().is_dir(),
            tr::folder_changed()
        );
        Ok(path)
    }

    pub(super) async fn check_item(&self, path: &str, expected: &Entry) -> Result<()> {
        let meta = self.0.symlink_metadata(path).await?;
        let kind = meta.file_type();
        let same = if expected.directory {
            kind.is_dir()
        } else {
            kind.is_file() && meta.size == Some(expected.size)
        };
        ensure!(
            same && expected
                .stamp
                .is_none_or(|stamp| meta.modified().ok() == Some(stamp)),
            tr::item_changed()
        );
        Ok(())
    }

    pub async fn change(
        &self,
        directory: &str,
        action: &Change,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let active = || -> Result<()> {
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            Ok(())
        };
        active()?;
        let directory = self.checked_folder(directory).await?;
        match action {
            Change::NewFile(name) | Change::NewFolder(name) => {
                let target = join(directory, name)?;
                self.require_free_name(&target).await?;
                active()?;
                if matches!(action, Change::NewFolder(_)) {
                    self.0.create_dir(target).await?;
                } else {
                    let mut file = self
                        .0
                        .open_with_flags(
                            target,
                            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                        )
                        .await?;
                    file.shutdown().await?;
                }
            }
            Change::Rename(entry, value) | Change::Move(entry, value) => {
                let from = join(directory, &entry.name)?;
                let to = match action {
                    Change::Move(..) => {
                        let folder = self.checked_folder(value).await?;
                        ensure!(
                            !entry.directory
                                || !(folder == from
                                    || folder
                                        .strip_prefix(&from)
                                        .is_some_and(|p| p.starts_with('/'))),
                            tr::folder_inside_itself()
                        );
                        join(folder, &entry.name)?
                    }
                    _ => join(directory, value)?,
                };
                self.require_free_name(&to).await?;
                self.check_item(&from, entry).await?;
                active()?;
                self.0.rename(from, to).await?;
            }
            Change::Delete(entry) => {
                let target = join(directory, &entry.name)?;
                self.check_item(&target, entry).await?;
                active()?;
                if entry.directory {
                    self.0.remove_dir(target).await?;
                } else {
                    self.0.remove_file(target).await?;
                }
            }
        }
        Ok(())
    }
}

use super::super::{Change, Entry};
use anyhow::{Result, ensure};
use rusterm_i18n as tr;
use rusterm_sftp_engine::{
    local::{folder, metadata},
    local_name,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn checked_source(root: &Path, entry: &Entry) -> Result<PathBuf> {
    local_name(&entry.name)?;
    let path = root.join(&entry.name);
    let meta = metadata(&path)?;
    let same = if entry.directory {
        meta.is_dir()
    } else {
        meta.is_file() && meta.len() == entry.size
    };
    ensure!(
        same && entry
            .stamp
            .is_none_or(|t| super::super::local::stamp(&meta) == Some(t)),
        tr::item_changed()
    );
    Ok(path)
}

#[cfg(windows)]
fn rename(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // Both paths were checked for embedded NULs. Zero flags forbid overwrite and copy/delete.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename(_: &Path, _: &Path) -> Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn apply(root: &Path, change: Change) -> Result<()> {
    folder(root)?;
    match change {
        Change::NewFile(name) => {
            local_name(&name)?;
            fs::File::create_new(root.join(name))?;
        }
        Change::NewFolder(name) => {
            local_name(&name)?;
            fs::create_dir(root.join(name))?;
        }
        Change::Rename(entry, name) => {
            local_name(&name)?;
            rename(&checked_source(root, &entry)?, &root.join(name))?;
        }
        Change::Move(entry, path) => {
            let folder_path = Path::new(&path);
            folder(folder_path)?;
            let from = checked_source(root, &entry)?;
            ensure!(
                !entry.directory || !folder_path.starts_with(&from),
                tr::folder_inside_itself()
            );
            rename(&from, &folder_path.join(&entry.name))?;
        }
        Change::Delete(entry) => {
            let path = checked_source(root, &entry)?;
            if entry.directory {
                fs::remove_dir(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

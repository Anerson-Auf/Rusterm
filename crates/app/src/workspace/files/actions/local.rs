use super::super::{Change, Entry, Side, location};
use anyhow::{Context as _, Result, ensure};
use rusterm_i18n as tr;
use rusterm_sftp_engine::local_name;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

fn metadata(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    ensure!(!m.is_symlink(), tr::item_changed());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        ensure!(m.file_attributes() & REPARSE_POINT == 0, tr::item_changed());
    }
    Ok(m)
}

fn folder(path: &Path) -> Result<()> {
    let raw = path.to_str().context(tr::invalid_local_name())?;
    location::validate_path(Side::Local, raw).map_err(anyhow::Error::msg)?;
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

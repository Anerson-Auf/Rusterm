use super::{ApplyUpdate, CURRENT, LIMIT, SIGNING_POLICY, Version, newer, verify};
#[cfg(test)]
mod rollback;
use rusterm_i18n as tr;
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{
        CreateEventW, OpenProcess, PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
        WaitForSingleObject,
    },
};

const APP: &str = "Rusterm.exe";
const HELPER: &str = "updater.exe";
const PAYLOAD: &str = "update.bin";
const SIGNATURE: &str = "update.sig";
const BACKUP: &str = "previous.exe";

fn staging_dir(install: &Path, id: Uuid) -> PathBuf {
    install.join(format!(".rusterm-{id}"))
}

fn cleanup(dir: &Path) {
    for name in [PAYLOAD, SIGNATURE, HELPER] {
        let _ = fs::remove_file(dir.join(name));
    }
    let _ = fs::remove_dir(dir);
}

struct Staging {
    dir: PathBuf,
    helper: Option<fs::File>,
    handed_off: bool,
}
impl Drop for Staging {
    fn drop(&mut self) {
        self.helper.take();
        if !self.handed_off {
            cleanup(&self.dir);
        }
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn locked(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new().read(true).share_mode(1).open(path)
}

fn read_limited(file: impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > max {
        return Err(io::Error::other(tr::update_size()));
    }
    Ok(bytes)
}

pub(super) fn stage(
    install: PathBuf,
    version: Version,
    bytes: &[u8],
    signature: &[u8],
) -> io::Result<ApplyUpdate> {
    let app = install.join(APP);
    if env::current_exe()? != app {
        return Err(io::Error::other(tr::use_installed()));
    }
    let id = Uuid::new_v4();
    let dir = staging_dir(&install, id);
    fs::create_dir(&dir)?;
    let mut staging = Staging {
        dir: dir.clone(),
        helper: None,
        handed_off: false,
    };
    write_new(&dir.join(PAYLOAD), bytes)?;
    write_new(&dir.join(SIGNATURE), signature)?;
    let helper = dir.join(HELPER);
    let mut current = locked(&app)?;
    let mut copy = fs::File::create_new(&helper)?;
    io::copy(&mut current, &mut copy)?;
    copy.sync_all()?;
    drop(copy);
    let guard = locked(&helper)?;
    if file_hash(&guard)? != file_hash(locked(&app)?)? {
        return Err(io::Error::other(tr::verify_helper()));
    }
    staging.helper = Some(guard);
    Ok(Box::new(move || {
        let mut files = staging;
        Command::new(helper)
            .current_dir(install)
            .arg("--apply-update")
            .arg(id.to_string())
            .arg(process::id().to_string())
            .arg(version.to_string())
            .spawn()
            .map_err(|e| tr::start_updater(e))?;
        files.handed_off = true;
        Ok(())
    }))
}

fn file_hash(mut file: impl Read) -> io::Result<[u8; 32]> {
    use ring::digest::{Context, SHA256};
    let mut hash = Context::new(&SHA256);
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA256 is 32 bytes"))
}

fn wait_for_exit(pid: u32) -> io::Result<()> {
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(());
        }
        return Err(error);
    }
    let status = unsafe { WaitForSingleObject(handle, 60_000) };
    unsafe { CloseHandle(handle) };
    if status != WAIT_OBJECT_0 {
        return Err(io::Error::other(tr::still_running()));
    }
    Ok(())
}

fn replace(source: &Path, target: &Path) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(source, target) {
            Err(_) if start.elapsed() < Duration::from_secs(3) => {
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn launch(app: &Path, mode: &str, id: Uuid) -> io::Result<process::Child> {
    Command::new(app)
        .arg(mode)
        .arg(id.to_string())
        .arg(process::id().to_string())
        .spawn()
}

fn ready_event(id: Uuid) -> io::Result<OwnedHandle> {
    let name: Vec<_> = format!("Local\\Rusterm.Ready.{id}\0")
        .encode_utf16()
        .collect();
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(event) })
}

fn start_and_confirm(app: &Path, id: Uuid) -> io::Result<()> {
    let ready = ready_event(id)?;
    let mut child = launch(app, "--updated", id)?;
    let handles = [ready.as_raw_handle(), child.as_raw_handle()];
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 90_000) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => {
            child.kill()?;
            child.wait()?;
            Err(io::Error::other(tr::start_timeout()))
        }
        _ => Err(io::Error::other(tr::start_failed())),
    }
}

fn swap_and_confirm(
    app: &Path,
    dir: &Path,
    confirm: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let backup = dir.join(BACKUP);
    fs::hard_link(app, &backup).or_else(|_| fs::copy(app, &backup).map(|_| ()))?;
    if let Err(e) = replace(&dir.join(PAYLOAD), app) {
        let _ = fs::remove_file(&backup);
        return Err(e);
    }
    let result = confirm();
    if result.is_err() {
        replace(&backup, app)?;
    } else {
        let _ = fs::remove_file(backup);
    }
    result
}

fn apply(install: &Path, dir: &Path, version: &Version, id: Uuid, policy: &str) -> io::Result<()> {
    let app = install.join(APP);
    let key = read_limited(locked(&install.join("update-key.der"))?, 4096)?;
    let sig = read_limited(locked(&dir.join(SIGNATURE))?, 1024)?;
    let data = read_limited(locked(&dir.join(PAYLOAD))?, LIMIT)?;
    verify(policy, version, &key, &data, &sig).map_err(io::Error::other)?;
    let expected = file_hash(&data[..])?;
    drop(data);
    swap_and_confirm(&app, dir, || {
        let guard = locked(&app)?;
        if file_hash(&guard)? != expected {
            return Err(io::Error::other(tr::update_changed()));
        }
        start_and_confirm(&app, id)
    })
}

pub fn run_update_helper() -> io::Result<()> {
    let exe = env::current_exe()?;
    let invalid = || io::Error::other(tr::invalid_arguments());
    let install = exe.parent().and_then(Path::parent).ok_or_else(invalid)?;
    let mut args = env::args().skip(2);
    let id = args
        .next()
        .and_then(|s| Uuid::parse_str(&s).ok())
        .ok_or_else(invalid)?;
    let pid = args
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    let version = args
        .next()
        .and_then(|s| newer(&format!("v{s}")).ok().flatten())
        .ok_or_else(invalid)?;
    let dir = staging_dir(install, id);
    if exe != dir.join(HELPER) || args.next().is_some() {
        return Err(invalid());
    }
    wait_for_exit(pid)?;
    if let Err(error) = apply(install, &dir, &version, id, SIGNING_POLICY) {
        if dir.join(BACKUP).try_exists()? {
            return Err(error);
        }
        launch(&install.join(APP), "--rollback", id)?;
    }
    cleanup(&dir);
    Ok(())
}

pub(crate) fn window_ready(confirm: Option<tokio::sync::oneshot::Sender<()>>) -> Option<String> {
    let mut args = env::args_os().skip(1);
    let mode = args.next()?;
    if mode != "--updated" && mode != "--rollback" {
        return None;
    }
    let id = Uuid::parse_str(args.next()?.to_str()?).ok()?;
    let pid = args.next()?.to_str()?.parse().ok()?;
    let exe = env::current_exe().ok()?;
    let dir = staging_dir(exe.parent()?, id);
    let rollback = mode == "--rollback";
    report_launch(id, pid, dir, rollback, confirm).ok()?;
    Some(if rollback {
        tr::rollback(CURRENT)
    } else {
        tr::updated(CURRENT)
    })
}

fn report_launch(
    id: Uuid,
    pid: u32,
    dir: PathBuf,
    rollback: bool,
    confirm: Option<tokio::sync::oneshot::Sender<()>>,
) -> io::Result<()> {
    if !rollback {
        let ready = ready_event(id)?;
        if unsafe { SetEvent(ready.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    thread::spawn(move || {
        if wait_for_exit(pid).is_ok() {
            // A timeout can still kill the candidate until the helper exits.
            if !rollback && let Some(confirm) = confirm {
                let _ = confirm.send(());
            }
            cleanup(&dir);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_only_keeps_the_candidate_after_confirmation() -> io::Result<()> {
        for success in [true, false] {
            let dir = staging_dir(&env::temp_dir(), Uuid::new_v4());
            fs::create_dir(&dir)?;
            let app = dir.join("test-app");
            write_new(&app, b"old")?;
            write_new(&dir.join(PAYLOAD), b"new")?;
            let result = swap_and_confirm(&app, &dir, || {
                assert_eq!(fs::read(&app)?, b"new");
                assert_eq!(fs::read(dir.join(BACKUP))?, b"old");
                if success {
                    Ok(())
                } else {
                    Err(io::Error::other("startup failed"))
                }
            });
            assert_eq!(result.is_ok(), success);
            assert_eq!(fs::read(&app)?, if success { b"new" } else { b"old" });
            assert!(!dir.join(BACKUP).exists());
            fs::remove_file(app)?;
            fs::remove_dir(dir)?;
        }
        Ok(())
    }

    #[test]
    fn reopened_event_signals_readiness() -> io::Result<()> {
        let id = Uuid::new_v4();
        let listener = ready_event(id)?;
        assert_eq!(
            unsafe { WaitForSingleObject(listener.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );
        let notifier = ready_event(id)?;
        assert_ne!(unsafe { SetEvent(notifier.as_raw_handle()) }, 0);
        assert_eq!(
            unsafe { WaitForSingleObject(listener.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        Ok(())
    }
}

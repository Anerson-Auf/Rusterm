use super::*;
use std::os::windows::process::CommandExt;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

fn run(mut command: Command) -> io::Result<()> {
    let output = command.creation_flags(CREATE_NO_WINDOW).output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[tokio::test]
#[ignore = "uses a windowless PowerShell 7 process as the updater"]
async fn profile_upgrade_waits_for_helper_exit_after_window_ready() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let id = Uuid::new_v4();
    let dir = staging_dir(temp.path(), id);
    fs::create_dir(&dir)?;
    let ready = ready_event(id)?;
    let (permit, mut received) = tokio::sync::oneshot::channel();
    let mut helper = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[void][Console]::In.ReadLine()",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(process::Stdio::piped())
        .spawn()?;
    report_launch(id, helper.id(), dir, false, Some(permit))?;
    assert_eq!(
        unsafe { WaitForSingleObject(ready.as_raw_handle(), 0) },
        WAIT_OBJECT_0
    );
    assert!(matches!(
        received.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));
    assert!(helper.try_wait()?.is_none());
    drop(helper.stdin.take());
    assert!(helper.wait()?.success());
    tokio::time::timeout(Duration::from_secs(5), received)
        .await
        .expect("helper exit timeout")
        .expect("migration cancelled");
    Ok(())
}

#[test]
#[ignore = "compiles a windowless fixture and signs it with a disposable key in PowerShell 7"]
fn corrupt_updates_never_start_and_early_exit_restores_the_original() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let install = temp.path();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/tests");
    let mut compiler = Command::new("rustc");
    compiler
        .current_dir(install)
        .arg(tests.join("fixtures/unconfirmed.rs"))
        .args(["--edition=2024", "-o", "candidate.exe"]);
    run(compiler)?;
    let mut signer = Command::new("pwsh");
    signer
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(tests.join("sign-candidate.ps1"))
        .arg("-Fixture")
        .arg(install);
    run(signer)?;

    let app = install.join(APP);
    let marker = app.with_extension("attempted");
    let original = b"previous executable";
    write_new(&app, original)?;
    let data = fs::read(install.join("candidate.exe"))?;
    let signature = fs::read(install.join("candidate.sig"))?;
    let version = Version::new(9, 1, 3);
    let id = Uuid::new_v4();
    let dir = staging_dir(install, id);
    fs::create_dir(&dir)?;
    let payload = dir.join(PAYLOAD);
    let sig = dir.join(SIGNATURE);
    write_new(&payload, &data)?;
    write_new(&sig, &signature)?;

    let reject = |release: &Version, policy: &str| -> io::Result<()> {
        let error = apply(install, &dir, release, id, policy).unwrap_err();
        assert_eq!(error.to_string(), tr::signature_error());
        assert_eq!(fs::read(&app)?, original);
        assert!(payload.try_exists()?);
        assert!(!dir.join(BACKUP).try_exists()?);
        assert!(!marker.try_exists()?);
        Ok(())
    };
    reject(&Version::new(9, 1, 4), "installed")?;
    reject(&version, "00")?;
    let mut changed = signature.clone();
    changed[0] ^= 1;
    fs::write(&sig, changed)?;
    reject(&version, "installed")?;
    fs::write(&sig, signature)?;
    let mut damaged = data.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&payload, damaged)?;
    reject(&version, "installed")?;

    fs::write(&payload, data)?;
    let error = apply(install, &dir, &version, id, "installed").unwrap_err();
    assert_eq!(error.to_string(), tr::start_failed());
    assert_eq!(fs::read_to_string(marker)?, id.to_string());
    assert_eq!(fs::read(&app)?, original);
    assert!(!dir.join(BACKUP).try_exists()?);
    assert!(!payload.try_exists()?);
    Ok(())
}

use super::*;
use std::os::windows::process::CommandExt;

const TEST_PIPE: &str = "RUSTERM_TEST_REQUEST_PIPE";

#[tokio::test]
async fn child_sends_a_saved_name() {
    let Ok(name) = std::env::var(TEST_PIPE) else {
        return;
    };
    let identity = Identity::read(std::process::id()).unwrap();
    timeout(
        TIMEOUT,
        send(&identity, &name, &Request::Saved("Lab 1".into())),
    )
    .await
    .unwrap()
    .unwrap();
}

#[tokio::test]
async fn pipe_recovers_after_bad_frames_and_accepts_a_second_process() -> anyhow::Result<()> {
    let id = Identity::read(std::process::id())?;
    let name = format!(r"\\.\pipe\Rusterm.test.{}", uuid::Uuid::new_v4());
    let pipe = ServerOptions::new()
        .first_pipe_instance(true)
        .max_instances(1)
        .reject_remote_clients(true)
        .create(&name)?;
    let (tx, mut rx) = mpsc::channel(2);
    let server = tokio::spawn(accept(pipe, id, tx));
    let mut bad = ClientOptions::new().open(&name)?;
    bad.write_u16(u16::MAX).await?;
    drop(bad);
    let exe = std::env::current_exe()?;
    let address = name.clone();
    let child = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args(["--exact", "launch::pipe::tests::child_sends_a_saved_name"])
            .env(TEST_PIPE, address)
            .creation_flags(0x08000000)
            .output()
    });
    let result = timeout(Duration::from_secs(8), child).await???;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert_eq!(
        timeout(TIMEOUT, rx.recv()).await?,
        Some(Request::Saved("Lab 1".into()))
    );
    let request = Request::address("user@[::1]:2222").unwrap();
    let id = Identity::read(std::process::id())?;
    timeout(TIMEOUT, send(&id, &name, &request)).await??;
    assert_eq!(timeout(TIMEOUT, rx.recv()).await?, Some(request));
    drop(rx);
    timeout(TIMEOUT, server).await??;
    Ok(())
}

use super::*;
use rusterm_sftp_engine::{Conflict, CopyOutcome, Entry, UploadSource};
use tokio_util::sync::CancellationToken;

async fn peer(cut: bool) -> anyhow::Result<(SshSession, Arc<Mutex<folders::Disk>>)> {
    let disk = Arc::new(Mutex::new(folders::Disk::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let shared = disk.clone();
    tokio::spawn(async move {
        let socket = listener.accept().await.unwrap().0.into_std().unwrap();
        if cut {
            shared.lock().unwrap().cut = Some(socket.try_clone().unwrap());
        }
        let socket = tokio::net::TcpStream::from_std(socket).unwrap();
        let server = Server(Default::default(), shared);
        let _ = server::run_stream(config, socket, server)
            .await
            .unwrap()
            .await;
    });
    let ssh = SshSession::connect(Config {
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        auth: || AuthMethod::WithPassword {
            password: "test".into(),
        },
        fingerprint: Some(pin),
        connect_timeout: Duration::from_secs(3),
        auth_timeout: Duration::from_secs(3),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(10),
            max_attempts: 3,
        },
    })
    .await?;
    Ok((ssh, disk))
}

fn seed(disk: &Mutex<folders::Disk>, n: usize) -> Entry {
    let name = "снимок.bin";
    disk.lock().unwrap().files.insert(
        format!("/{name}").into_bytes(),
        (0..n).map(|i| (i % 251) as u8).collect(),
    );
    Entry {
        name: name.into(),
        directory: false,
        hidden: false,
        size: n as u64,
        stamp: None,
    }
}

#[tokio::test]
async fn waiting_upload_checks_the_source_and_destination_on_reopen() -> anyhow::Result<()> {
    use rusterm_sftp_engine::recovery::{Journal, QueuedFile, Waiting};
    let (ssh, disk) = peer(false).await?;
    let files = Files::connect(&ssh).await?;
    let cancel = CancellationToken::new();
    let dir = tempfile::tempdir()?;
    let journal = Journal::new(dir.path().join("jobs"), cancel.clone());
    let mut queue = Vec::new();
    for name in ["waiting", "changed"] {
        let local = dir.path().join(name);
        std::fs::write(&local, b"saved")?;
        queue.push(QueuedFile {
            upload: true,
            local,
            remote: format!("/{name}"),
            source: None,
        });
    }
    let waiting = Waiting::new(queue);
    waiting.advance(&journal, "/active".into()).await?;
    drop(waiting);
    let list = journal.list().await?;
    assert_eq!(list.len(), 2);
    let ready = list.iter().find(|r| r.remote == "/waiting").unwrap();
    let changed = list.iter().find(|r| r.remote == "/changed").unwrap();
    std::fs::write(&changed.local, b"new contents")?;
    assert!(!files.inspect(&journal, changed).await?.can_resume(changed));
    assert!(
        files
            .resume(&journal, changed, &cancel, |_, _| {})
            .await
            .is_err()
    );
    assert!(files.inspect(&journal, ready).await?.can_resume(ready));
    files.resume(&journal, ready, &cancel, |_, _| {}).await?;
    assert_eq!(disk.lock().unwrap().files[b"/waiting".as_slice()], b"saved");
    assert_eq!(journal.list().await?, [changed.clone()]);
    assert!(
        files
            .resume(&journal, ready, &cancel, |_, _| {})
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn folder_disconnect_keeps_the_partial_file_and_waiting_paths() -> anyhow::Result<()> {
    use rusterm_sftp_engine::{Monitor, local::Dropped, recovery::Journal};
    struct Progress(Journal);
    impl Monitor for Progress {
        fn journal(&self) -> Option<&Journal> {
            Some(&self.0)
        }
        fn report(&mut self, _: u64, _: u64) {}
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("tree");
    std::fs::create_dir_all(root.join("sub"))?;
    std::fs::write(root.join("one"), vec![1u8; 100000])?;
    std::fs::write(root.join("sub").join("two"), b"next")?;
    let (_, Dropped::Folder(copy)) = Dropped::inspect(root)? else {
        anyhow::bail!("folder expected")
    };
    let (ssh, _disk) = peer(true).await?;
    let cancel = CancellationToken::new();
    let plan = copy.scan(&ssh, "/", &cancel).await?;
    let target = Files::connect(&ssh).await?;
    let journal = Journal::new(dir.path().join("jobs"), CancellationToken::new());
    let result = timeout(
        Duration::from_secs(10),
        target.copy_folder(plan, &cancel, Conflict::Stop, Progress(journal.clone())),
    )
    .await?;
    assert!(result.is_err());
    let rows = journal.list().await?;
    assert!(
        rows.iter()
            .any(|r| r.waiting() && r.remote == "/tree/sub/two")
    );
    assert!(rows.iter().any(|r| !r.waiting() && r.remote == "/tree/one"));
    Ok(())
}

#[tokio::test]
async fn relay_checks_both_ends_and_never_replaces_a_file() -> anyhow::Result<()> {
    timeout(Duration::from_secs(20), async {
        let (a, source) = peer(false).await?;
        let (b, dest) = peer(false).await?;
        let left = Files::connect(&a).await?;
        let right = Files::connect(&b).await?;
        let item = seed(&source, 262_161);
        let cancel = CancellationToken::new();
        let mut last = 0;
        let result = left
            .relay(
                "/",
                &item,
                (&right, "/"),
                &cancel,
                Conflict::Stop,
                |done, total| {
                    assert!(done >= last && done <= total);
                    last = done;
                },
            )
            .await?;
        assert_eq!(last, item.size);
        assert_eq!(result, CopyOutcome::Copied);
        assert!(dest.lock().unwrap().files == source.lock().unwrap().files);
        let item = seed(&source, 0);
        assert!(
            left.relay(
                "/",
                &item,
                (&right, "/"),
                &cancel,
                Conflict::Stop,
                |_, _| {}
            )
            .await
            .is_err()
        );
        assert_eq!(
            left.relay(
                "/",
                &item,
                (&right, "/"),
                &cancel,
                Conflict::Skip,
                |_, _| {}
            )
            .await?,
            CopyOutcome::Skipped
        );
        let stopped = CancellationToken::new();
        assert!(
            left.relay(
                "/",
                &item,
                (&right, "/"),
                &stopped,
                Conflict::KeepBoth,
                |_, _| stopped.cancel()
            )
            .await
            .is_err()
        );
        assert_eq!(dest.lock().unwrap().files.len(), 1);
        assert_eq!(
            left.relay(
                "/",
                &item,
                (&right, "/"),
                &cancel,
                Conflict::KeepBoth,
                |_, _| {}
            )
            .await?,
            CopyOutcome::Renamed("снимок (1).bin".into())
        );
        let mut changed = item;
        changed.size += 1;
        assert!(
            left.relay(
                "/",
                &changed,
                (&right, "/"),
                &cancel,
                Conflict::KeepBoth,
                |_, _| {}
            )
            .await
            .is_err()
        );
        let target = dest.lock().unwrap();
        assert_eq!(target.files.len(), 2);
        assert_eq!(target.files["/снимок.bin".as_bytes()].len(), 262_161);
        assert!(target.files["/снимок (1).bin".as_bytes()].is_empty());
        anyhow::Ok(())
    })
    .await?
}

#[tokio::test]
async fn cut_destination_during_write_leaves_no_final_name() -> anyhow::Result<()> {
    timeout(Duration::from_secs(20), async {
        let (a, source) = peer(false).await?;
        let (b, dest) = peer(true).await?;
        let left = Files::connect(&a).await?;
        let right = Files::connect(&b).await?;
        let item = seed(&source, 1_048_593);
        assert!(
            left.relay(
                "/",
                &item,
                (&right, "/"),
                &CancellationToken::new(),
                Conflict::Stop,
                |_, _| {}
            )
            .await
            .is_err()
        );
        let disk = dest.lock().unwrap();
        assert!(disk.cut.is_none());
        assert!(!disk.files.contains_key("/снимок.bin".as_bytes()));
        assert!(disk.files.keys().all(|n| n.ends_with(b".part")));
        anyhow::Ok(())
    })
    .await?
}

#[tokio::test]
#[ignore = "local throughput comparison"]
async fn compare_relay_with_local_staging() -> anyhow::Result<()> {
    let (a, source) = peer(false).await?;
    let (b, dest) = peer(false).await?;
    let left = Files::connect(&a).await?;
    let right = Files::connect(&b).await?;
    let item = seed(&source, 4 * 1024 * 1024 + 17);
    let cancel = CancellationToken::new();
    for round in 0..6 {
        for relay in [round % 2 == 0, round % 2 == 1] {
            let directory = tempfile::tempdir()?;
            let start = std::time::Instant::now();
            if relay {
                left.relay(
                    "/",
                    &item,
                    (&right, "/"),
                    &cancel,
                    Conflict::Stop,
                    |_, _| {},
                )
                .await?;
            } else {
                left.download(
                    "/",
                    &item.name,
                    directory.path(),
                    &cancel,
                    Conflict::Stop,
                    |_, _| {},
                )
                .await?;
                let local = UploadSource::inspect(directory.path().join(&item.name))?;
                right
                    .upload("/", &local, &cancel, Conflict::Stop, |_, _| {})
                    .await?;
            }
            let us = start.elapsed().as_micros();
            let mut out = dest.lock().unwrap();
            assert!(out.files == source.lock().unwrap().files);
            out.files.clear();
            println!("round={round} relay={relay} us={us}");
        }
    }
    Ok(())
}

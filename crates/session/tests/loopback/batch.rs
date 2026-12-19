use super::*;
use rusterm_session::{Event, FileAction, Job, SessionManager, SessionState, Target};
use rusterm_sftp_engine::{Conflict, CopyOutcome, UploadSource};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Complete,
    Cancel,
    Collision,
}

#[tokio::test]
#[ignore = "upload batches to a loopback directory with 100,000 existing files"]
async fn one_listing_after_a_large_batch_or_early_stop() -> anyhow::Result<()> {
    for end in [End::Complete, End::Cancel, End::Collision] {
        timeout(Duration::from_secs(60), batch(end)).await??;
    }
    Ok(())
}

async fn batch(end: End) -> anyhow::Result<()> {
    let mut store = folders::Disk::default();
    store.dirs.insert(b"/batch".to_vec());
    for i in 0..100_000 {
        store
            .files
            .insert(format!("/batch/old{i:05}").into_bytes(), Vec::new());
    }
    let disk = Arc::new(Mutex::new(store));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        keys: vec![key],
        ..Default::default()
    });
    let server = Server(Default::default(), disk.clone());
    let peer = tokio::spawn(async move {
        let socket = listener.accept().await.unwrap().0;
        let _ = server::run_stream(config, socket, server)
            .await
            .unwrap()
            .await;
    });
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: profile(port),
            secret: "test".into(),
            pin: Some(pin),
        },
        Default::default(),
    );
    let next = || async {
        loop {
            let event = events.recv().await?;
            if !matches!(event, Event::Progress(_)) {
                return anyhow::Ok(event);
            }
        }
    };
    loop {
        match next().await? {
            Event::State(SessionState::Ready) => break,
            Event::State(state) if !state.closed() => {}
            _ => anyhow::bail!("session not ready"),
        }
    }
    let source = tempfile::tempdir()?;
    for i in 0..100u8 {
        std::fs::write(source.path().join(format!("new{i:02}")), [i; 256])?;
    }
    let send = |action, cancel| {
        tab.files.send(Job {
            waiting: None,
            directory: "/batch".into(),
            action,
            pause: None,
            conflict: Conflict::Stop,
            cancel,
        })
    };
    let started = std::time::Instant::now();
    let mut copied = 0;
    for i in 0..100u8 {
        let name = format!("new{i:02}");
        let cancel = CancellationToken::new();
        if i == 50 {
            match end {
                End::Cancel => cancel.cancel(),
                End::Collision => {
                    disk.lock()
                        .unwrap()
                        .files
                        .insert(b"/batch/new50".to_vec(), b"other client".to_vec());
                }
                End::Complete => {}
            }
        }
        let upload = UploadSource::chosen(source.path().join(&name));
        send(FileAction::Upload(upload), cancel).await.unwrap();
        match next().await? {
            Event::TransferOutcome(CopyOutcome::Copied) => copied += 1,
            Event::TransferCancelled if i == 50 && end == End::Cancel => break,
            Event::FileError(_) if i == 50 && end == End::Collision => break,
            Event::FileError(error) => anyhow::bail!("{error}"),
            _ => anyhow::bail!("unexpected upload event for {name}"),
        }
    }
    let upload_time = started.elapsed();
    assert_eq!(copied, if end == End::Complete { 100 } else { 50 });
    assert_eq!(disk.lock().unwrap().opens, 0);
    send(FileAction::Refresh, CancellationToken::new())
        .await
        .unwrap();
    let entries = match next().await? {
        Event::Files(list) => list.entries,
        Event::FileError(error) => anyhow::bail!("{error}"),
        _ => anyhow::bail!("expected a directory listing"),
    };
    eprintln!(
        "{end:?} copied={copied} entries={} upload_ms={} total_ms={}",
        entries.len(),
        upload_time.as_millis(),
        started.elapsed().as_millis()
    );
    {
        let store = disk.lock().unwrap();
        assert_eq!(store.opens, 1);
        assert_eq!(
            entries.len(),
            100_000 + copied + usize::from(end == End::Collision)
        );
        assert_eq!(entries.len(), store.files.len());
        for i in 0..copied {
            assert_eq!(
                store.files[format!("/batch/new{i:02}").as_bytes()],
                [i as u8; 256]
            );
        }
        if end == End::Collision {
            assert_eq!(store.files[b"/batch/new50".as_slice()], b"other client");
        }
    }
    tab.disconnect();
    manager.shutdown().await;
    peer.await?;
    Ok(())
}

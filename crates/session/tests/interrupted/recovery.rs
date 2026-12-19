use super::*;
use anyhow::{Result, bail, ensure};
use rusterm_session::Session;
use rusterm_sftp_engine::recovery::{Inspection, Interrupted};
use std::sync::atomic::Ordering;

fn job(action: FileAction) -> Job {
    Job {
        waiting: None,
        directory: "/".into(),
        action,
        pause: None,
        conflict: Default::default(),
        cancel: CancellationToken::new(),
    }
}

async fn connect(endpoint: &Endpoint, dir: &Path, user: &str) -> Result<(Session, SessionEvents)> {
    let manager = SessionManager::new(tokio::runtime::Handle::current())
        .with_transfer_journal(dir.to_owned());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port: endpoint.port,
                user: user.into(),
                key: None,
            },
            secret: "test".into(),
            pin: Some(endpoint.pin.clone()),
        },
        Default::default(),
    );
    loop {
        match events.recv().await? {
            Event::State(SessionState::Ready) => break,
            Event::State(state) if !state.closed() => {}
            _ => bail!("connection did not reach Ready"),
        }
    }
    Ok((tab, events))
}

async fn check(tab: &Session, item: &Interrupted, forget: bool) -> Result<Option<Inspection>> {
    let (reply, rx) = tokio::sync::oneshot::channel();
    tab.files
        .send(job(FileAction::ReviewTransfer {
            item: Box::new(item.clone()),
            forget,
            reply,
        }))
        .await
        .unwrap();
    rx.await?
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Download,
    Upload,
    Changed,
    Damaged,
    LostRename,
    Occupied,
}

async fn run(mode: Case) -> Result<()> {
    let upload = matches!(mode, Case::Upload | Case::LostRename);
    let endpoint = Endpoint::bind().await?;
    endpoint.upload.source.store(!upload, Ordering::Release);
    endpoint
        .upload
        .lose_rename
        .store(mode == Case::LostRename, Ordering::Release);
    let journal = tempfile::tempdir()?;
    let data = tempfile::tempdir()?;
    let local = data.path().join(NAME);
    let server = endpoint.accept((mode != Case::LostRename).then(|| Arc::new(Notify::new())));
    let (tab, events) = connect(&endpoint, journal.path(), "test").await?;
    let action = if upload {
        fs::write(&local, bytes(0, SIZE))?;
        FileAction::Upload(rusterm_sftp_engine::UploadSource::inspect(local.clone())?)
    } else {
        FileAction::Download(NAME.into(), data.path().to_owned())
    };
    tab.files.send(job(action)).await.unwrap();
    let partial = async {
        if mode == Case::LostRename {
            endpoint.upload.renamed.notified().await;
        } else if upload {
            endpoint.upload.partial.notified().await;
        } else {
            wait_for_partial(data.path()).await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result = partial=>result?,
        event=next_event(&events)=>match event?{
            Event::FileError(error)=>bail!("before interrupt: {error}"),
            Event::Interrupted(items)=>bail!("failed early with {} records",items.len()),
            _=>bail!("unexpected event")
        }
    }
    server.abort();
    let _ = server.await;
    while !matches!(events.recv().await?,Event::State(s) if s.closed()) {}
    drop(tab);
    drop(events);

    let _running = endpoint.accept(None);
    let (tab, events) = connect(&endpoint, journal.path(), "test").await?;
    let Event::Interrupted(mut rows) = next_event(&events).await? else {
        bail!("no recovery list")
    };
    ensure!(rows.len() == 1);
    let item = rows.pop().unwrap();
    assert_eq!(item.upload, upload);
    assert_eq!(item.local, local);
    assert_eq!(item.remote, "/payload.bin");
    if mode == Case::Download {
        let _other = endpoint.accept(None);
        let (other, _other_events) = connect(&endpoint, journal.path(), "other").await?;
        assert!(check(&other, &item, false).await.is_err());
        assert!(check(&other, &item, true).await.is_err());
        other.disconnect();
    }
    let part = data.path().join(item.part_name());
    if mode == Case::Changed {
        endpoint.upload.changed.store(true, Ordering::Release);
    }
    if mode == Case::Occupied {
        fs::write(&local, b"unrelated")?;
    }
    if mode == Case::Damaged {
        let mut bytes = fs::read(&part)?;
        bytes[0] ^= 1;
        fs::write(&part, bytes)?;
    }
    let status = check(&tab, &item, false).await?.unwrap();
    if mode == Case::LostRename {
        assert_eq!(status.destination, Some(SIZE as u64));
        assert_eq!(status.partial, None);
    } else {
        let size = status.partial.unwrap();
        assert!(size > 0 && size < SIZE as u64);
    }
    if matches!(mode, Case::Changed | Case::LostRename | Case::Occupied) {
        assert!(!status.can_resume(&item));
        assert!(check(&tab, &item, true).await?.is_none());
        assert!(check(&tab, &item, false).await.is_err());
        if upload {
            assert_eq!(endpoint.upload.published.get().unwrap().len(), SIZE);
        } else {
            assert!(part.exists());
        }
        if mode == Case::Occupied {
            assert_eq!(fs::read(&local)?, b"unrelated");
        }
        tab.disconnect();
        return Ok(());
    }
    assert!(status.can_resume(&item));
    tab.files
        .send(job(FileAction::Resume(Box::new(item.clone()))))
        .await
        .unwrap();
    let mut first = None;
    loop {
        match events.recv().await? {
            Event::Progress(rusterm_session::Progress::Running { done, .. }) => {
                first.get_or_insert(done);
            }
            Event::Interrupted(rows) => assert_eq!(rows.is_empty(), mode != Case::Damaged),
            Event::TransferOutcome(_) => break,
            Event::FileError(error) if mode == Case::Damaged => {
                assert_eq!(error, rusterm_i18n::partial_mismatch());
                assert!(part.exists() && !local.exists());
                return Ok(());
            }
            Event::FileError(error) => bail!("resume: {error}"),
            _ => bail!("unexpected event on resume"),
        }
    }
    assert_eq!(first, status.partial);
    if upload {
        assert_eq!(
            endpoint.upload.resumed_at.get().copied(),
            status.partial.map(|n| n as usize)
        );
        assert!(endpoint.upload.published.get().unwrap() == &bytes(0, SIZE));
    } else {
        assert!(fs::read(&local)? == bytes(0, SIZE));
        assert!(!part.exists());
    }
    assert!(check(&tab, &item, false).await.is_err());
    tab.disconnect();
    Ok(())
}

#[tokio::test]
async fn resume_in_both_directions_after_transport_loss() -> Result<()> {
    for case in [Case::Download, Case::Upload] {
        timeout(Duration::from_secs(12), run(case)).await??;
    }
    Ok(())
}

#[tokio::test]
async fn verify_interrupted_prefix_source_and_destination_before_publish() -> Result<()> {
    for case in [
        Case::Damaged,
        Case::Changed,
        Case::Occupied,
        Case::LostRename,
    ] {
        timeout(Duration::from_secs(12), run(case)).await??;
    }
    Ok(())
}

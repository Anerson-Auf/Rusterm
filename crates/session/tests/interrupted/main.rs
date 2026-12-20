mod host;
mod recovery;

use host::{Endpoint, bytes};
use rusterm_session::{
    DisconnectReason, Event, FileAction, Job, Profile, SessionEvents, SessionManager, SessionState,
    Target,
};
use std::{fs, path::Path, sync::Arc, time::Duration};
use tokio::{sync::Notify, time::timeout};
use tokio_util::sync::CancellationToken;

const SIZE: usize = 2 * 1024 * 1024 + 17;
const NAME: &str = "payload.bin";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interruption {
    DownloadLost,
    UploadLost,
    TabClosed,
    LocalConflict,
    RemoteConflict,
    UploadPause,
    UploadChanged,
    DownloadChanged,
    CancelPaused,
}

async fn wait_for_partial(path: &Path) -> anyhow::Result<()> {
    // SFTP reads are pipelined. A server-side request alone cannot prove
    // that the first bytes have reached the local file.
    loop {
        if let Some(file) = fs::read_dir(path)?.next() {
            let size = fs::File::open(file?.path())?.metadata()?.len();
            if size > 0 {
                assert!(size < SIZE as u64);
                assert!(!path.join(NAME).exists());
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn next_event(events: &SessionEvents) -> anyhow::Result<Event> {
    loop {
        match events.recv().await? {
            Event::Progress(..) | Event::State(SessionState::Disconnecting) => {}
            other => return Ok(other),
        }
    }
}

async fn exercise(mode: Interruption) -> anyhow::Result<()> {
    let endpoint = Endpoint::bind().await?;
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let dir = tempfile::tempdir()?;
    let target = dir.path().join(NAME);
    let mut previous = None;
    let upload = matches!(
        mode,
        Interruption::UploadLost
            | Interruption::RemoteConflict
            | Interruption::UploadPause
            | Interruption::UploadChanged
            | Interruption::CancelPaused
    );
    if upload {
        fs::write(&target, bytes(0, SIZE))?;
    }

    for retry in [false, true] {
        let resume = Arc::new(Notify::new());
        let server = endpoint.accept((!retry).then(|| resume.clone()));
        let (tab, events) = manager.start(
            Target::Ssh {
                profile: Profile {
                    host: "127.0.0.1".into(),
                    port: endpoint.port,
                    user: "test".into(),
                    key: None,
                },
                secret: "test".into(),
                pin: Some(endpoint.pin.clone()),
            },
            Default::default(),
        );
        assert_ne!(previous, Some(tab.id));
        previous = Some(tab.id);
        loop {
            match events.recv().await? {
                Event::State(SessionState::Ready) => break,
                Event::State(state) if !state.closed() => {}
                _ => anyhow::bail!("session did not reach Ready"),
            }
        }
        let pause = rusterm_session::Pause::default();
        let cancel = CancellationToken::new();
        tab.files
            .send(Job {
                waiting: None,
                conflict: Default::default(),
                pause: Some(pause.clone()),
                directory: "/".into(),
                action: if upload {
                    FileAction::Upload(rusterm_sftp_engine::UploadSource::inspect(target.clone())?)
                } else {
                    FileAction::Download(NAME.into(), dir.path().into())
                },
                cancel: cancel.clone(),
            })
            .await
            .unwrap();
        if retry {
            assert!(matches!(
                next_event(&events).await?,
                Event::TransferOutcome(_)
            ));
            let actual = if upload {
                endpoint.upload.published.get().unwrap().clone()
            } else {
                fs::read(&target)?
            };
            assert!(actual == bytes(0, SIZE), "payload mismatch after reconnect");
            assert_eq!(fs::read_dir(dir.path())?.count(), 1);
            tab.disconnect();
            break;
        }

        let partial = async {
            if upload {
                endpoint.upload.partial.notified().await;
                Ok(())
            } else {
                wait_for_partial(dir.path()).await
            }
        };
        tokio::select! {
            result = timeout(Duration::from_secs(5), partial) => result??,
            event = next_event(&events) => match event? {
                Event::FileError(error) => anyhow::bail!("transfer failed before interruption: {error}"),
                _ => anyhow::bail!("transfer ended before interruption"),
            }
        }
        tab.write(b"echo".to_vec()).unwrap();
        assert!(
            matches!(next_event(&events).await?, Event::Output(data) if data.as_ref() == b"echo")
        );
        let expected = match mode {
            Interruption::DownloadLost | Interruption::UploadLost => {
                server.abort();
                assert!(server.await.unwrap_err().is_cancelled());
                DisconnectReason::TransportLost
            }
            Interruption::TabClosed => {
                drop(tab);
                DisconnectReason::User
            }
            Interruption::UploadPause
            | Interruption::UploadChanged
            | Interruption::DownloadChanged
            | Interruption::CancelPaused => {
                use rusterm_session::Progress;
                use std::sync::atomic::Ordering;
                pause.set(true);
                resume.notify_one();
                loop {
                    match events.recv().await? {
                        Event::Progress(Progress::Paused { done, total }) => {
                            assert!(done > 0 && done < total && total == SIZE as u64);
                            break;
                        }
                        Event::Progress(Progress::Running { .. }) => {}
                        _ => anyhow::bail!("expected a pause"),
                    }
                }
                assert!(endpoint.upload.published.get().is_none());
                match mode {
                    Interruption::UploadChanged => fs::write(&target, b"new contents")?,
                    Interruption::DownloadChanged => {
                        endpoint.upload.changed.store(true, Ordering::Release)
                    }
                    Interruption::CancelPaused => cancel.cancel(),
                    _ => {}
                }
                if !cancel.is_cancelled() {
                    pause.set(false);
                }
                let event = next_event(&events).await?;
                if mode == Interruption::UploadPause {
                    assert!(matches!(event, Event::TransferOutcome(_)));
                    assert!(endpoint.upload.published.get().unwrap() == &bytes(0, SIZE));
                    // Allow one short write per 256 KiB read and a final tail.
                    let writes = endpoint
                        .upload
                        .writes
                        .load(std::sync::atomic::Ordering::Relaxed);
                    assert!(
                        (1..=SIZE.div_ceil(256 * 1024) * 9).contains(&writes),
                        "{writes} writes"
                    );
                } else {
                    if cancel.is_cancelled() {
                        assert!(matches!(event, Event::TransferCancelled));
                    } else {
                        assert!(
                            matches!(event, Event::FileError(error) if error == rusterm_i18n::item_changed())
                        );
                    }
                    assert!(endpoint.upload.published.get().is_none());
                    if upload {
                        assert!(endpoint.upload.cleaned.load(Ordering::Acquire));
                    } else {
                        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
                    }
                }
                tab.disconnect();
                break;
            }
            Interruption::RemoteConflict => {
                use std::sync::atomic::Ordering;
                endpoint.upload.occupied.store(true, Ordering::Release);
                resume.notify_one();
                let result = next_event(&events).await?;
                assert!(
                    endpoint.upload.published.get().is_none(),
                    "renamed temporary file over an occupied destination"
                );
                assert!(
                    matches!(result, Event::FileError(error) if error == rusterm_i18n::file_exists())
                );
                assert!(endpoint.upload.cleaned.load(Ordering::Acquire));
                assert!(fs::read(&target)? == bytes(0, SIZE));
                tab.disconnect();
                break;
            }
            Interruption::LocalConflict => {
                fs::write(&target, b"created while downloading")?;
                resume.notify_one();
                assert!(matches!(next_event(&events).await?, Event::FileError(_)));
                assert_eq!(fs::read(&target)?, b"created while downloading");
                assert_eq!(fs::read_dir(dir.path())?.count(), 1);
                tab.disconnect();
                break;
            }
        };
        loop {
            match next_event(&events).await? {
                Event::State(SessionState::Disconnected(reason)) => {
                    assert_eq!(reason, expected);
                    break;
                }
                Event::FileError(_) if expected == DisconnectReason::TransportLost => {}
                _ => anyhow::bail!("unexpected event after interruption"),
            }
        }
        resume.notify_one();
        if upload {
            assert!(endpoint.upload.published.get().is_none());
            assert!(fs::read(&target)? == bytes(0, SIZE));
        } else {
            assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        }
    }
    manager.shutdown().await;
    assert_eq!(manager.active(), 0);
    Ok(())
}

#[tokio::test]
async fn shell_responds_while_the_folder_is_loading() -> anyhow::Result<()> {
    timeout(Duration::from_secs(30), exercise_directory()).await?
}

async fn exercise_directory() -> anyhow::Result<()> {
    let endpoint = Endpoint::bind().await?;
    let resume = Arc::new(Notify::new());
    let server = endpoint.accept(Some(resume.clone()));
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port: endpoint.port,
                user: "test".into(),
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
            Event::State(s) if !s.closed() => (),
            _ => anyhow::bail!("shell not ready"),
        }
    }
    let started = std::time::Instant::now();
    tab.files
        .send(Job {
            waiting: None,
            conflict: Default::default(),
            pause: None,
            directory: "/large".into(),
            action: FileAction::List,
            cancel: CancellationToken::new(),
        })
        .await
        .unwrap();
    let Event::FilePage(first) = events.recv().await? else {
        anyhow::bail!("missing first page")
    };
    let elapsed = started.elapsed();
    assert_eq!(first.path, "/large");
    assert_eq!(first.entries.len(), 256);
    assert_eq!(first.entries[0].name, "dir-100000");
    tab.write(b"echo".to_vec()).unwrap();
    assert!(matches!(events.recv().await?,Event::Output(data) if data.as_ref()==b"echo"));
    resume.notify_one();
    let mut pages = 1;
    loop {
        match events.recv().await? {
            Event::FilePage(_) => pages += 1,
            Event::Files(list) => {
                let total = started.elapsed();
                assert_eq!(list.entries.len(), 100_000);
                assert!(
                    list.entries
                        .windows(2)
                        .all(|entries| entries[0].name < entries[1].name)
                );
                assert_eq!(list.entries[0].name, "dir-000001");
                assert_eq!(list.entries.last().unwrap().name, "dir-100000");
                assert!(pages > 1);
                eprintln!(
                    "100000 folders, first 256 in {elapsed:?}, sorted in {total:?}, {pages} previews"
                );
                break;
            }
            Event::FileError(error) => anyhow::bail!("listing failed: {error}"),
            _ => anyhow::bail!("incomplete listing"),
        }
    }
    tab.files
        .send(Job {
            waiting: None,
            conflict: Default::default(),
            pause: None,
            directory: "/large".into(),
            action: FileAction::Refresh,
            cancel: CancellationToken::new(),
        })
        .await
        .unwrap();
    assert!(matches!(events.recv().await?,Event::Files(list) if list.entries.len()==100_000));
    manager.shutdown().await;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn paused_upload_finishes_or_cleans_up_on_cancel() -> anyhow::Result<()> {
    timeout(Duration::from_secs(20), exercise(Interruption::UploadPause)).await??;
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::CancelPaused),
    )
    .await?
}

#[tokio::test]
async fn changing_either_source_during_pause_prevents_publication() -> anyhow::Result<()> {
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::UploadChanged),
    )
    .await??;
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::DownloadChanged),
    )
    .await?
}

#[tokio::test]
async fn transport_loss_during_download_then_reconnect() -> anyhow::Result<()> {
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::DownloadLost),
    )
    .await?
}

#[tokio::test]
async fn transport_loss_during_upload_then_reconnect() -> anyhow::Result<()> {
    timeout(Duration::from_secs(20), exercise(Interruption::UploadLost)).await?
}

#[tokio::test]
async fn closing_a_tab_during_download_then_reconnecting() -> anyhow::Result<()> {
    timeout(Duration::from_secs(20), exercise(Interruption::TabClosed)).await?
}

#[tokio::test]
async fn remote_name_claimed_during_upload_prevents_rename() -> anyhow::Result<()> {
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::RemoteConflict),
    )
    .await?
}

#[tokio::test]
async fn local_file_created_during_download_survives() -> anyhow::Result<()> {
    timeout(
        Duration::from_secs(20),
        exercise(Interruption::LocalConflict),
    )
    .await?
}

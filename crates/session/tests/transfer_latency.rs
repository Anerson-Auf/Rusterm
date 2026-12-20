#[path = "interrupted/host.rs"]
mod host;

use rusterm_session::{
    Event, FileAction, Job, Profile, Progress, Session, SessionEvents, SessionManager,
    SessionState, Target,
};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const SIZE: usize = 64 * 1024 * 1024 + 17;
const NAME: &str = "payload.bin";

#[test]
fn payload_matches_the_original_pattern_across_packet_boundaries() {
    for (offset, len) in [
        (0, 0),
        (250, 1),
        (249, 250),
        (1, 251),
        (250, 252),
        (65535, 65536),
        (SIZE - 17, 17),
        (32768, 256 * 1024 - 13),
    ] {
        let data = host::bytes(offset, len);
        assert_eq!(data.len(), len);
        let expected = (offset..offset + len).map(|i| (i % 251) as u8);
        assert!(data.into_iter().eq(expected), "offset={offset} len={len}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "echoes shell input during a 64 MiB download and upload on shared and separate SSH transports"]
async fn shell_during_transfer() -> anyhow::Result<()> {
    for upload in [false, true] {
        for separate in [false, true] {
            timeout(Duration::from_secs(120), measure(upload, separate)).await??;
        }
    }
    Ok(())
}

async fn connect(
    manager: &SessionManager,
    endpoint: &host::Endpoint,
    files_only: bool,
) -> anyhow::Result<(Session, SessionEvents)> {
    let (tab, events) = manager.start_routed(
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
        20,
        None,
        if files_only {
            rusterm_session::RemoteProgram::Sftp
        } else {
            rusterm_session::RemoteProgram::Shell(None)
        },
    );
    loop {
        match events.recv().await? {
            Event::State(SessionState::Ready) => break,
            Event::State(s) if !s.closed() => (),
            _ => anyhow::bail!("shell not ready"),
        }
    }
    if files_only {
        assert_eq!(
            tab.write(b"no shell".to_vec()),
            Err(rusterm_session::InputError::Closed)
        );
        assert!(tab.gateway().is_none());
    }
    Ok((tab, events))
}

async fn measure(upload: bool, separate: bool) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(NAME);
    let direction = if upload { "upload" } else { "download" };
    let action = if upload {
        let mut f = std::fs::File::create_new(&path)?;
        for offset in (0..SIZE).step_by(65536) {
            f.write_all(&host::bytes(offset, (SIZE - offset).min(65536)))?;
        }
        drop(f);
        FileAction::Upload(rusterm_sftp_engine::UploadSource::inspect(path.clone())?)
    } else {
        FileAction::Download(NAME.into(), dir.path().into())
    };
    let endpoint = host::Endpoint::bind().await?;
    let mut servers = vec![endpoint.accept(None)];
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = connect(&manager, &endpoint, false).await?;
    let dedicated = if separate {
        servers.push(endpoint.accept(None));
        Some(connect(&manager, &endpoint, true).await?)
    } else {
        None
    };
    let (sender, receiver) = dedicated
        .as_ref()
        .map(|(s, e)| (s, e))
        .unwrap_or((&tab, &events));
    let idle = echoes(&tab, &events, None, false).await?;
    let started = Instant::now();
    sender
        .files
        .send(Job {
            waiting: None,
            conflict: Default::default(),
            pause: None,
            directory: "/".into(),
            action,
            cancel: CancellationToken::new(),
        })
        .await
        .unwrap();
    match receiver.recv().await? {
        Event::Progress(Progress::Running { done: 0, total, .. }) => assert_eq!(total, SIZE as u64),
        Event::FileError(error) => anyhow::bail!("start failed: {error}"),
        _ => anyhow::bail!("expected initial transfer progress"),
    }
    let busy = echoes(&tab, &events, separate.then_some(receiver), true).await?;
    let elapsed = started.elapsed();
    let stats = tab.input_stats();
    assert_eq!((stats.pending_bytes, stats.discarded_bytes), (0, 0));
    // The final probe overlaps confirmation or arrives just after it.
    assert_eq!(stats.batches, (idle.0 + busy.0 + 1) as u64);
    assert!(servers.iter().all(|server| !server.is_finished()));
    manager.shutdown().await;
    for server in servers {
        if let Err(error) = server.await? {
            use std::io::ErrorKind;
            if !matches!(
                error.downcast_ref::<russh::Error>(), Some(russh::Error::IO(io)) if matches!(
                    io.kind(), ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof
                )
            ) {
                return Err(error);
            }
        }
    }

    if upload {
        let data = endpoint.upload.published.get().unwrap();
        assert_eq!(data.len(), SIZE);
        check_bytes(data.as_slice())?;
    } else {
        check_bytes(std::fs::File::open(path)?)?;
    }
    eprintln!(
        "{direction} separate={separate} bytes={SIZE} elapsed_ms={} idle_echo_p95_us={} echoes={} busy_echo_p95_us={} queue_p95_us={} busy_echo_max_us={}",
        elapsed.as_millis(),
        idle.1,
        busy.0,
        busy.1,
        stats.wait_p95_us.unwrap(),
        busy.2
    );
    Ok(())
}

fn check_bytes(mut source: impl Read) -> anyhow::Result<()> {
    let mut buffer = vec![0u8; 65536];
    // Keep an independent reference block with room for every phase of the
    // pattern. Verification then needs no per-block allocation or server code.
    let reference: Vec<u8> = (0..buffer.len() + 250).map(|i| (i % 251) as u8).collect();
    for offset in (0..SIZE).step_by(buffer.len()) {
        let len = buffer.len().min(SIZE - offset);
        source.read_exact(&mut buffer[..len])?;
        let start = offset % 251;
        anyhow::ensure!(
            buffer[..len] == reference[start..start + len],
            "mismatch at block {offset}"
        );
    }
    assert_eq!(source.read(&mut buffer)?, 0);
    Ok(())
}

#[test]
fn verification_reports_corruption_after_the_first_block() {
    let mut data = host::bytes(0, 2 * 65536);
    data[65536] ^= 1;
    let error = check_bytes(data.as_slice()).unwrap_err();
    assert_eq!(error.to_string(), "mismatch at block 65536");
}

async fn echoes(
    tab: &Session,
    events: &SessionEvents,
    separate: Option<&SessionEvents>,
    transferring: bool,
) -> anyhow::Result<(usize, u128, u128)> {
    let mut times = Vec::new();
    let mut complete = false;
    let mut done = 0;
    while !complete {
        let tag = (times.len() as u64 | (u64::from(transferring) << 63)).to_be_bytes();
        let mut remaining = tag.as_slice();
        let start = Instant::now();
        tab.write(tag.to_vec()).unwrap();
        while !remaining.is_empty() {
            let next = async {
                if let Some(files) = separate {
                    tokio::select! {
                        biased;
                        event=files.recv()=>event,
                        event=events.recv()=>event,
                    }
                } else {
                    events.recv().await
                }
            };
            match timeout(Duration::from_secs(5), next).await?? {
                Event::Output(data) => {
                    assert!(!data.is_empty() && remaining.starts_with(&data));
                    remaining = &remaining[data.len()..];
                }
                Event::Progress(Progress::Running {
                    done: count, total, ..
                }) if transferring => {
                    assert_eq!(total, SIZE as u64);
                    assert!(count >= done && count <= total);
                    done = count;
                }
                Event::TransferOutcome(_) if transferring => complete = true,
                Event::FileError(error) => anyhow::bail!("transfer failed: {error}"),
                _ => anyhow::bail!("unexpected event during echo"),
            }
        }
        if complete {
            break;
        }
        times.push(start.elapsed().as_micros());
        if !transferring && times.len() == 128 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    if transferring {
        assert_eq!(done, SIZE as u64);
        anyhow::ensure!(!times.is_empty(), "no echoes completed during the transfer");
    }
    times.sort_unstable();
    let p95 = times[(times.len() * 95).div_ceil(100) - 1];
    Ok((times.len(), p95, *times.last().unwrap()))
}

#[path = "interrupted/host.rs"]
mod host;

use anyhow::{Context, Result, ensure};
use russh_sftp::client::{Config as SftpConfig, SftpSession};
use rusterm_sftp_engine::{Conflict, Files, UploadSource};
use rusterm_ssh_engine::{AuthMethod, Config, KeepAliveConfig, SshSession};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_util::bytes::{Bytes, BytesMut};
use tokio_util::sync::CancellationToken;

#[cfg(not(windows))]
use tokio::time::sleep_until;

const SIZE: usize = 4 * 1024 * 1024 + 17;
const NAME: &str = "payload.bin";

#[cfg(windows)]
type Alarm = (Instant, tokio::sync::oneshot::Sender<()>);

#[cfg(windows)]
struct RelayClock(std::sync::mpsc::SyncSender<Alarm>);

#[cfg(windows)]
impl RelayClock {
    fn new() -> Self {
        let (send, alarms) = std::sync::mpsc::sync_channel::<Alarm>(1);
        tokio::task::spawn_blocking(move || {
            while let Ok((due, ready)) = alarms.recv() {
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                let _ = ready.send(());
            }
        });
        Self(send)
    }

    async fn wait(&self, due: Instant) {
        if due <= Instant::now() {
            return;
        }
        // Either clock can wake up late under CPU load. Only the relay owns
        // the socket, and each alarm can wake only its own packet.
        let (ready, alarm) = tokio::sync::oneshot::channel();
        if self.0.try_send((due, ready)).is_ok() {
            tokio::select! {
                Ok(()) = alarm => {}
                _ = tokio::time::sleep_until(due) => {}
            }
        } else {
            tokio::time::sleep_until(due).await;
        }
    }
}

// Delay each byte stream in order, not each read or write request. Sleeping
// inside the SFTP handler would serialize independent outstanding requests.
async fn relay(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    delay: Duration,
    late: Arc<AtomicU64>,
) -> std::io::Result<()> {
    let (tx, mut rx) = mpsc::channel(128);
    let read = queue_packets(&mut from, tx, delay);
    let write = async move {
        #[cfg(windows)]
        let clock = RelayClock::new();
        #[cfg(windows)]
        let sleep_until = |due| clock.wait(due);
        while let Some((due, bytes)) = rx.recv().await {
            sleep_until(due).await;
            late.fetch_max(due.elapsed().as_micros() as u64, Ordering::Relaxed);
            to.write_all(&bytes).await?;
        }
        to.shutdown().await
    };
    tokio::try_join!(read, write)?;
    Ok(())
}

async fn forward(
    listener: std::net::TcpListener,
    destination: u16,
    delay: Duration,
    late: Arc<AtomicU64>,
) -> Result<()> {
    let listener = TcpListener::from_std(listener)?;
    let (client, _) = timeout(Duration::from_secs(8), listener.accept()).await??;
    let remote = TcpStream::connect(("127.0.0.1", destination)).await?;
    client.set_nodelay(true)?;
    remote.set_nodelay(true)?;
    let (a, b) = client.into_split();
    let (c, d) = remote.into_split();
    tokio::try_join!(
        relay(a, d, delay / 2, late.clone()),
        relay(c, b, delay / 2, late)
    )?;
    Ok(())
}

fn delayed_port(destination: u16, delay: Duration, late: Arc<AtomicU64>) -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    // Both SSH peers use the test runtime. A busy peer must not also stop
    // the simulated network from reading bytes or releasing due packets.
    tokio::spawn(async move {
        let stop = CancellationToken::new();
        let _guard = stop.clone().drop_guard();
        let worker = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let serve = forward(listener, destination, delay, late);
            runtime
                .block_on(stop.run_until_cancelled(serve))
                .unwrap_or(Ok(()))
        });
        use std::io::ErrorKind;
        if let Err(error) = worker.await.map_err(anyhow::Error::from).and_then(|r| r)
            && !matches!(
                error.downcast_ref::<std::io::Error>().map(|e| e.kind()),
                Some(
                    ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionReset
                        | ErrorKind::BrokenPipe
                )
            )
        {
            eprintln!("loopback relay stopped: {error:#}");
        }
    });
    Ok(port)
}

#[tokio::test]
async fn relay_forwards_while_the_client_executor_is_busy() -> Result<()> {
    use std::io::Read;

    let target = TcpListener::bind("127.0.0.1:0").await?;
    let delay = Duration::from_millis(30);
    let port = delayed_port(target.local_addr()?.port(), delay, Arc::default())?;
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port))?;
    client.set_read_timeout(Some(Duration::from_secs(2)))?;
    let (mut peer, _) = timeout(Duration::from_secs(2), target.accept()).await??;
    let sent = Instant::now();
    peer.write_all(b"echo").await?;
    // This synchronous read holds the only client worker until the relay writes.
    let mut reply = [0; 4];
    client.read_exact(&mut reply)?;
    assert_eq!(&reply, b"echo");
    assert!(sent.elapsed() >= delay / 2);
    Ok(())
}

async fn connect(
    server: &host::Endpoint,
    delay: Duration,
    late: Arc<AtomicU64>,
) -> Result<SshSession> {
    let port = delayed_port(server.port, delay, late)?;
    Ok(SshSession::connect(Config {
        host: "127.0.0.1".into(),
        port,
        username: "test".into(),
        auth: AuthMethod::WithPassword {
            password: "test".into(),
        },
        fingerprint: Some(server.pin.clone()),
        connect_timeout: Duration::from_secs(8),
        auth_timeout: Duration::from_secs(8),
        keep_alive_cfg: KeepAliveConfig {
            interval: Duration::from_secs(10),
            max_attempts: 3,
        },
    })
    .await?)
}

async fn files(ssh: &SshSession, window: usize) -> Result<Files> {
    let config = SftpConfig {
        max_concurrent_reads: window,
        max_concurrent_writes: window,
        ..Default::default()
    };
    Ok(SftpSession::new_with_config(ssh.open_sftp().await?, config)
        .await?
        .into())
}

async fn queue_packets(
    from: &mut (impl AsyncRead + Unpin),
    tx: mpsc::Sender<(Instant, Bytes)>,
    delay: Duration,
) -> std::io::Result<()> {
    const CHUNK: usize = 64 * 1024;
    let mut buffer = BytesMut::with_capacity(CHUNK);
    loop {
        // The writer can still own earlier slices while the next read is pending.
        if buffer.capacity() == 0 && !buffer.try_reclaim(CHUNK) {
            buffer = BytesMut::with_capacity(CHUNK);
        }
        if from.read_buf(&mut buffer).await? == 0 {
            return Ok(());
        }
        let due = Instant::now() + delay;
        if tx.send((due, buffer.split().freeze())).await.is_err() {
            return Ok(());
        }
    }
}

#[tokio::test]
async fn queued_relay_bytes_survive_refills_and_backpressure() {
    let data = host::bytes(17, 3 * 65536 + 19);
    let (tx, mut rx) = mpsc::channel(1);
    let mut source = data.as_slice();
    let delay = Duration::from_millis(75);
    let earliest = Instant::now() + delay;
    let read = queue_packets(&mut source, tx, delay);
    let drain = async {
        let mut packets = Vec::new();
        let mut previous = earliest;
        while let Some((due, bytes)) = rx.recv().await {
            assert!(due >= previous);
            assert!((1..=65536).contains(&bytes.len()));
            previous = due;
            packets.push(bytes);
        }
        assert_eq!(packets.len(), 4);
        assert_eq!(packets.concat(), data);
    };
    let (result, ()) = tokio::join!(read, drain);
    result.unwrap();
}

// A synchronous filesystem call in the transfer must not stop the probe
// from reading an echo that has already reached the client.
async fn run_copy(copy: impl Future<Output = Result<()>> + Send + 'static) -> Result<()> {
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(copy);
    tasks.join_next().await.context("missing transfer task")??
}

#[tokio::test]
async fn cancelling_the_probe_aborts_its_transfer() {
    let stopped = CancellationToken::new();
    let guard = stopped.clone().drop_guard();
    let (ready, started) = tokio::sync::oneshot::channel();
    let probe = tokio::spawn(run_copy(async move {
        let _guard = guard;
        ready.send(tokio::task::id()).unwrap();
        std::future::pending().await
    }));
    assert_ne!(started.await.unwrap(), probe.id());
    probe.abort();
    assert!(probe.await.unwrap_err().is_cancelled());
    timeout(Duration::from_secs(3), stopped.cancelled())
        .await
        .unwrap();
}

async fn watch_copy(
    copy: impl Future<Output = Result<()>>,
    mut bytes: tokio::sync::watch::Receiver<u64>,
    idle: Duration,
) -> Result<()> {
    tokio::pin!(copy);
    loop {
        let done = *bytes.borrow_and_update();
        if done == SIZE as u64 {
            // The final flush and publication have no more byte counts to report.
            return copy.await;
        }
        tokio::select! {
            result = &mut copy => return result,
            next = timeout(idle, bytes.changed()) => {
                if next.with_context(|| format!("no SFTP progress after {done} bytes"))?.is_err() {
                    return copy.await;
                }
            }
        }
    }
}

#[tokio::test]
async fn a_stalled_copy_times_out_even_with_a_responsive_shell() {
    let (_tx, rx) = tokio::sync::watch::channel(17);
    let err = watch_copy(std::future::pending(), rx, Duration::ZERO)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "no SFTP progress after 17 bytes");
}

#[tokio::test]
async fn final_progress_still_waits_for_publication_errors() {
    let (_tx, rx) = tokio::sync::watch::channel(SIZE as u64);
    let failure = async {
        tokio::task::yield_now().await;
        anyhow::bail!("publication failed")
    };
    let err = watch_copy(failure, rx, Duration::ZERO).await.unwrap_err();
    assert_eq!(err.to_string(), "publication failed");
}

async fn sample(
    upload: bool,
    rtt: u64,
    window: usize,
    dir: &std::path::Path,
    payload: &[u8],
) -> Result<()> {
    let path = dir.join(NAME);
    let endpoint = host::Endpoint::bind().await?;
    let _peer = endpoint.accept(None);
    let late = Arc::new(AtomicU64::new(0));
    let ssh = connect(&endpoint, Duration::from_millis(rtt), late.clone())
        .await
        .context("SSH connection")?;
    let (mut shell, fs) = timeout(Duration::from_secs(30), async {
        let shell = ssh.open_shell(80, 24).await?;
        let fs = files(&ssh, window).await?;
        Ok::<_, anyhow::Error>((shell, fs))
    })
    .await
    .context("opening shell and SFTP channels")??;
    let token = CancellationToken::new();
    let (advance, bytes) = tokio::sync::watch::channel(0);
    let start = Instant::now();
    let mut samples = vec![];
    let mut peak = (0, 0);
    let elapsed = {
        let path = path.clone();
        let destination = dir.to_owned();
        let copy = run_copy(async move {
            let mut last = 0;
            let progress = |done, total| {
                assert_eq!(total, SIZE as u64);
                assert!(done >= last && done <= total);
                if done > last {
                    advance.send_replace(done);
                    last = done;
                }
            };
            if upload {
                // Path checks can block the runtime worker that drives SSH.
                let source =
                    tokio::task::spawn_blocking(move || UploadSource::inspect(path)).await??;
                fs.upload("/", &source, &token, Conflict::Stop, progress)
                    .await
            } else {
                fs.download("/", NAME, &destination, &token, Conflict::Stop, progress)
                    .await
            }?;
            assert_eq!(last, SIZE as u64);
            Ok(())
        });
        let copy = watch_copy(copy, bytes, Duration::from_secs(30));
        tokio::pin!(copy);
        loop {
            let tag = (samples.len() as u64).to_be_bytes();
            late.store(0, Ordering::Relaxed);
            let sent = Instant::now();
            let echo = async {
                shell.input.write(tag.to_vec()).await?;
                let mut left = tag.as_slice();
                while !left.is_empty() {
                    let bytes = shell.output.recv().await?.context("closed shell")?;
                    ensure!(!bytes.is_empty() && left.starts_with(&bytes));
                    left = &left[bytes.len()..];
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                result=&mut copy => {result?; break start.elapsed();}
                result = timeout(Duration::from_secs(5), echo) => {
                    result.context("shell echo")??;
                    let elapsed = sent.elapsed().as_micros();
                    if elapsed > peak.0 {
                        peak = (elapsed, late.load(Ordering::Relaxed));
                    }
                    samples.push(elapsed);
                }
            }
        }
    };
    if upload {
        assert!(endpoint.upload.published.get().map(Vec::as_slice) == Some(payload));
    } else {
        assert!(std::fs::read(&path)? == payload);
    }
    ensure!(!samples.is_empty());
    samples.sort_unstable();
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    let direction = if upload { "upload" } else { "download" };
    println!(
        "window_sample direction={direction} rtt_ms={rtt} depth={window} elapsed_us={} echoes={} p95_us={p95} max_us={} relay_late_at_max_us={}",
        elapsed.as_micros(),
        samples.len(),
        peak.0,
        peak.1
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "times SFTP and interactive shell traffic over delayed loopback SSH"]
async fn compare_request_windows() -> Result<()> {
    let default = SftpConfig::default();
    assert_eq!(
        (default.max_concurrent_reads, default.max_concurrent_writes),
        (16, 16)
    );
    let payload = host::bytes(0, SIZE);
    let source = tempfile::tempdir()?;
    std::fs::write(source.path().join(NAME), &payload)?;
    let depths = [8, 16, 32];
    for round in 0..depths.len() {
        for rtt in [30, 80, 150] {
            for upload in [false, true] {
                for i in 0..depths.len() {
                    let depth = depths[(i + round) % depths.len()];
                    let destination = (!upload).then(tempfile::tempdir).transpose()?;
                    let dir = destination.as_ref().unwrap_or(&source);
                    let direction = if upload { "upload" } else { "download" };
                    let run = sample(upload, rtt, depth, dir.path(), &payload);
                    timeout(Duration::from_secs(120), run)
                        .await
                        .context("overall SFTP case deadline")
                        .and_then(|result| result)
                        .with_context(|| {
                            format!("{direction} round={round} rtt_ms={rtt} depth={depth}")
                        })?;
                }
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn cancel_after_first_data_with_reads_outstanding() -> Result<()> {
    for depth in [8, 16, 32] {
        timeout(Duration::from_secs(8), cancel_partial(depth)).await??;
    }
    Ok(())
}

async fn cancel_partial(depth: usize) -> Result<()> {
    let endpoint = host::Endpoint::bind().await?;
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let _peer = endpoint.accept(Some(gate.clone()));
    let ssh = connect(&endpoint, Duration::from_millis(30), Arc::default()).await?;
    let fs = files(&ssh, depth).await?;
    let dir = tempfile::tempdir()?;
    let token = CancellationToken::new();
    {
        let copy = fs.download("/", NAME, dir.path(), &token, Conflict::Stop, |_, _| {});
        tokio::pin!(copy);
        loop {
            tokio::select! {
                result = &mut copy => anyhow::bail!("transfer ended before cancellation: {result:?}"),
                _ = tokio::time::sleep(Duration::from_millis(5)) => {
                    // On Windows a directory listing can retain the size from before the open write.
                    if let Some(first) = std::fs::read_dir(dir.path())?.next() {
                        let size = std::fs::File::open(first?.path())?.metadata()?.len();
                        if size > 0 {
                            ensure!(size < SIZE as u64);
                            break;
                        }
                    }
                }
            }
        }
        token.cancel();
        let err = copy.await.unwrap_err();
        assert_eq!(err.to_string(), rusterm_i18n::transfer_cancelled());
    }
    gate.notify_one();
    assert!(std::fs::read_dir(dir.path())?.next().is_none());
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn relay_waits_for_the_deadline_and_immediately_forwards_overdue_packets() {
    let clock = RelayClock::new();
    let due = Instant::now() + Duration::from_millis(5);
    clock.wait(due).await;
    assert!(Instant::now() >= due);
    tokio::select! {
        biased;
        _ = clock.wait(due) => {}
        _ = std::future::ready(()) => panic!("overdue packet queued another timer"),
    }
}

#[cfg(windows)]
#[tokio::test]
async fn a_stalled_timer_cannot_hold_up_the_relay_or_wake_the_next_packet() {
    let (sender, alarms) = std::sync::mpsc::sync_channel(1);
    let clock = RelayClock(sender);
    // Keep the first alarm queued so the second packet also sees a full queue.
    for _ in 0..2 {
        let due = Instant::now() + Duration::from_millis(5);
        timeout(Duration::from_secs(2), clock.wait(due))
            .await
            .unwrap();
        assert!(Instant::now() >= due);
    }
    let (_, stale) = alarms.try_recv().unwrap();
    assert!(stale.send(()).is_err());
}

#[cfg(windows)]
#[tokio::test]
async fn cancelling_a_wait_releases_its_alarm() {
    let (sender, alarms) = std::sync::mpsc::sync_channel(1);
    let clock = RelayClock(sender);
    tokio::select! {
        biased;
        _ = clock.wait(Instant::now() + Duration::from_secs(60)) => panic!("early delivery"),
        _ = std::future::ready(()) => {}
    }
    let (_, stale) = alarms.try_recv().unwrap();
    assert!(stale.send(()).is_err());
}

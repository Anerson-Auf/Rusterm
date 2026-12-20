#[path = "interrupted/host.rs"]
mod host;

use host::Endpoint;
use rusterm_session::{
    Event, FileAction, Job, Profile, Progress, Session, SessionEvents, SessionManager,
    SessionState, Target,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Notify, time::timeout};
use tokio_util::sync::CancellationToken;

const SIZE: usize = 512 * 1024 + 17;

#[tokio::test]
async fn buffered_file_requests_leave_a_turn_for_the_shell() {
    use russh_sftp::{protocol::SftpHandle, server::Handler};

    let mut server = host::Payload::default();
    let handle = || SftpHandle::from("staging.part".to_owned());
    for offset in 0..8 {
        server
            .write(offset, handle(), offset.into(), vec![offset as u8])
            .await
            .unwrap();
    }

    let read = server.read(8, handle(), 0, 8);
    tokio::pin!(read);
    tokio::select! {
        biased;
        _ = &mut read => panic!("a ninth request ran without yielding"),
        _ = std::future::ready(()) => {}
    }
    assert_eq!(read.await.unwrap().data, [0, 1, 2, 3, 4, 5, 6, 7]);
}

struct Client {
    tab: Session,
    events: SessionEvents,
    dir: tempfile::TempDir,
    resume: Arc<Notify>,
    cancel: CancellationToken,
    pause: rusterm_session::Pause,
}

impl Client {
    async fn start(manager: &SessionManager, server: &Endpoint) -> anyhow::Result<Self> {
        let resume = Arc::new(Notify::new());
        let _server = server.accept(Some(resume.clone()));
        let (tab, events) = manager.start(
            Target::Ssh {
                profile: Profile {
                    host: "127.0.0.1".into(),
                    port: server.port,
                    user: "ops".into(),
                    key: None,
                },
                secret: "test".into(),
                pin: Some(server.pin.clone()),
            },
            Default::default(),
        );
        loop {
            match events.recv().await? {
                Event::State(SessionState::Ready) => break,
                Event::State(state) if !state.closed() => {}
                _ => anyhow::bail!("session not ready"),
            }
        }
        let cancel = CancellationToken::new();
        let pause = rusterm_session::Pause::default();
        let dir = tempfile::tempdir()?;
        tab.files
            .send(Job {
                waiting: None,
                conflict: Default::default(),
                pause: Some(pause.clone()),
                directory: "/".into(),
                action: FileAction::Download("payload.bin".into(), dir.path().to_owned()),
                cancel: cancel.clone(),
            })
            .await
            .unwrap();
        Ok(Self {
            tab,
            events,
            dir,
            resume,
            cancel,
            pause,
        })
    }

    async fn running(&self) -> anyhow::Result<()> {
        assert!(
            matches!(self.events.recv().await?,Event::Progress(Progress::Running{done:0,total,..}) if total==SIZE as u64)
        );
        Ok(())
    }

    async fn waiting(&self) -> anyhow::Result<()> {
        assert!(matches!(
            self.events.recv().await?,
            Event::Progress(Progress::Waiting)
        ));
        self.tab.write(b"shell".to_vec()).unwrap();
        assert!(matches!(self.events.recv().await?,Event::Output(data) if data.as_ref()==b"shell"));
        assert_eq!(std::fs::read_dir(self.dir.path())?.count(), 0);
        Ok(())
    }

    async fn finish(&self) -> anyhow::Result<()> {
        self.resume.notify_one();
        loop {
            match self.events.recv().await? {
                Event::TransferOutcome(_) => break,
                Event::Progress(Progress::Running { .. }) => {}
                Event::FileError(error) => anyhow::bail!(error),
                _ => anyhow::bail!("unexpected event during transfer"),
            }
        }
        assert!(std::fs::read(self.dir.path().join("payload.bin"))? == host::bytes(0, SIZE));
        Ok(())
    }
}

#[tokio::test]
async fn limits_are_shared_by_sessions_and_cancelled_waiters_leave_no_files() -> anyhow::Result<()>
{
    timeout(Duration::from_secs(30), async {
        let manager = SessionManager::new(tokio::runtime::Handle::current());
        let a = Endpoint::bind().await?;
        let b = Endpoint::bind().await?;
        let c = Endpoint::bind().await?;
        let one = Client::start(&manager, &a).await?;
        one.running().await?;
        let two = Client::start(&manager, &a).await?;
        two.running().await?;
        let same_server = Client::start(&manager, &a).await?;
        same_server.waiting().await?;
        let three = Client::start(&manager, &b).await?;
        three.running().await?;
        let four = Client::start(&manager, &b).await?;
        four.running().await?;
        let global = Client::start(&manager, &c).await?;
        global.waiting().await?;
        global.cancel.cancel();
        assert!(matches!(
            global.events.recv().await?,
            Event::TransferCancelled
        ));
        assert_eq!(std::fs::read_dir(global.dir.path())?.count(), 0);
        one.pause.set(true);
        one.resume.notify_one();
        loop {
            match one.events.recv().await? {
                Event::Progress(Progress::Paused { done, total }) => {
                    assert!(done > 0 && done < total);
                    break;
                }
                Event::Progress(Progress::Running { .. }) => {}
                _ => anyhow::bail!("expected a paused download"),
            }
        }
        assert!(!one.dir.path().join("payload.bin").exists());
        one.tab.write(b"shell".to_vec()).unwrap();
        assert!(matches!(one.events.recv().await?,Event::Output(data) if data.as_ref()==b"shell"));
        same_server.running().await?;
        one.pause.set(false);
        assert!(matches!(
            one.events.recv().await?,
            Event::Progress(Progress::Waiting)
        ));
        same_server.finish().await?;
        for client in [&one, &two, &three, &four] {
            client.finish().await?;
        }
        manager.shutdown().await;
        Ok(())
    })
    .await?
}

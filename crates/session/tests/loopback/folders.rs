use super::*;
use rusterm_session::{Event, FileAction, Job, Progress, SessionManager, SessionState, Target};
use rusterm_sftp_engine::{Conflict, CopyOutcome, Direction, Entry, FolderCopy};
use std::{collections::HashSet, fs};

#[derive(Default)]
pub(super) struct Disk {
    pub opens: usize,
    pub cut: Option<std::net::TcpStream>,
    pub dirs: HashSet<Vec<u8>>,
    pub files: HashMap<Vec<u8>, Vec<u8>>,
}

impl Disk {
    pub fn attrs(&self, name: &[u8]) -> Result<FileAttributes, StatusCode> {
        let mut attrs = FileAttributes::empty();
        if self.dirs.contains(name) {
            attrs.set_dir(true);
        } else {
            let bytes = self.files.get(name).ok_or(StatusCode::NoSuchFile)?;
            attrs.set_regular(true);
            attrs.size = Some(bytes.len() as u64);
        }
        Ok(attrs)
    }

    pub fn listing(&self, id: u32, parent: &[u8]) -> Result<Name, StatusCode> {
        assert!(self.dirs.contains(parent));
        let mut files = Vec::new();
        for path in self.dirs.iter().chain(self.files.keys()) {
            let Some(name) = path.strip_prefix(parent).and_then(|s| s.strip_prefix(b"/")) else {
                continue;
            };
            if name.contains(&b'/') {
                continue;
            }
            let mut item = File::dummy(name.to_vec());
            item.attrs = self.attrs(path)?;
            files.push(item);
        }
        if parent == b"/logs.v1" {
            let mut link = File::dummy("link");
            link.attrs = FileAttributes::empty();
            link.attrs.set_symlink(true);
            files.extend([link, File::dummy("../escape")]);
        }
        if files.is_empty() {
            return Err(StatusCode::Eof);
        }
        Ok(Name { id, files })
    }
}

#[tokio::test]
async fn copies_a_tree_both_ways_without_merging_or_following_links() -> anyhow::Result<()> {
    timeout(Duration::from_secs(25), exercise()).await?
}

#[tokio::test]
async fn successful_upload_survives_a_denied_directory_refresh() -> anyhow::Result<()> {
    let (port, pin, server) = loopback_server().await?;
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: profile(port),
            secret: "test".into(),
            pin: Some(pin),
        },
        Default::default(),
    );
    let dir = tempfile::tempdir()?;
    let local = dir.path().join("item");
    fs::write(&local, b"saved")?;
    let send = |action| {
        tab.files.send(Job {
            waiting: None,
            directory: "/inbox".into(),
            action,
            pause: None,
            conflict: Conflict::Stop,
            cancel: Default::default(),
        })
    };
    let next = || async {
        loop {
            let event = timeout(Duration::from_secs(8), events.recv()).await??;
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
    let upload = || FileAction::Upload(rusterm_sftp_engine::UploadSource::chosen(local.clone()));
    send(upload()).await.unwrap();
    match next().await? {
        Event::TransferOutcome(CopyOutcome::Copied) => {}
        Event::FileError(error) => anyhow::bail!("copy failed: {error}"),
        _ => anyhow::bail!("expected a confirmed copy"),
    }
    send(FileAction::Refresh).await.unwrap();
    assert!(matches!(next().await?, Event::FileError(_)));
    send(upload()).await.unwrap();
    assert!(matches!(next().await?, Event::FileError(_)));
    manager.shutdown().await;
    server.abort();
    Ok(())
}

async fn exercise() -> anyhow::Result<()> {
    let (port, pin, server) = loopback_server().await?;
    let manager = SessionManager::new(tokio::runtime::Handle::current());
    let (tab, events) = manager.start(
        Target::Ssh {
            profile: profile(port),
            secret: "test".into(),
            pin: Some(pin),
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
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("logs.v1");
    let bytes = (0..160_001).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    fs::create_dir_all(root.join("архив/empty"))?;
    fs::write(root.join(".config"), b"abc")?;
    fs::write(root.join("архив/данные.bin"), &bytes)?;
    fs::write(root.join("zero"), b"")?;
    let total = bytes.len() as u64 + 3;
    for (direction, conflict) in [
        (Direction::Upload, Conflict::Stop),
        (Direction::Download, Conflict::Skip),
        (Direction::Download, Conflict::KeepBoth),
    ] {
        let copy = if direction == Direction::Upload {
            let (_, rusterm_sftp_engine::local::Dropped::Folder(copy)) =
                rusterm_sftp_engine::local::Dropped::inspect(root.clone())?
            else {
                anyhow::bail!("expected a dropped directory")
            };
            copy
        } else {
            FolderCopy {
                direction,
                local: dir.path().to_owned(),
                item: Entry {
                    name: "logs.v1".into(),
                    directory: true,
                    stamp: None,
                    size: 0,
                    hidden: false,
                },
            }
        };
        tab.files
            .send(Job {
                waiting: None,
                directory: "/".into(),
                action: FileAction::CopyFolder(copy),
                pause: Some(Default::default()),
                conflict,
                cancel: Default::default(),
            })
            .await
            .unwrap();
        let mut count = 0;
        let outcome = loop {
            match events.recv().await? {
                Event::Progress(Progress::Running {
                    done,
                    total: expected,
                    ..
                }) => {
                    assert!(done >= count && done <= total);
                    assert_eq!(expected, total);
                    count = done;
                }
                Event::TransferOutcome(result) => break result,
                Event::FileError(error) => anyhow::bail!(error),
                _ => anyhow::bail!("unexpected folder event"),
            }
        };
        let expected = match conflict {
            Conflict::Stop => CopyOutcome::Folder {
                name: "logs.v1".into(),
                files: 3,
                omitted: 0,
            },
            Conflict::Skip => CopyOutcome::Skipped,
            Conflict::KeepBoth => CopyOutcome::Folder {
                name: "logs.v1 (1)".into(),
                files: 3,
                omitted: 2,
            },
        };
        assert_eq!(outcome, expected);
        assert_eq!(count, if conflict == Conflict::Skip { 0 } else { total });
        if direction == Direction::Upload {
            fs::write(root.join(".config"), b"updated locally")?;
        }
    }
    let copy = dir.path().join("logs.v1 (1)");
    assert!(copy.join("архив/empty").is_dir());
    assert_eq!(fs::read(root.join(".config"))?, b"updated locally");
    assert_eq!(fs::read(copy.join(".config"))?, b"abc");
    assert_eq!(fs::read(copy.join("zero"))?, b"");
    assert!(fs::read(copy.join("архив/данные.bin"))? == bytes);
    assert!(!copy.join("link").exists());
    assert!(!dir.path().join("escape").exists());
    manager.shutdown().await;
    server.abort();
    Ok(())
}

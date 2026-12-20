use crate::local;
use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, TempPath};
use tokio::{fs::File, task::spawn_blocking};
use tokio_util::sync::CancellationToken;

pub(super) async fn create(
    destination: &Path,
    part: Option<String>,
    cancel: &CancellationToken,
) -> Result<NamedTempFile> {
    let folder = destination.to_owned();
    let stop = cancel.child_token();
    let _guard = stop.clone().drop_guard();
    spawn_blocking(move || {
        local::folder(&folder)?;
        let mut builder = tempfile::Builder::new();
        if let Some(name) = &part {
            builder.prefix(name).rand_bytes(0).disable_cleanup(true);
        }
        ensure!(!stop.is_cancelled(), tr::transfer_cancelled());
        Ok(builder.tempfile_in(&folder)?)
    })
    .await?
}

pub(super) async fn publish(
    file: File,
    temp: TempPath,
    target: PathBuf,
    total: u64,
    cancel: &CancellationToken,
) -> Result<()> {
    // A queued blocking job can outlive the session future that submitted it.
    let stop = cancel.child_token();
    let _guard = stop.clone().drop_guard();
    spawn_blocking(move || {
        drop(file);
        local::folder(target.parent().context(tr::invalid_file())?)?;
        let meta = local::metadata(&temp)?;
        ensure!(meta.is_file() && meta.len() == total, tr::item_changed());
        ensure!(!stop.is_cancelled(), tr::transfer_cancelled());
        temp.persist_noclobber(target)
            .map_err(|error| error.error)
            .context(tr::save_download())?;
        Ok(())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};
    use tokio::runtime::Builder;

    // Occupy the only blocking worker until the sender drops. A disk operation
    // must yield to the session before the worker becomes available.
    fn hold_worker() -> mpsc::Sender<()> {
        let (release, gate) = mpsc::channel();
        spawn_blocking(move || {
            let _ = gate.recv();
        });
        release
    }

    #[test]
    fn cancelled_create_does_not_leave_a_recovery_part() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()?;
        runtime.block_on(async {
            let cancel = CancellationToken::new();
            let busy = hold_worker();
            let create = create(dir.path(), Some("queued.part".into()), &cancel);
            tokio::pin!(create);
            tokio::select! {
                biased;
                _ = &mut create => panic!("file creation ran on the session task"),
                _ = std::future::ready(()) => {}
            }
            cancel.cancel();
            drop(busy);
            assert_eq!(
                create.await.unwrap_err().to_string(),
                tr::transfer_cancelled()
            );
            assert!(!dir.path().join("queued.part").exists());
            Ok(())
        })
    }

    #[test]
    fn dropping_a_queued_publish_keeps_the_partial_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let runtime = Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()?;
        runtime.block_on(async {
            let cancel = CancellationToken::new();
            let target = dir.path().join("result");
            let (file, temp) = create(dir.path(), Some("saved.part".into()), &cancel)
                .await?
                .into_parts();
            let busy = hold_worker();
            {
                let publish = publish(File::from_std(file), temp, target.clone(), 0, &cancel);
                tokio::pin!(publish);
                tokio::select! {
                    biased;
                    _ = &mut publish => panic!("publication ran on the session task"),
                    _ = std::future::ready(()) => {}
                }
            }
            drop(busy);
            spawn_blocking(|| ()).await?;
            assert!(!target.exists());
            assert!(dir.path().join("saved.part").is_file());
            assert!(!cancel.is_cancelled());
            Ok(())
        })
    }

    #[tokio::test]
    async fn a_late_conflict_does_not_replace_the_destination() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cancel = CancellationToken::new();
        let target = dir.path().join("result");
        let (file, temp) = create(dir.path(), None, &cancel).await?.into_parts();
        let part = temp.to_owned();
        fs::write(&target, b"other client")?;
        assert!(
            publish(File::from_std(file), temp, target.clone(), 0, &cancel)
                .await
                .is_err()
        );
        assert_eq!(fs::read(target)?, b"other client");
        assert!(!part.exists());
        Ok(())
    }
}

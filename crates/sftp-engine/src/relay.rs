use super::*;

impl Files {
    /// Stream one regular file through this client without a local staging file.
    pub async fn relay(
        &self,
        source: &str,
        item: &Entry,
        destination: (&Files, &str),
        cancel: &CancellationToken,
        policy: Conflict,
        progress: impl Monitor,
    ) -> Result<CopyOutcome> {
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        ensure!(!item.directory, tr::invalid_file());
        let (to, folder) = destination;
        let source = self.checked_folder(source).await?;
        let path = join(source, &item.name)?;
        self.check_item(&path, item).await?;
        let folder = to.checked_folder(folder).await?;
        let outcome = policy
            .resolve(&item.name, cancel, |candidate| async move {
                to.remote_occupied(&join(folder, &candidate)?).await
            })
            .await?;
        let Some(chosen) = outcome.destination(&item.name) else {
            return Ok(outcome);
        };
        let target = join(folder, chosen)?;
        let mut input = self.0.open(path.as_str()).await?;
        let initial = input.metadata().await?;
        ensure!(
            initial.file_type().is_file()
                && initial.size == Some(item.size)
                && item
                    .stamp
                    .is_none_or(|t| initial.modified().ok() == Some(t)),
            tr::item_changed()
        );
        let temp = join(folder, &format!(".rusterm-{}.part", uuid::Uuid::new_v4()))?;
        ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
        let mut output =
            to.0.open_with_flags_and_attributes(
                temp.as_str(),
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                FileAttributes {
                    permissions: Some(0o600),
                    ..Default::default()
                },
            )
            .await?;
        let recheck = || async {
            self.checked_folder(source).await?;
            self.check_item(&path, item).await?;
            to.checked_folder(folder).await?;
            to.require_free_name(&target).await
        };
        let result = async {
            let created = output.metadata().await?;
            ensure!(
                created.file_type().is_file()
                    && created.size == Some(0)
                    && created.permissions.is_some_and(|mode| mode & 0o7177 == 0),
                tr::relay_permissions()
            );
            transfer(
                &mut input,
                &mut output,
                0..item.size,
                cancel,
                progress,
                recheck,
            )
            .await?;
            output.shutdown().await?;
            let current = input.metadata().await?;
            ensure!(
                current.file_type().is_file()
                    && current.size == initial.size
                    && current.mtime == initial.mtime,
                tr::item_changed()
            );
            let finished = to.0.symlink_metadata(temp.as_str()).await?;
            ensure!(
                finished.file_type().is_file()
                    && finished.size == Some(item.size)
                    && finished.permissions == created.permissions,
                tr::incomplete_transfer()
            );
            recheck().await?;
            ensure!(!cancel.is_cancelled(), tr::transfer_cancelled());
            // Standard SFTP rename must fail on collision. Do not retry an uncertain reply.
            to.0.rename(temp.as_str(), target.as_str()).await?;
            Ok(outcome)
        }
        .await;
        drop(output);
        if result.is_err() && to.checked_folder(folder).await.is_ok() {
            let _ = to.0.remove_file(temp).await;
        }
        result
    }
}

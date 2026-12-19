use super::{CancellationToken, Result, bail, ensure, tr};
use std::io::ErrorKind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Conflict {
    #[default]
    Stop,
    Skip,
    KeepBoth,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    Skipped,
    Renamed(String),
    Folder {
        name: String,
        files: usize,
        omitted: usize,
    },
}

impl CopyOutcome {
    pub(super) fn destination<'a>(&'a self, original: &'a str) -> Option<&'a str> {
        match self {
            Self::Copied => Some(original),
            Self::Skipped => None,
            Self::Renamed(name) | Self::Folder { name, .. } => Some(name),
        }
    }
}

impl Conflict {
    pub(super) async fn resolve<F: Future<Output = Result<bool>>>(
        self,
        name: &str,
        cancel: &CancellationToken,
        occupied: impl FnMut(String) -> F,
    ) -> Result<CopyOutcome> {
        self.choose(name, false, cancel, occupied).await
    }

    pub(super) async fn choose<F: Future<Output = Result<bool>>>(
        self,
        name: &str,
        directory: bool,
        cancel: &CancellationToken,
        mut occupied: impl FnMut(String) -> F,
    ) -> Result<CopyOutcome> {
        let find = async {
            if !occupied(name.to_owned()).await? {
                return Ok(CopyOutcome::Copied);
            }
            match self {
                Self::Stop => bail!(tr::file_exists()),
                Self::Skip => return Ok(CopyOutcome::Skipped),
                Self::KeepBoth => {}
            }
            let point = name
                .rfind('.')
                .filter(|i| !directory && *i != 0 && *i + 1 < name.len())
                .unwrap_or(name.len());
            let (stem, extension) = name.split_at(point);
            for index in 1..=100 {
                let candidate = format!("{stem} ({index}){extension}");
                ensure!(candidate.len() <= 255, tr::copy_name_too_long());
                if !occupied(candidate.clone()).await? {
                    return Ok(CopyOutcome::Renamed(candidate));
                }
            }
            bail!(tr::no_free_copy_name())
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!(tr::transfer_cancelled()),
            result = find => result,
        }
    }
}

pub(super) async fn local_occupied(path: std::path::PathBuf) -> Result<bool> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn keeps_dotfiles_and_the_last_extension() -> Result<()> {
        for (original, copy) in [
            (".env", ".env (2)"),
            ("архив.tar.gz", "архив.tar (2).gz"),
            ("LICENSE", "LICENSE (2)"),
        ] {
            let selected = Conflict::KeepBoth
                .resolve(original, &CancellationToken::new(), |s| async move {
                    Ok(s != copy)
                })
                .await?;
            assert_eq!(selected.destination(original), Some(copy));
        }
        Ok(())
    }

    #[tokio::test]
    async fn cancels_lookup_and_only_retries_occupied_names() {
        let cancel = CancellationToken::new();
        let err = Conflict::KeepBoth
            .resolve("x", &cancel, |_| async { bail!("permission denied") })
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "permission denied");
        let mut probes = 0;
        let err = Conflict::KeepBoth
            .resolve("x", &cancel, |_| {
                probes += 1;
                async { Ok(true) }
            })
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), tr::no_free_copy_name());
        assert_eq!(probes, 101);
        let err = Conflict::KeepBoth
            .resolve("x", &cancel, |_| {
                cancel.cancel();
                std::future::pending()
            })
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), tr::transfer_cancelled());
    }
}

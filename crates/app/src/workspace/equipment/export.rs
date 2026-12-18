use super::{Context, Workspace, equipment, tr};
use std::path::PathBuf;

#[derive(Default)]
pub(super) enum Export {
    #[default]
    Idle,
    Saving,
    Saved(usize),
    Failed(fn() -> &'static str),
}

impl Export {
    pub fn saving(&self) -> bool {
        matches!(self, Self::Saving)
    }

    pub fn message(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Saving => Some(tr::report_saving().into()),
            Self::Saved(count) => Some(tr::report_saved(*count)),
            Self::Failed(label) => Some(label().into()),
        }
    }

    fn save(report: equipment::report::Report, mut path: PathBuf) -> Self {
        match path.extension() {
            None => {
                path.set_extension("xlsx");
            }
            Some(ext) if ext.eq_ignore_ascii_case("xlsx") => {}
            _ => return Self::Failed(tr::report_extension),
        }
        match report.save(&path) {
            Ok(count) => Self::Saved(count),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) =>
            {
                Self::Failed(tr::report_exists)
            }
            Err(_) => Self::Failed(tr::report_failed),
        }
    }
}

impl Workspace {
    pub(super) fn export_devices(&mut self, cx: &mut Context<Self>) {
        let e = &mut self.equipment;
        if e.results.indices.is_empty() || e.export.saving() || e.importing || e.confirming {
            return;
        }
        let report = e.snapshot();
        e.export = Export::Saving;
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&dir, Some("devices.xlsx"));
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move { Export::save(report, path) })
                        .await
                }
                Ok(Ok(None)) => Export::Idle,
                _ => Export::Failed(tr::report_failed),
            };
            let _ = view.update(cx, |this, cx| {
                this.equipment.export = result;
                cx.notify();
            });
        })
        .detach();
    }
}

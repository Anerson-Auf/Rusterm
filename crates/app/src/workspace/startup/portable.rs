use super::*;
use layout::{SavedWindow, WorkspaceFile};

fn capture(workspace: &Workspace, w: &Window, paths: bool) -> Option<SavedWindow> {
    let b = w.bounds();
    Some(SavedWindow {
        bounds: [
            b.origin.x.into(),
            b.origin.y.into(),
            b.size.width.into(),
            b.size.height.into(),
        ],
        layout: workspace.capture_layout()?,
        folders: if paths {
            workspace
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(index, tab)| {
                    let paths = tab.files.workspace_folders(&tab.saved_folders);
                    (tab.profile.is_some() && paths.valid()).then_some((index, paths))
                })
                .collect()
        } else {
            Default::default()
        },
        tunnels: workspace
            .tabs
            .iter()
            .enumerate()
            .flat_map(|(index, tab)| tab.tunnels.snapshot(index))
            .collect(),
    })
}

impl Workspace {
    pub(in crate::workspace) fn workspace_snapshot(
        &self,
        paths: bool,
        w: &Window,
        cx: &mut App,
    ) -> Option<WorkspaceFile> {
        let mut windows = Vec::new();
        if !self.tabs.is_empty() {
            windows.push(capture(self, w, paths)?);
        }
        for peer in self.windows.others() {
            let entry = peer.update(cx, |other, w, _| {
                if other.tabs.is_empty() {
                    Some(None)
                } else {
                    capture(other, w, paths).map(Some)
                }
            })??;
            if let Some(window) = entry {
                windows.push(window);
            }
        }
        (!windows.is_empty()).then_some(WorkspaceFile { windows })
    }

    pub(in crate::workspace) fn export_workspace(
        &mut self,
        paths: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.workspace_snapshot(paths, w, cx) else {
            self.window_notice = Some(tr::bad_layout());
            return;
        };
        let dir = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&dir, Some("workspace.json"));
        cx.spawn(async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move { file.export(&path) })
                        .await
                }
                Ok(Ok(None)) => return,
                _ => Err(anyhow::anyhow!(tr::workspace_failed())),
            };
            let _ = view.update(cx, |this, cx| {
                this.window_notice = Some(match result {
                    Ok(()) => tr::workspace_saved(),
                    Err(e)
                        if e.downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) =>
                    {
                        tr::server_file_exists()
                    }
                    Err(_) => tr::workspace_failed(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn import_workspace(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = connect::pick_path(false, cx);
        cx.spawn_in(w, async move |view, cx| {
            let Some(path) = selection.await else { return };
            let file = cx
                .background_executor()
                .spawn(async move { WorkspaceFile::import(&path) })
                .await;
            let _ = view.update_in(cx, |this, w, cx| {
                match file {
                    Ok(file) if !this.windows.opening() && !this.shutting_down => {
                        this.open_windows(false, file.windows.into(), w, cx);
                    }
                    Ok(_) => this.window_notice = Some(tr::window_busy()),
                    Err(_) => this.window_notice = Some(tr::bad_layout()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

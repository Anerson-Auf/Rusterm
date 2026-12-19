use super::*;
use rusterm_sftp_engine::{
    editor::{LIMIT, read_local_text},
    local::metadata,
};
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

const NAME: &str = "draft.txt";

pub(super) struct External {
    pub(super) dir: tempfile::TempDir,
    pub(super) changed: bool,
    _watch: Task<()>,
}

fn stamp(path: &Path) -> anyhow::Result<(u64, SystemTime)> {
    let m = metadata(path)?;
    anyhow::ensure!(m.is_file() && m.len() <= LIMIT as u64, tr::text_file_only());
    Ok((m.len(), m.modified()?))
}

fn prepare(text: &str) -> anyhow::Result<(tempfile::TempDir, (u64, SystemTime))> {
    anyhow::ensure!(text.len() <= LIMIT, tr::text_file_only());
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let dir = builder.prefix("rusterm-").tempdir()?;
    let path = dir.path().join(NAME);
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    Ok((dir, stamp(&path)?))
}

fn read(directory: &Path) -> anyhow::Result<String> {
    let (size, modified) = stamp(&directory.join(NAME))?;
    read_local_text(
        directory,
        &Entry {
            name: NAME.into(),
            stamp: Some(modified),
            size,
            hidden: false,
            directory: false,
        },
    )
}

impl Workspace {
    pub(super) fn edit_externally(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self
            .text_editor
            .as_mut()
            .filter(|p| p.mode == Mode::Editing && !p.busy && p.original.is_some())
        else {
            return;
        };
        let text = panel.field.read(cx).value();
        panel.mode = Mode::External;
        panel.busy = true;
        panel.error = None;
        self.focus.focus(w, cx);
        cx.notify();
        let data = text.clone();
        let prepare_copy = cx
            .background_executor()
            .spawn(async move { prepare(&data) });
        cx.spawn_in(w, async move |view, cx| {
            let result = prepare_copy.await;
            let _ = view.update_in(cx, |this, w, cx| {
                let Some(panel) = this
                    .text_editor
                    .as_mut()
                    .filter(|p| p.mode == Mode::External)
                else {
                    return;
                };
                panel.busy = false;
                cx.notify();
                let (dir, original) = match result {
                    Ok(value) if panel.field.read(cx).value() == text => value,
                    _ => {
                        panel.mode = Mode::Editing;
                        panel.error = Some(tr::external_failed().into());
                        panel.focus(w, cx);
                        return;
                    }
                };
                let path = dir.path().join(NAME);
                cx.open_with_system(&path);
                let watch = cx.spawn(async move |view, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let file = path.clone();
                        let current = cx
                            .background_executor()
                            .spawn(async move { stamp(&file).ok() })
                            .await;
                        if current != Some(original) {
                            let _ = view.update(cx, |this, cx| {
                                if let Some(copy) =
                                    this.text_editor.as_mut().and_then(|p| p.external.as_mut())
                                    && copy.dir.path().join(NAME) == path
                                {
                                    copy.changed = true;
                                    cx.notify();
                                }
                            });
                            break;
                        }
                    }
                });
                panel.external = Some(External {
                    dir,
                    changed: false,
                    _watch: watch,
                });
            });
        })
        .detach();
    }

    pub(super) fn finish_external(&mut self, import: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self
            .text_editor
            .as_mut()
            .filter(|p| p.mode == Mode::External && !p.busy)
        else {
            return;
        };
        let Some(copy) = &panel.external else { return };
        panel.error = None;
        cx.notify();
        if !import {
            panel.external = None;
            self.text_mode(Mode::Editing, w, cx);
            return;
        }
        let directory = copy.dir.path().to_owned();
        panel.busy = true;
        let task = cx
            .background_executor()
            .spawn(async move { read(&directory) });
        cx.spawn_in(w, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, w, cx| {
                let Some(panel) = this
                    .text_editor
                    .as_mut()
                    .filter(|p| p.mode == Mode::External)
                else {
                    return;
                };
                panel.busy = false;
                match result {
                    Ok(value) => {
                        panel
                            .field
                            .update(cx, |input, cx| input.set_value(value, w, cx));
                        panel.external = None;
                        panel.saved = false;
                        this.text_mode(Mode::Editing, w, cx);
                    }
                    Err(error) => panel.error = Some(error.to_string().chars().take(360).collect()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

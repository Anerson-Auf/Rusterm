use super::*;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Local {
    pub path: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub message: Option<String>,
    pub history: History<PathBuf>,
}

pub(super) fn read(path: Option<PathBuf>) -> anyhow::Result<(PathBuf, Vec<Entry>, usize)> {
    let path = path
        .or_else(|| dirs::download_dir().filter(|p| p.is_dir()))
        .or_else(dirs::home_dir)
        .ok_or_else(|| anyhow::anyhow!("Выбери папку на компьютере"))?;
    let mut skipped = 0;
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&path)? {
        let Some(entry) = item.ok().and_then(regular_entry) else {
            skipped += 1;
            continue;
        };
        entries.push(entry);
    }
    entries.sort_unstable_by(Entry::by_name);
    Ok((path, entries, skipped))
}

fn regular_entry(item: std::fs::DirEntry) -> Option<Entry> {
    let m = item.metadata().ok()?;
    if m.is_symlink() || !(m.is_dir() || m.is_file()) {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if m.file_attributes() & REPARSE_POINT != 0 {
            return None;
        }
    }
    let name = item.file_name().into_string().ok()?;
    if join("/", &name).is_err() {
        return None;
    }
    Some(Entry {
        name,
        directory: m.is_dir(),
        size: m.len(),
    })
}

impl Workspace {
    pub(in crate::workspace) fn refresh_downloads(
        &mut self,
        id: rusterm_session::SessionId,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self
            .tabs
            .iter()
            .find(|t| t.session.id == id)
            .and_then(|t| t.files.local.path.clone())
        {
            self.read_local(id, Some(path), Navigation::Open, cx);
        }
    }

    pub(super) fn read_local(
        &mut self,
        id: rusterm_session::SessionId,
        path: Option<PathBuf>,
        direction: Navigation,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.session.id == id) else {
            return;
        };
        let local = &mut tab.files.local;
        if local.loading || !tab.state.ready() {
            return;
        }
        local.loading = true;
        local.message = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { read(path) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == id && t.state.ready())
                else {
                    return;
                };
                let local = &mut tab.files.local;
                local.loading = false;
                match result {
                    Ok((path, entries, skipped)) => {
                        if let Some(from) = local.path.as_ref() {
                            local
                                .history
                                .arrived(from, &path, direction, &local.entries, &entries);
                        }
                        local.path = Some(path);
                        local.entries = entries;
                        local.message =
                            (skipped > 0).then(|| format!("Пропущено объектов, {skipped}"));
                        tab.files.selected_local.clear();
                    }
                    Err(e) => local.message = Some(format!("Папка недоступна. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_local(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current().map(|t| t.session.id) else {
            return;
        };
        let selection = connect::pick_path(true, cx);
        cx.spawn(async move |view, cx| {
            let Some(chosen) = selection.await else {
                return;
            };
            let _ = view.update(cx, |this, cx| {
                if this
                    .current()
                    .is_some_and(|t| t.session.id == id && !t.files.busy())
                {
                    this.read_local(id, Some(chosen), Navigation::Open, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn local_panel(
        &self,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = tab.session.id;
        let local = &tab.files.local;
        let path = local.path.clone();
        let busy = tab.files.busy();
        let parent = path.as_deref().and_then(Path::parent).map(Path::to_owned);
        let back = local.history.target(Navigation::Back).cloned();
        let forward = local.history.target(Navigation::Forward).cloned();
        let mut pane = column()
            .id("local-pane")
            .flex_1()
            .h_full()
            .bg(rgb(colors(cx).palette.panel))
            .p_2()
            .gap_2()
            .text_size(px(13.))
            .child(
                row()
                    .child(div().min_w_0().flex_1().truncate().child("Компьютер"))
                    .child(
                        icon(
                            "pick-local",
                            IconName::FolderOpen,
                            "Выбрать папку на компьютере",
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_local(cx))),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .children(
                        [
                            (
                                "local-back",
                                IconName::ChevronLeft,
                                "Назад",
                                back,
                                Navigation::Back,
                            ),
                            (
                                "local-forward",
                                IconName::ChevronRight,
                                "Вперёд",
                                forward,
                                Navigation::Forward,
                            ),
                            (
                                "local-up",
                                IconName::ArrowUp,
                                "На уровень выше",
                                parent,
                                Navigation::Open,
                            ),
                        ]
                        .map(|(key, glyph, label, target, direction)| {
                            icon(key, glyph, label)
                                .disabled(busy || target.is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(target) = target.clone() {
                                        this.read_local(id, Some(target), direction, cx);
                                    }
                                }))
                        }),
                    )
                    .child(
                        div().min_w_0().flex_1().truncate().child(
                            path.as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        ),
                    )
                    .child(
                        icon("refresh-local", IconName::RefreshCw, "Обновить")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.read_local(id, path.clone(), Navigation::Open, cx);
                            })),
                    ),
            );
        if local.loading {
            pane = pane.child(muted(cx).child("Чтение папки…"));
        } else if local.entries.is_empty() && local.message.is_none() {
            pane = pane.child(muted(cx).child("Папка пуста"));
        }
        if let Some(message) = &local.message {
            pane = pane.child(muted(cx).child(message.clone()));
        }
        let view = cx.entity();
        let list_id = ("local-files", tab.id);
        pane.child(
            uniform_list(list_id, local.entries.len(), move |range, _, cx| {
                view.update(cx, |this, cx| {
                    let Some(tab) = this.current().filter(|t| t.session.id == id) else {
                        return vec![];
                    };
                    range
                        .filter_map(|index| {
                            let entry = tab.files.local.entries.get(index)?;
                            Some(
                                Self::file_row(tab, Side::Local, entry, index, busy, cx)
                                    .test_support(),
                            )
                        })
                        .collect()
                })
            })
            .track_scroll(&local.history.scroll)
            .flex_1()
            .min_h_0(),
        )
        .when(!busy, |d| Self::drop_zone(d, Side::Local, None, cx))
        .test_support()
    }
}

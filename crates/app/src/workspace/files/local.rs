use super::*;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Local {
    pub path: Option<PathBuf>,
    pub entries: Arc<Vec<Entry>>,
    pub loading: bool,
    message: Option<LocalNotice>,
    pub history: History<PathBuf>,
}

enum LocalNotice {
    Skipped(usize),
    Error(String),
}

pub(super) fn read(path: Option<PathBuf>) -> anyhow::Result<(PathBuf, Vec<Entry>, usize)> {
    let path = path
        .or_else(|| dirs::download_dir().filter(|p| p.is_dir()))
        .or_else(dirs::home_dir)
        .ok_or_else(|| anyhow::anyhow!(tr::select_folder()))?;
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

pub(super) fn stamp(meta: &std::fs::Metadata) -> Option<std::time::SystemTime> {
    // On Windows a directory listing can lag the folder's last write after a child is removed.
    #[cfg(windows)]
    if meta.is_dir() {
        return meta.created().ok();
    }
    meta.modified().ok()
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
    let hidden = name.starts_with('.');
    #[cfg(windows)]
    let hidden = hidden || {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        m.file_attributes() & HIDDEN != 0
    };
    Some(Entry {
        hidden,
        stamp: stamp(&m),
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
        tab.files.location = None;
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
                        if local.path.as_ref() != Some(&path) {
                            tab.files.local_filter = None;
                        }
                        local.path = Some(path);
                        local.entries = Arc::new(entries);
                        local.message = (skipped > 0).then_some(LocalNotice::Skipped(skipped));
                        tab.files.selected_local.clear();
                        tab.update_filter(Side::Local, true, cx);
                    }
                    Err(e) => local.message = Some(LocalNotice::Error(e.to_string())),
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
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = tab.session.id;
        let local = &tab.files.local;
        let busy = tab.files.busy();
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
                    .child(div().min_w_0().flex_1().truncate().child(tr::computer()))
                    .child(self.filter_button(&tab.files, Side::Local, cx))
                    .child(self.new_item_button(Side::Local, busy || local.path.is_none(), cx))
                    .child(
                        icon("pick-local", IconName::FolderOpen, tr::pick_local())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.pick_local(cx))),
                    ),
            )
            .child(self.location_row(&tab.files, Side::Local, width, cx))
            .when_some(
                self.filter_bar(&tab.files, Side::Local, cx),
                |panel, bar| panel.child(bar),
            );
        let count = tab.files.count(Side::Local, local.entries.len());
        pane = Self::navigation_buttons(pane, Side::Local, cx);
        if local.loading {
            pane = pane.child(muted(cx).child(tr::loading_folder()));
        } else if count == 0 && !busy && local.message.is_none() {
            pane = pane.child(muted(cx).child(if local.entries.is_empty() {
                tr::empty_folder()
            } else {
                tr::no_files_match()
            }));
        }
        if let Some(message) = &local.message {
            pane = pane.child(muted(cx).child(match message {
                LocalNotice::Skipped(count) => tr::skipped_local(*count),
                LocalNotice::Error(error) => tr::folder_error(error),
            }));
        }
        let view = cx.entity();
        let list_id = ("local-files", tab.id);
        pane.child(
            uniform_list(list_id, count, move |range, _, cx| {
                view.update(cx, |this, cx| {
                    let Some(tab) = this.current().filter(|t| t.session.id == id) else {
                        return vec![];
                    };
                    range
                        .filter_map(|index| {
                            let index = tab.files.row_index(Side::Local, index)?;
                            let entry = tab.files.local.entries.get(index)?;
                            Some(
                                Self::file_row(tab, Side::Local, entry, index, busy, cx)
                                    .test_support(),
                            )
                        })
                        .collect()
                })
            })
            .track_scroll(tab.files.list_scroll(Side::Local))
            .flex_1()
            .min_h_0(),
        )
        .child(tab.files.selection_summary(Side::Local, cx))
        .when(!busy, |d| Self::drop_zone(d, Side::Local, None, cx))
        .test_support()
    }
}

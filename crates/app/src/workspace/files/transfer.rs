use super::*;
use rusterm_session::SessionId;
use rusterm_sftp_engine::recovery::{QueuedFile, Waiting};
use std::collections::{BTreeSet, VecDeque};

mod explorer;
#[cfg(test)]
mod refresh_tests;
pub(super) use explorer::DropReview;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Local,
    Remote,
}

impl Side {
    pub(super) fn other(self) -> Self {
        match self {
            Self::Local => Self::Remote,
            Self::Remote => Self::Local,
        }
    }
}

#[derive(Clone)]
pub(super) struct DragFile {
    id: SessionId,
    side: Side,
    name: String,
}

impl Render for DragFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .px_3()
            .py_2()
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).palette.accent))
            .rounded_md()
            .text_color(rgb(colors(cx).palette.text))
            .max_w(px(280.))
            .child(Icon::new(IconName::File).small())
            .child(div().truncate().child(self.name.clone()))
    }
}

#[derive(Default)]
pub(super) struct Queue {
    items: VecDeque<(String, FileAction)>,
    pub(super) checkpoint: Option<Waiting>,
    upload_folder: Option<String>,
    pub current: Option<String>,
    skipped: usize,
    renamed: usize,
    last_copy: Option<String>,
    folder_result: Option<Notice>,
    completed: usize,
    folders: usize,
    nested_files: usize,
    changed: bool,
    pub(super) refreshing: bool,
    refresh_started: Option<std::time::Instant>,
    omitted: usize,
}

impl Queue {
    pub(super) fn waiting_name(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(|(name, _)| name.as_str())
    }

    pub(super) fn remove_waiting(
        &mut self,
        name: &str,
        directory: &str,
        runtime: &tokio::runtime::Handle,
    ) -> bool {
        let Some(index) = self.items.iter().position(|(key, _)| key == name) else {
            return false;
        };
        self.items.remove(index);
        if let Some(waiting) = self.checkpoint.clone() {
            let parent = self.upload_folder.as_deref().and_then(|s| join(directory, s).ok());
            if let Ok(path) = join(parent.as_deref().unwrap_or(directory), name) {
                runtime.spawn(async move { let _ = waiting.remove(path).await; });
            }
        }
        true
    }

    fn uploads(
        files: impl IntoIterator<Item = (String, UploadSource)>,
        folder: Option<String>,
    ) -> Self {
        Self {
            items: files
                .into_iter()
                .map(|(name, source)| (name, FileAction::Upload(source)))
                .collect(),
            upload_folder: folder,
            ..Self::default()
        }
    }
}

impl Browser {
    fn record_outcome(&mut self, outcome: CopyOutcome) {
        match outcome {
            CopyOutcome::Copied => {}
            CopyOutcome::Folder {
                name,
                files,
                omitted,
            } => {
                self.activity.saved_as(&name);
                self.queue.folders += 1;
                self.queue.nested_files += files;
                self.queue.omitted += omitted;
                self.queue.renamed += usize::from(
                    self.queue
                        .current
                        .as_ref()
                        .is_some_and(|planned| planned != &name),
                );
                self.queue.folder_result = Some(Notice::FolderCopied(name, files, omitted));
            }
            CopyOutcome::Skipped => {
                self.activity.skipped();
                self.queue.skipped += 1;
            }
            CopyOutcome::Renamed(name) => {
                self.queue.renamed += 1;
                self.activity.saved_as(&name);
                self.queue.last_copy = Some(name);
            }
        }
    }

    fn selection(&self, side: Side) -> &BTreeSet<String> {
        match side {
            Side::Local => &self.selected_local,
            Side::Remote => &self.selected_remote,
        }
    }
    pub(super) fn selection_label(&self, side: Side) -> (String, bool) {
        let selected = self.selection(side);
        let active = !selected.is_empty() && (side == Side::Local || self.preview.is_none());
        let text = if !active {
            let count = match side {
                Side::Local => self.local.entries.len(),
                Side::Remote => self.displayed().map_or(0, |l| l.entries.len()),
            };
            tr::folder_items(self.count(side, count))
        } else {
            tr::selected_files(selected.len(), &pretty(self.selected_bytes[side as usize]))
        };
        (text, active)
    }

    pub(super) fn selection_summary(&self, side: Side, cx: &App) -> Div {
        let (text, active) = self.selection_label(side);
        muted(cx)
            .h(px(22.))
            .flex_shrink_0()
            .pt_1()
            .border_t_1()
            .border_color(rgb(colors(cx).border))
            .when(active, |r| r.text_color(rgb(colors(cx).palette.accent)))
            .truncate()
            .child(text)
    }
    pub(super) fn select(&mut self, side: Side, name: &str, bytes: u64, additive: bool) {
        let selected = match side {
            Side::Local => &mut self.selected_local,
            Side::Remote => &mut self.selected_remote,
        };
        if !additive {
            selected.clear();
        }
        let total = &mut self.selected_bytes[side as usize];
        if selected.is_empty() {
            *total = 0;
        }
        if selected.remove(name) {
            *total = total.saturating_sub(bytes);
        } else {
            selected.insert(name.to_owned());
            *total = total.saturating_add(bytes);
        }
    }
    pub(super) fn remaining(&self) -> usize {
        self.queue.items.len()
    }
}

impl Tab {
    pub(super) fn start_relay(
        &mut self,
        items: Vec<Entry>,
        peer: rusterm_session::SftpPeer,
        directory: String,
    ) {
        let peer = peer.batch(directory.clone());
        self.files.queue = Queue {
            items: items
                .into_iter()
                .map(|item| {
                    let name = item.name.clone();
                    let action = FileAction::Relay(Box::new(rusterm_session::Relay {
                        item,
                        directory: directory.clone(),
                        peer: peer.clone(),
                    }));
                    (name, action)
                })
                .collect(),
            ..Default::default()
        };
        self.next_copy();
    }

    pub(super) fn start_copy(&mut self, side: Side, dragged: Option<&str>, target: Option<String>) {
        let files = &mut self.files;
        if !self.state.ready() || files.busy() || files.list.is_none() {
            return;
        }
        let selected = files.selection(side);
        let names = match dragged {
            Some(name) if !selected.contains(name) => VecDeque::from([name.to_owned()]),
            _ => selected.iter().cloned().collect(),
        };
        if names.is_empty() {
            return;
        }
        let Some(local) = &files.local.path else {
            return;
        };
        let queue = match side {
            Side::Local => Queue::uploads(
                names.into_iter().map(|name| {
                    let source = UploadSource::chosen(local.join(&name));
                    (name, source)
                }),
                target,
            ),
            Side::Remote => {
                let dest = target.map_or_else(|| local.clone(), |folder| local.join(folder));
                Queue {
                    items: names
                        .into_iter()
                        .map(|name| (name.clone(), FileAction::Download(name, dest.clone())))
                        .collect(),
                    ..Default::default()
                }
            }
        };
        files.queue = queue;
        self.next_copy();
    }

    fn next_copy(&mut self) {
        let files = &mut self.files;
        let Some((name, action)) = files.queue.items.pop_front() else {
            return;
        };
        let mut path = files.path();
        if let Some(folder) = &files.queue.upload_folder {
            let Ok(child) = join(&path, folder) else {
                files.failed(tr::invalid_file().into());
                return;
            };
            path = child;
        }
        if files.queue.current.is_none() && !files.queue.items.is_empty() {
            let mut remote = std::collections::HashMap::new();
            if matches!(action, FileAction::Download(..))
                && let Some(listing) = &files.list
            {
                for entry in &listing.entries {
                    remote.insert(entry.name.as_str(), entry);
                }
            }
            let waiting: Vec<_> = files.queue.items.iter().filter_map(|(name, action)| {
                let path = join(&path, name).ok()?;
                match action {
                    FileAction::Upload(source) => Some(QueuedFile {
                        upload: true,
                        local: source.path().to_owned(),
                        remote: path,
                        source: source.expected(),
                    }),
                    FileAction::Download(_, dest) => {
                        let entry = remote.get(name.as_str())?;
                        Some(QueuedFile {
                            upload: false,
                            local: dest.join(name),
                            remote: path,
                            source: Some((entry.size, entry.stamp?)),
                        })
                    }
                    _ => None,
                }
            }).collect();
            if !waiting.is_empty() {
                files.queue.checkpoint = Some(Waiting::new(waiting));
            }
        }
        if files.queue.current.is_none() {
            files.queue.refresh_started = Some(std::time::Instant::now());
        }
        files.queue.current = Some(name);
        self.request(path, action);
    }

    fn refresh_destination(&mut self, changed: bool) {
        if changed && self.state.ready() {
            self.files.after_copy = self.files.status.take();
            self.request(self.files.path(), FileAction::Refresh);
        }
    }

    pub(in crate::workspace) fn receive_listing(&mut self, list: Listing) {
        if self.files.queue.refreshing {
            self.finish_refresh(Some(list));
        } else {
            self.files.loaded(list);
        }
    }

    fn finish_refresh(&mut self, list: Option<Listing>) {
        let files = &mut self.files;
        files.queue.refreshing = false;
        if files.pending.as_ref().is_some_and(|t| t.is_cancelled()) {
            files.cancelled();
            return;
        }
        if let Some(list) = list {
            // A new realpath must not redirect the remaining uploads.
            if list.path != files.path() {
                files.failed(tr::folder_changed().into());
                return;
            }
            files.loaded(list);
            files.queue.changed = false;
            files.queue.refresh_started = Some(std::time::Instant::now());
        } else {
            // Keep the original destination and defer another read until the end.
            files.pending = None;
            files.reading = false;
            files.queue.refresh_started = None;
        }
        files.status = Some(Notice::Complete);
        self.advance_queue(false, false);
    }

    pub(in crate::workspace) fn stop_copy(&mut self, error: Option<String>) {
        if self.files.queue.refreshing {
            self.finish_refresh(None);
            return;
        }
        let changed = self.files.queue.changed;
        if let Some(error) = error {
            self.files.failed(error);
        } else {
            self.files.cancelled();
        }
        self.refresh_destination(changed);
    }

    pub(in crate::workspace) fn finish_copy(
        &mut self,
        outcome: CopyOutcome,
        active: bool,
    ) -> bool {
        let files = &mut self.files;
        let stopped = files.pending.as_ref().is_some_and(|t| t.is_cancelled());
        files.queue.changed |= files.refresh_remote
            && files.queue.upload_folder.is_none()
            && outcome != CopyOutcome::Skipped;
        files.record_outcome(outcome);
        files.activity.end(true, stopped);
        let reload = files.refresh_local;
        files.pending = None;
        files.pause = None;
        files.progress = None;
        files.status = Some(Notice::Complete);
        if !stopped && files.transfer && files.queue.current.is_some() {
            files.queue.completed += 1;
        }
        self.advance_queue(stopped, active) && reload
    }

    fn advance_queue(&mut self, stopped: bool, active: bool) -> bool {
        let files = &mut self.files;
        if stopped || files.queue.items.is_empty() {
            if stopped && files.transfer {
                files.status = Some(Notice::Stopped);
            } else if files.queue.folders > 0 && files.queue.completed > 1 {
                let queue = &files.queue;
                let regular = queue
                    .completed
                    .saturating_sub(queue.folders + queue.skipped);
                files.status = Some(Notice::Batch(
                    queue.folders,
                    regular + queue.nested_files,
                    queue.skipped + queue.omitted,
                    queue.renamed,
                ));
            } else if let Some(result) = files.queue.folder_result.take() {
                files.status = Some(result);
            } else if files.queue.renamed == 1 && files.queue.skipped == 0 {
                files.status = files.queue.last_copy.take().map(Notice::SavedAs);
            } else if files.queue.renamed + files.queue.skipped > 0 {
                files.status = Some(Notice::CopyCounts(files.queue.skipped, files.queue.renamed));
            }
            let changed = files.queue.changed;
            files.queue = Queue::default();
            files.selected_local.clear();
            files.selected_remote.clear();
            self.refresh_destination(changed);
            return true;
        }
        if active
            && files.layout != Layout::Terminal
            && files.queue.changed
            && files.queue.items.len() >= 2
            && files
                .queue
                .refresh_started
                .is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(15))
        {
            files.queue.refreshing = true;
            self.request(self.files.path(), FileAction::Refresh);
        } else {
            self.next_copy();
        }
        false
    }
}

impl Workspace {
    pub(super) fn drop_zone(
        element: Stateful<Div>,
        side: Side,
        folder: Option<String>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        element
            .when(side == Side::Remote, |el| {
                Self::explorer_target(el, folder.clone(), cx)
            })
            .drag_over::<DragFile>(move |style, drag, _, cx| {
                if drag.side != side {
                    style
                        .bg(rgb(colors(cx).selection))
                        .border_color(rgb(colors(cx).palette.accent))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, drag: &DragFile, _, cx| {
                cx.stop_propagation();
                if drag.side == side {
                    return;
                }
                if let Some(tab) = this.current_mut().filter(|t| t.session.id == drag.id) {
                    if tab.files.busy()
                        || !tab.files.contains_visible(drag.side, &drag.name, false)
                        || folder
                            .as_ref()
                            .is_some_and(|s| !tab.files.contains_visible(side, s, true))
                    {
                        return;
                    }
                    tab.start_copy(drag.side, Some(&drag.name), folder.clone());
                    cx.notify();
                }
            }))
    }

    pub(super) fn open_child(
        &mut self,
        id: SessionId,
        side: Side,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current_mut()
            .filter(|t| t.session.id == id && !t.files.busy())
        else {
            return;
        };
        if side == Side::Local {
            let path = tab.files.local.path.as_ref().map(|p| p.join(name));
            self.read_local(id, path, Navigation::Open, cx);
        } else if let Ok(path) = join(&tab.files.path(), name) {
            tab.request(path, FileAction::List);
            cx.notify();
        }
    }

    pub(super) fn row_contents(
        tab: &Tab,
        side: Side,
        entry: &Entry,
        i: usize,
        busy: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = entry.name.clone();
        let id = tab.session.id;
        let local = side == Side::Local;
        let selected =
            (local || tab.files.preview.is_none()) && tab.files.selection(side).contains(&name);
        let mut item = row()
            .id(SharedString::from(format!(
                "{}-{}-{name}",
                id.0,
                if local { "local" } else { "remote" }
            )))
            .w_full()
            .h(px(history::ROW_HEIGHT))
            .rounded_md()
            .px_2()
            .child(
                Icon::new(if entry.directory {
                    IconName::Folder
                } else {
                    IconName::File
                })
                .small()
                .text_color(rgb(if entry.directory {
                    colors(cx).palette.accent
                } else {
                    colors(cx).muted
                })),
            )
            .child(div().min_w_0().flex_1().truncate().child(name.clone()))
            .when(selected, |d| d.bg(rgb(colors(cx).selection)))
            .when(!busy, |d| {
                d.role(Role::Button)
                    .aria_label(name.clone())
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(|d| d.bg(rgb(colors(cx).selection)))
                    .hover(|d| d.bg(rgb(colors(cx).hover)))
            });
        // Keep the text columns aligned when file actions are unavailable.
        let glyph = |symbol: IconName| {
            div()
                .size_6()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(symbol).small().text_color(rgb(colors(cx).muted)))
        };
        if busy {
            item = item.child(glyph(IconName::Settings2));
        } else {
            item = item.child(Self::item_actions(tab, side, entry, i, cx));
        }
        if entry.directory {
            item = item.child(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .text_color(rgb(colors(cx).muted)),
            );
            if busy {
                return item;
            }
            return Self::drop_zone(item, side, Some(name.clone()), cx)
                .on_click(cx.listener(move |this, _, _, cx| this.open_child(id, side, &name, cx)));
        }
        let bytes = entry.size;
        item = item
            .aria_selected(selected)
            .child(muted(cx).child(pretty(entry.size)));
        if busy {
            return item.when(!local, |d| d.child(glyph(IconName::ArrowDown)));
        }
        if !local {
            let download = name.clone();
            let label = tr::download(&name);
            item = item.child(
                icon(("download", i), IconName::ArrowDown, tr::download_to())
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.choose_transfer(Some(download.clone()), cx);
                    })),
            );
        }
        item.on_drag(
            DragFile {
                id,
                side,
                name: name.clone(),
            },
            |drag, _, _, cx| cx.new(|_| drag.clone()),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            if let Some(tab) = this
                .current_mut()
                .filter(|t| t.session.id == id && !t.files.busy())
            {
                tab.files
                    .select(side, &name, bytes, event.modifiers().control);
                cx.notify();
            }
        }))
    }

    pub(super) fn conflict_buttons(
        &self,
        files: &Browser,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        row()
            .px_2()
            .py_1()
            .gap_1()
            .flex_wrap()
            .child(muted(cx).child(tr::name_conflicts()))
            .children(
                [
                    (Conflict::Stop, "conflict-stop", tr::conflict_stop()),
                    (Conflict::Skip, "conflict-skip", tr::conflict_skip()),
                    (Conflict::KeepBoth, "conflict-both", tr::conflict_both()),
                ]
                .map(|(choice, id, label)| {
                    Button::new(id)
                        .label(label)
                        .small()
                        .when(files.conflict == choice, |b| b.primary())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(tab) = this.current_mut().filter(|tab| !tab.files.busy()) {
                                tab.files.conflict = choice;
                                tab.files.choosing_conflict = false;
                                cx.notify();
                            }
                        }))
                }),
            )
    }

    pub(super) fn transfer_buttons(
        &self,
        files: &Browser,
        paired: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let disabled = files.busy() || files.list.is_none() || files.local.path.is_none();
        row()
            .px_2()
            .h(px(38.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .child("SFTP"),
            )
            .child(
                Button::new("conflict-options")
                    .small()
                    .ghost()
                    .icon(IconName::Settings2)
                    .label(match files.conflict {
                        Conflict::Stop => tr::name_conflicts(),
                        Conflict::Skip => tr::conflict_skip(),
                        Conflict::KeepBoth => tr::conflict_both(),
                    })
                    .tooltip(tr::name_conflicts())
                    .disabled(files.busy())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(tab) = this.current_mut().filter(|tab| !tab.files.busy()) {
                            tab.files.choosing_conflict = !tab.files.choosing_conflict;
                            cx.notify();
                        }
                    })),
            )
            .when(paired, |d| {
                d.children(
                    [
                        (
                            Side::Local,
                            "to-server",
                            tr::to_server(),
                            IconName::ArrowRight,
                        ),
                        (
                            Side::Remote,
                            "to-computer",
                            tr::to_computer(),
                            IconName::ArrowLeft,
                        ),
                    ]
                    .map(|(side, id, label, icon)| {
                        let count = files.selection(side).len();
                        Button::new(id)
                            .small()
                            .icon(icon)
                            .label(if count > 0 {
                                format!("{label} ({count})")
                            } else {
                                label.into()
                            })
                            .when(count > 0, |b| b.primary())
                            .disabled(disabled || count == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tab) = this.current_mut() {
                                    tab.start_copy(side, None, None);
                                    cx.notify();
                                }
                            }))
                    }),
                )
            })
    }
}

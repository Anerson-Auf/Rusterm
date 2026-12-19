mod actions;
mod activity;
mod bookmarks;
mod cache;
mod crumbs;
#[cfg(test)]
mod dedicated;
pub(super) mod editor;
mod filter;
mod follow;
mod history;
mod layout;
mod local;
mod location;
pub(super) mod logs;
mod recovery;
mod relay;
#[cfg(test)]
mod tests;
mod transfer;
pub(super) use activity::Overview;
pub(super) use layout::Layout;
use std::{collections::BTreeSet, sync::Arc};
use transfer::{Queue, Side};

use super::*;
use gpui_kit::base::TestSupportExt as _;
use history::{History, Navigation};
use rusterm_session::{Job, Pause, Progress};
use rusterm_sftp_engine::{
    Change, Conflict, CopyOutcome, Direction, Entry, FolderCopy, Listing, UploadSource, join,
};
use tokio_util::sync::CancellationToken;

struct Preview {
    cached: bool,
    listing: Listing,
    scroll: UniformListScrollHandle,
}

pub(super) struct Browser {
    terminal: follow::TerminalFolder,
    cache: cache::Cache,
    cacheable: bool,
    reading: bool,
    preview: Option<Preview>,
    pub layout: Layout,
    pub(super) restored_split: Option<f32>,
    local: local::Local,
    selected_local: BTreeSet<String>,
    selected_remote: BTreeSet<String>,
    queue: Queue,
    conflict: Conflict,
    choosing_conflict: bool,
    bookmarks: Option<bookmarks::Panel>,
    checking_drop: Option<Task<()>>,
    drop_review: Option<transfer::DropReview>,
    relay: Option<relay::Review>,
    activity: activity::Activity,
    recovery: recovery::Recovery,
    selected_bytes: [u64; 2],
    refresh_local: bool,
    refresh_remote: bool,
    after_copy: Option<Notice>,
    pub list: Option<Arc<Listing>>,
    remote_filter: Option<filter::Filter>,
    local_filter: Option<filter::Filter>,
    history: History<String>,
    navigation: Navigation,
    pub progress: Option<Progress>,
    pending: Option<CancellationToken>,
    pause: Option<Pause>,
    status: Option<Notice>,
    transfer: bool,
    draft: Option<actions::Draft>,
    location: Option<location::Location>,
    name: Entity<InputState>,
}

enum Notice {
    Complete,
    RefreshNeeded(Box<Notice>),
    FolderCopied(String, usize, usize),
    Batch(usize, usize, usize, usize),
    CopyCounts(usize, usize),
    SavedAs(String),
    Stopped,
    Checking,
    Copied,
    Skipped(usize),
    Error(String),
}

impl Notice {
    fn text(&self) -> SharedString {
        match self {
            Self::Complete => tr::transfer_done().into(),
            Self::RefreshNeeded(result) => {
                format!("{} {}", result.text(), tr::refresh_needed()).into()
            }
            Self::FolderCopied(name, files, omitted) => {
                tr::copied_folder(name, *files, *omitted).into()
            }
            Self::Batch(folders, files, skipped, renamed) => {
                tr::dropped_batch(*folders, *files, *skipped, *renamed).into()
            }
            Self::CopyCounts(skipped, renamed) => tr::copy_conflicts(*skipped, *renamed).into(),
            Self::SavedAs(name) => tr::saved_copy(name).into(),
            Self::Stopped => tr::queue_stopped().into(),
            Self::Checking => tr::checking_files().into(),
            Self::Copied => tr::copied().into(),
            Self::Skipped(count) => tr::skipped_remote(*count).into(),
            Self::Error(error) => error.clone().into(),
        }
    }
}

pub(super) fn pretty(n: u64) -> String {
    if n < 1024 {
        tr::bytes(n)
    } else if n < 1048576 {
        tr::kib(n as f64 / 1024.)
    } else {
        tr::mib(n as f64 / 1048576.)
    }
}

impl Browser {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            terminal: Default::default(),
            cache: cache::Cache::default(),
            cacheable: false,
            reading: false,
            preview: None,
            layout: Layout::Terminal,
            restored_split: None,
            local: local::Local::default(),
            selected_local: BTreeSet::new(),
            selected_remote: BTreeSet::new(),
            queue: Queue::default(),
            conflict: Conflict::Stop,
            choosing_conflict: false,
            bookmarks: None,
            checking_drop: None,
            drop_review: None,
            relay: None,
            activity: Default::default(),
            recovery: Default::default(),
            selected_bytes: [0; 2],
            refresh_local: false,
            refresh_remote: false,
            after_copy: None,
            list: None,
            remote_filter: None,
            local_filter: None,
            history: History::default(),
            navigation: Navigation::Open,
            pending: None,
            pause: None,
            progress: None,
            status: None,
            transfer: false,
            draft: None,
            location: None,
            name: field(w, cx, tr::folder_name()),
        }
    }
    pub(super) fn refresh_language(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(editor) = &mut self.location {
            editor.refresh_language(w, cx);
        }
        self.refresh_filters(w, cx);
        self.name.update(cx, |field, cx| {
            field.set_placeholder(
                self.draft
                    .as_ref()
                    .map_or_else(tr::folder_name, actions::Draft::hint),
                w,
                cx,
            )
        });
    }

    pub(super) fn close_location(&mut self) {
        self.pause_follow();
        self.location = None;
        self.bookmarks = None;
    }

    pub(super) fn editing(&self) -> bool {
        self.drop_review.is_some()
            || self.bookmarks.is_some()
            || self.draft.is_some()
            || self.relay.is_some()
            || self.location.is_some()
            || self.remote_filter.is_some()
            || self.local_filter.is_some()
    }
    pub(super) fn rebind(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.name = field(w, cx, tr::folder_name());
    }

    pub(super) fn busy(&self) -> bool {
        self.drop_review.is_some()
            || self.bookmarks.is_some()
            || self.checking_drop.is_some()
            || self.pending.is_some()
            || self.local.loading
            || self.filtering()
            || self.draft.is_some()
            || self.relay.is_some()
    }

    fn displayed(&self) -> Option<&Listing> {
        self.preview
            .as_ref()
            .map(|p| &p.listing)
            .or(self.list.as_deref())
    }

    fn prepare(&mut self, path: &str, action: &FileAction) {
        self.preview = None;
        self.reading = matches!(action, FileAction::List | FileAction::Refresh);
        match action {
            FileAction::List => {
                if let Some(listing) = self.cache.take(path) {
                    let scroll = self.history.preview_scroll(
                        &listing.path,
                        self.navigation,
                        &listing.entries,
                    );
                    self.preview = Some(Preview {
                        cached: true,
                        listing,
                        scroll,
                    });
                }
            }
            FileAction::Refresh
            | FileAction::Relay(_)
            | FileAction::Download(..)
            | FileAction::ReadLog { .. }
            | FileAction::CopyFolder(FolderCopy {
                direction: Direction::Download,
                ..
            }) => {}
            FileAction::Properties { .. }
            | FileAction::Text { .. }
            | FileAction::Resume(_)
            | FileAction::ReviewTransfer { .. }
            | FileAction::Change(_)
            | FileAction::Upload(_)
            | FileAction::CopyFolder(_) => {
                // A failed refresh can still follow a successful remote write.
                self.cache = cache::Cache::default();
                self.cacheable = false;
            }
        }
    }

    fn path(&self) -> String {
        self.list
            .as_ref()
            .map_or_else(|| ".".into(), |l| l.path.clone())
    }
    pub(super) fn was_downloading(&self) -> bool {
        self.refresh_local && self.transferring()
    }

    pub fn transferring(&self) -> bool {
        self.transfer && self.pending.is_some()
    }
    pub(super) fn disconnect(&mut self) {
        self.cancel();
        self.queue = Queue::default();
    }

    pub fn cancel(&self) {
        if let Some(token) = &self.pending {
            token.cancel();
        }
    }
    pub(super) fn page(&mut self, mut page: Listing) {
        if !self.reading
            || !self.pending.as_ref().is_some_and(|t| !t.is_cancelled())
            || self
                .list
                .as_ref()
                .is_some_and(|list| list.path == page.path)
        {
            return;
        }
        match &mut self.preview {
            Some(preview) if !preview.cached && preview.listing.path == page.path => {
                preview.listing.entries.append(&mut page.entries);
            }
            None => {
                self.preview = Some(Preview {
                    cached: false,
                    listing: page,
                    scroll: UniformListScrollHandle::default(),
                });
            }
            _ => {}
        }
    }

    pub fn loaded(&mut self, list: Listing) {
        if self.reading
            && self
                .pending
                .as_ref()
                .is_some_and(|token| token.is_cancelled())
        {
            self.failed(tr::folder_stopped().into());
            return;
        }
        self.reading = false;
        self.status = if let Some(result) = self.after_copy.take() {
            Some(result)
        } else if list.skipped > 0 {
            Some(Notice::Skipped(list.skipped))
        } else {
            None
        };
        let direction = std::mem::take(&mut self.navigation);
        if let Some(previous) = self.list.take() {
            self.history.arrived(
                &previous.path,
                &list.path,
                direction,
                &previous.entries,
                &list.entries,
            );
            if previous.path != list.path {
                self.remote_filter = None;
                if self.cacheable
                    && let Ok(previous) = Arc::try_unwrap(previous)
                {
                    self.cache.remember(previous);
                }
            }
        }
        if let Some(preview) = self.preview.take().filter(|p| {
            p.listing.path == list.path
                && (p.cached || p.scroll.0.borrow().base_handle.offset().y < px(0.))
        }) {
            self.history
                .adopt_preview(&preview.scroll, &preview.listing.entries, &list.entries);
        }
        self.selected_remote.clear();
        self.cacheable = true;
        self.list = Some(Arc::new(list));
        self.progress = None;
        self.pending = None;
        self.pause = None;
    }
    pub fn failed(&mut self, error: String) {
        let status = match self.after_copy.take() {
            Some(result @ (Notice::Stopped | Notice::Error(_))) => result,
            Some(result) => Notice::RefreshNeeded(Box::new(result)),
            None => Notice::Error(error),
        };
        self.end_request(status);
    }

    pub(super) fn cancelled(&mut self) {
        self.end_request(Notice::Stopped);
    }

    fn end_request(&mut self, status: Notice) {
        self.pause_follow();
        self.reading = false;
        self.preview = None;
        self.activity.end(
            false,
            matches!(status, Notice::Stopped)
                || self.pending.as_ref().is_some_and(|job| job.is_cancelled()),
        );
        self.navigation = Navigation::Open;
        self.queue = Queue::default();
        self.selected_local.clear();
        self.selected_remote.clear();
        self.status = Some(status);
        self.progress = None;
        self.pending = None;
        self.pause = None;
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Tab {
    fn navigate_remote(&mut self, direction: Navigation) {
        if self.files.pending.is_some() || !self.state.ready() {
            return;
        }
        if let Some(path) = self.files.history.target(direction).cloned() {
            self.files.navigation = direction;
            self.request(path, FileAction::List);
        }
    }

    pub(super) fn request(&mut self, directory: String, action: FileAction) {
        if self.files.pending.is_some() || !self.state.ready() {
            return;
        }
        if matches!(action, FileAction::List) {
            self.files.pause_follow();
        }
        self.files.location = None;
        let cancel = CancellationToken::new();
        self.files.choosing_conflict = false;
        self.files.prepare(&directory, &action);
        let action = if self.files.reading
            && self
                .files
                .displayed()
                .is_some_and(|list| list.path == directory)
        {
            FileAction::Refresh
        } else {
            action
        };
        self.files.activity.begin(&directory, &action);
        self.files.refresh_local = matches!(&action,FileAction::Resume(item) if !item.upload)
            || matches!(
                action,
                FileAction::Download(..)
                    | FileAction::CopyFolder(FolderCopy {
                        direction: Direction::Download,
                        ..
                    })
            );
        self.files.refresh_remote = matches!(
            &action,
            FileAction::Upload(_)
                | FileAction::CopyFolder(FolderCopy {
                    direction: Direction::Upload,
                    ..
                })
        ) || matches!(&action, FileAction::Resume(item) if item.upload);
        self.files.transfer = matches!(
            action,
            FileAction::Resume(_)
                | FileAction::Relay(_)
                | FileAction::Upload(_)
                | FileAction::Download(..)
                | FileAction::CopyFolder(_)
        );
        self.files.status = None;
        self.files.progress = None;
        self.files.pending = Some(cancel.clone());
        self.files.pause = self.files.transfer.then(Pause::default);
        if self.files.transfer {
            self.files.recovery.visible = false;
        }
        if self
            .session
            .files
            .try_send(Job {
                waiting: self.files.queue.checkpoint.clone(),
                directory,
                action,
                conflict: self.files.conflict,
                pause: self.files.pause.clone(),
                cancel,
            })
            .is_err()
        {
            self.files.failed(tr::sftp_unavailable().into());
        }
    }
}

impl Workspace {
    fn choose_transfer(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let Some(tab) = self.current() else {
            return;
        };
        let id = tab.session.id;
        let path = tab.files.path();
        let selection = connect::pick_path(name.is_some(), cx);
        cx.spawn(async move |view, cx| {
            let Some(chosen) = selection.await else {
                return;
            };
            let action = match name {
                Some(file) => FileAction::Download(file, chosen),
                None => FileAction::Upload(UploadSource::chosen(chosen)),
            };
            let _ = view.update(cx, |this, cx| {
                if let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == id && t.files.path() == path && !t.files.busy())
                {
                    if let FileAction::Download(name, _) = &action
                        && !tab.files.contains_visible(Side::Remote, name, false)
                    {
                        return;
                    }
                    tab.request(path, action);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn file_panel(
        &self,
        tab: &Tab,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let browser = &tab.files;
        let busy = browser.busy();
        let disabled = busy || browser.list.is_none();
        let mut panel = column()
            .id("remote-pane")
            .flex_1()
            .h_full()
            .bg(rgb(colors(cx).palette.panel))
            .border_l_1()
            .border_color(rgb(colors(cx).border))
            .p_2()
            .gap_2()
            .text_size(px(13.))
            .child(
                row()
                    .child(div().min_w_0().flex_1().truncate().child(tr::server()))
                    .children(self.follow_button(tab, cx))
                    .child(self.filter_button(browser, Side::Remote, cx))
                    .child(self.bookmark_button(tab, Side::Remote, cx))
                    .child(
                        Button::new("upload")
                            .small()
                            .icon(IconName::ArrowUp)
                            .tooltip(tr::upload_file())
                            .accessibility_label(tr::upload_file())
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_transfer(None, cx))),
                    )
                    .child(self.new_item_button(Side::Remote, disabled, cx)),
            )
            .child(self.location_row(browser, Side::Remote, width, cx))
            .when_some(self.filter_bar(browser, Side::Remote, cx), |panel, bar| {
                panel.child(bar)
            });
        if let Some(list) = browser.displayed() {
            let count = browser.count(Side::Remote, list.entries.len());
            if count == 0 && !busy {
                panel = panel.child(muted(cx).p_2().child(if list.entries.is_empty() {
                    tr::empty_folder()
                } else {
                    tr::no_files_match()
                }));
            }
            let view = cx.entity();
            let id = tab.id;
            panel = panel.child(
                uniform_list(("files", id), count, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(tab) = this.current().filter(|t| t.id == id) else {
                            return Vec::new();
                        };
                        let Some(list) = tab.files.displayed() else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|i| {
                                let i = tab.files.row_index(Side::Remote, i)?;
                                list.entries.get(i).map(|entry| {
                                    Self::file_row(tab, Side::Remote, entry, i, busy, cx)
                                })
                            })
                            .collect()
                    })
                })
                .track_scroll(browser.list_scroll(Side::Remote))
                .flex_1()
                .min_h_0(),
            );
        }
        let panel = panel.child(browser.selection_summary(Side::Remote, cx));
        Self::navigation_buttons(panel, Side::Remote, cx)
            .when(!busy, |d| Self::drop_zone(d, Side::Remote, None, cx))
            .test_support()
    }
}

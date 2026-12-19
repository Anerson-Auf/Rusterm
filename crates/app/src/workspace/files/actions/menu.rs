use super::*;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Action {
    Open,
    Transfer,
    DownloadTo,
    Relay,
    Edit,
    CopyPath,
    Change(Mode),
}

struct Item {
    id: SessionId,
    side: Side,
    folder: String,
    destination: Option<String>,
    index: usize,
    entry: Entry,
}

impl Item {
    fn valid(&self, tab: &Tab) -> bool {
        let files = &tab.files;
        if tab.session.id != self.id
            || !tab.state.ready()
            || files.busy()
            || files.layout == Layout::Terminal
            || files.preview.is_some()
            || files.directory(self.side) != Some(self.folder.as_str())
        {
            return false;
        }
        let current = match self.side {
            Side::Local => files.local.entries.get(self.index),
            Side::Remote => files
                .list
                .as_ref()
                .and_then(|list| list.entries.get(self.index)),
        };
        current.is_some_and(|entry| {
            entry.name == self.entry.name
                && entry.directory == self.entry.directory
                && entry.size == self.entry.size
                && entry.stamp == self.entry.stamp
                && files.contains_visible(self.side, &entry.name, entry.directory)
        })
    }

    fn perform(
        &self,
        action: Action,
        view: &mut Workspace,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(tab) = view.current_mut().filter(|tab| self.valid(tab)) else {
            return;
        };
        let name = &self.entry.name;
        match action {
            Action::Open => view.open_child(self.id, self.side, name, cx),
            Action::Transfer => {
                if self.destination.is_none()
                    || tab.files.directory(self.side.other()) != self.destination.as_deref()
                {
                    return;
                }
                if self.entry.directory {
                    view.start_change(self.side, Some(self.entry.clone()), Mode::Copy, w, cx);
                } else {
                    tab.files.select(self.side, name, self.entry.size, false);
                    tab.start_copy(self.side, None, None);
                    cx.notify();
                }
            }
            Action::DownloadTo => view.choose_transfer(Some(name.clone()), cx),
            Action::Relay => view.review_relay(self.entry.clone(), w, cx),
            Action::Edit => view.open_text(self.folder.clone(), self.entry.clone(), w, cx),
            Action::CopyPath => {
                let path = match self.side {
                    Side::Local => std::path::Path::new(&self.folder)
                        .join(name)
                        .display()
                        .to_string(),
                    Side::Remote => {
                        let Ok(path) = join(&self.folder, name) else {
                            return;
                        };
                        path
                    }
                };
                cx.write_to_clipboard(ClipboardItem::new_string(path));
                tab.files.status = Some(Notice::Copied);
                cx.notify();
            }
            Action::Change(mode) => {
                view.start_change(self.side, Some(self.entry.clone()), mode, w, cx)
            }
        }
    }
}

impl Workspace {
    pub(in crate::workspace::files) fn file_row(
        tab: &Tab,
        side: Side,
        entry: &Entry,
        index: usize,
        busy: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = Self::row_contents(tab, side, entry, index, busy, cx).test_support();
        let Some(folder) = tab.files.directory(side).filter(|_| !busy) else {
            return row.into_any_element();
        };
        let target = Rc::new(Item {
            id: tab.session.id,
            side,
            folder: folder.to_owned(),
            destination: tab.files.directory(side.other()).map(str::to_owned),
            index,
            entry: entry.clone(),
        });
        let owner = cx.weak_entity();
        row.context_menu(move |mut menu, _, cx| {
            let item = |label, action| {
                let target = target.clone();
                let owner = owner.clone();
                let label = if matches!(action, Action::Edit) && logs::large(&target.entry) {
                    tr::log_view()
                } else {
                    label
                };
                PopupMenuItem::new(label).on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |view, cx| target.perform(action, view, w, cx));
                })
            };
            let (label, arrow) = match side {
                Side::Local => (tr::to_server(), IconName::ArrowRight),
                Side::Remote => (tr::to_computer(), IconName::ArrowLeft),
            };
            if target.entry.directory {
                menu = menu.item(item(tr::open_folder(), Action::Open).icon(IconName::FolderOpen));
            }
            menu = menu.item(
                item(label, Action::Transfer)
                    .icon(arrow)
                    .disabled(target.destination.is_none()),
            );
            if side == Side::Remote && !target.entry.directory {
                menu = menu
                    .item(item(tr::download_to(), Action::DownloadTo).icon(IconName::ArrowDown))
                    .item(item(tr::text_edit(), Action::Edit));
                if owner.upgrade().is_some_and(|view| {
                    view.read(cx).tabs.iter().any(|tab| {
                        tab.session.id != target.id && tab.profile.is_some() && tab.state.ready()
                    })
                }) {
                    menu = menu.item(item(tr::relay_file(), Action::Relay));
                }
            }
            menu = menu.item(item(tr::copy_path(), Action::CopyPath).icon(IconName::Copy));
            if side == Side::Remote {
                menu = menu.item(item(tr::properties(), Action::Change(Mode::Properties)));
            }
            menu.separator()
                .item(item(tr::rename_item(), Action::Change(Mode::Rename)))
                .item(item(tr::move_item(), Action::Change(Mode::Move)))
                .separator()
                .item(item(tr::delete_item(), Action::Change(Mode::Delete)))
        })
        .occlude(true)
        .into_any_element()
    }
}

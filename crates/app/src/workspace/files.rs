mod history;
mod layout;
mod local;
#[cfg(test)]
mod tests;
mod transfer;
pub(super) use layout::Layout;
use std::collections::BTreeSet;
use transfer::{Queue, Side};

use super::*;
use gpui_kit::base::TestSupportExt as _;
use history::{History, Navigation};
use rusterm_session::Job;
use rusterm_sftp_engine::{Entry, Listing, join};
use tokio_util::sync::CancellationToken;

pub(super) struct Browser {
    pub layout: Layout,
    split: f32,
    local: local::Local,
    selected_local: BTreeSet<String>,
    selected_remote: BTreeSet<String>,
    queue: Queue,
    refresh_local: bool,
    pub list: Option<Listing>,
    history: History<String>,
    navigation: Navigation,
    pub progress: Option<(u64, u64)>,
    pending: Option<CancellationToken>,
    status: Option<String>,
    transfer: bool,
    create: bool,
    name: Entity<InputState>,
}

fn pretty(n: u64) -> String {
    if n < 1024 {
        format!("{n} Б")
    } else if n < 1048576 {
        format!("{:.1} КиБ", n as f64 / 1024.)
    } else {
        format!("{:.1} МиБ", n as f64 / 1048576.)
    }
}

impl Browser {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            layout: Layout::Terminal,
            split: 0.52,
            local: local::Local::default(),
            selected_local: BTreeSet::new(),
            selected_remote: BTreeSet::new(),
            queue: Queue::default(),
            refresh_local: false,
            list: None,
            history: History::default(),
            navigation: Navigation::Open,
            pending: None,
            progress: None,
            status: None,
            transfer: false,
            create: false,
            name: field(w, cx, "Имя папки"),
        }
    }
    pub(super) fn creating(&self) -> bool {
        self.create
    }
    fn busy(&self) -> bool {
        self.pending.is_some() || self.local.loading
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
    pub fn cancel(&self) {
        if let Some(token) = &self.pending {
            token.cancel();
        }
    }
    pub fn loaded(&mut self, list: Listing) {
        self.status = if self.transfer {
            Some("Передача завершена".into())
        } else if list.skipped > 0 {
            Some(format!(
                "Пропущено ссылок и особых файлов, {}",
                list.skipped
            ))
        } else {
            None
        };
        let direction = std::mem::take(&mut self.navigation);
        if let Some(previous) = &self.list {
            self.history.arrived(
                &previous.path,
                &list.path,
                direction,
                &previous.entries,
                &list.entries,
            );
        }
        self.selected_remote.clear();
        self.list = Some(list);
        self.progress = None;
        self.pending = None;
    }
    pub fn failed(&mut self, error: String) {
        self.navigation = Navigation::Open;
        self.queue = Queue::default();
        self.selected_local.clear();
        self.selected_remote.clear();
        self.status = Some(error);
        self.progress = None;
        self.pending = None;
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
        let cancel = CancellationToken::new();
        self.files.refresh_local = matches!(action, FileAction::Download(..));
        self.files.transfer = matches!(action, FileAction::Upload(_) | FileAction::Download(..));
        self.files.status = None;
        self.files.pending = Some(cancel.clone());
        if self
            .session
            .files
            .try_send(Job {
                directory,
                action,
                cancel,
            })
            .is_err()
        {
            self.files
                .failed("SFTP недоступен. Переподключись к серверу.".into());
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
                None => FileAction::Upload(chosen),
            };
            let _ = view.update(cx, |this, cx| {
                if let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == id && t.files.path() == path && !t.files.busy())
                {
                    tab.request(path, action);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn submit_directory(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.current_mut() {
            let name = tab.files.name.read(cx).value().to_string();
            tab.request(tab.files.path(), FileAction::CreateDirectory(name));
            tab.files
                .name
                .update(cx, |field, cx| field.set_value("", w, cx));
            tab.files.create = false;
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn file_panel(&self, tab: &Tab, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let browser = &tab.files;
        let busy = browser.busy();
        let disabled = busy || browser.list.is_none();
        let path = browser.path();
        let up = path
            .rsplit_once('/')
            .map_or("/", |(head, _)| if head.is_empty() { "/" } else { head })
            .to_string();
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
                    .child(div().min_w_0().flex_1().truncate().child("Сервер"))
                    .child(
                        Button::new("upload")
                            .small()
                            .icon(IconName::ArrowUp)
                            .tooltip("Загрузить файл")
                            .accessibility_label("Загрузить файл")
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_transfer(None, cx))),
                    )
                    .child(
                        Button::new("mkdir")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .label("Папка")
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(tab) = this.current_mut() {
                                    tab.files.create = !tab.files.create;
                                    if tab.files.create {
                                        tab.files.name.update(cx, |state, cx| state.focus(w, cx));
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .children(
                        [
                            (
                                "remote-back",
                                IconName::ChevronLeft,
                                "Назад",
                                Navigation::Back,
                            ),
                            (
                                "remote-forward",
                                IconName::ChevronRight,
                                "Вперёд",
                                Navigation::Forward,
                            ),
                        ]
                        .map(|(id, glyph, label, direction)| {
                            icon(id, glyph, label)
                                .disabled(disabled || browser.history.target(direction).is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.current_mut() {
                                        t.navigate_remote(direction);
                                        cx.notify();
                                    }
                                }))
                        }),
                    )
                    .child(
                        icon("up", IconName::ArrowUp, "На уровень выше")
                            .disabled(disabled || path == "/")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.current_mut() {
                                    t.request(up.clone(), FileAction::List);
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(path.clone()))
                    .child(
                        icon("copy-path", IconName::Copy, "Скопировать путь")
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                                if let Some(t) = this.current_mut() {
                                    t.files.status = Some("Путь скопирован".into());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        icon("refresh", IconName::RefreshCw, "Обновить")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(t) = this.current_mut() {
                                    t.request(t.files.path(), FileAction::List);
                                }
                                cx.notify();
                            })),
                    ),
            );
        if browser.create {
            panel = panel.child(
                row()
                    .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                        match e.keystroke.key.as_str() {
                            "enter" => this.submit_directory(w, cx),
                            "escape" => {
                                if let Some(tab) = this.current_mut() {
                                    tab.files.create = false;
                                }
                                this.focus.focus(w, cx);
                                cx.notify();
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&browser.name)
                                .id("folder-name")
                                .aria_label("Имя папки")
                                .small(),
                        ),
                    )
                    .child(
                        icon("create", IconName::Check, "Создать папку")
                            .on_click(cx.listener(|this, _, w, cx| this.submit_directory(w, cx))),
                    ),
            );
        }
        if let Some(list) = &browser.list {
            if list.entries.is_empty() && !busy {
                panel = panel.child(muted(cx).p_2().child("Папка пуста"));
            }
            let view = cx.entity();
            let id = tab.id;
            panel = panel.child(
                uniform_list(("files", id), list.entries.len(), move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(tab) = this.current().filter(|t| t.id == id) else {
                            return Vec::new();
                        };
                        let Some(list) = tab.files.list.as_ref() else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|i| {
                                list.entries.get(i).map(|entry| {
                                    Self::file_row(tab, Side::Remote, entry, i, busy, cx)
                                        .test_support()
                                })
                            })
                            .collect()
                    })
                })
                .track_scroll(&browser.history.scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        panel
            .when(!busy, |d| Self::drop_zone(d, Side::Remote, None, cx))
            .test_support()
    }
}

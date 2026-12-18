mod history;

use super::*;
use history::{History, Navigation};
use rusterm_session::Job;
use rusterm_sftp_engine::{Entry, Listing, join};
use tokio_util::sync::CancellationToken;

pub(super) struct Browser {
    pub visible: bool,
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
            visible: false,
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
    fn path(&self) -> String {
        self.list
            .as_ref()
            .map_or_else(|| ".".into(), |l| l.path.clone())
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
                "Пропущено ссылок и особых файлов · {}",
                list.skipped
            ))
        } else {
            None
        };
        let direction = std::mem::take(&mut self.navigation);
        if let Some(previous) = &self.list {
            self.history.arrived(&previous.path, &list.path, direction);
        }
        self.list = Some(list);
        self.progress = None;
        self.pending = None;
    }
    pub fn failed(&mut self, error: String) {
        self.navigation = Navigation::Open;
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
                if let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id) {
                    tab.request(path, action);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn file_row(
        entry: &Entry,
        i: usize,
        busy: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = entry.name.clone();
        let dir = entry.directory;
        let mut r = row()
            .id(("entry", i))
            .w_full()
            .h(px(32.))
            .rounded_md()
            .px_2()
            .child(
                Icon::new(if dir {
                    IconName::Folder
                } else {
                    IconName::File
                })
                .small()
                .text_color(rgb(if dir { 0xdabc89 } else { MUTED })),
            )
            .child(div().min_w_0().flex_1().truncate().child(name.clone()));
        if dir {
            r = r
                .child(
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .text_color(rgb(MUTED)),
                )
                .when(!busy, |d| {
                    d.role(Role::Button)
                        .aria_label(name.clone())
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.bg(rgb(0x353535)))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(0x292929)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(tab) = this.current_mut()
                                && let Ok(path) = join(&tab.files.path(), &name)
                            {
                                tab.request(path, FileAction::List);
                                cx.notify();
                            }
                        }))
                });
        } else {
            r = r.child(muted().child(pretty(entry.size))).child(
                icon(("download", i), IconName::ArrowDown, "Скачать в папку")
                    .accessibility_label(format!("Скачать {name}"))
                    .tooltip(format!("Скачать {name}"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_transfer(Some(name.clone()), cx)
                    })),
            );
        }
        r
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

    pub(super) fn file_panel(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let browser = &tab.files;
        let busy = browser.pending.is_some();
        let disabled = busy || browser.list.is_none();
        let path = browser.path();
        let up = path
            .rsplit_once('/')
            .map_or("/", |(head, _)| if head.is_empty() { "/" } else { head })
            .to_string();
        let mut panel = column()
            .w(px(if w.viewport_size().width < px(860.) {
                252.
            } else {
                320.
            }))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(BORDER))
            .p_2()
            .gap_2()
            .text_size(px(13.))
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
            )
            .child(
                row()
                    .child(
                        Button::new("upload")
                            .small()
                            .label("Загрузить")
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
                panel = panel.child(muted().p_2().child("Папка пуста"));
            }
            let view = cx.entity();
            let id = tab.id;
            let list_id = SharedString::from(format!("files-{id}-{}", list.path));
            panel = panel.child(
                uniform_list(list_id, list.entries.len(), move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(list) = this
                            .current()
                            .filter(|t| t.id == id)
                            .and_then(|t| t.files.list.as_ref())
                        else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|i| {
                                list.entries
                                    .get(i)
                                    .map(|entry| Self::file_row(entry, i, busy, cx))
                            })
                            .collect()
                    })
                })
                .flex_1()
                .min_h_0(),
            );
        }
        if busy {
            let label = browser.progress.map_or_else(
                || "Загрузка…".to_string(),
                |(n, total)| format!("{} / {}", pretty(n), pretty(total)),
            );
            panel = panel.child(row().child(muted().flex_1().child(label)).when(
                browser.transfer,
                |d| {
                    d.child(icon("stop", IconName::Close, "Отменить передачу").on_click(
                        cx.listener(|this, _, _, _| {
                            if let Some(tab) = this.current() {
                                tab.files.cancel();
                            }
                        }),
                    ))
                },
            ));
            if let Some((n, total)) = browser.progress {
                panel = panel.child(
                    div()
                        .h(px(3.))
                        .w(relative(n as f32 / total.max(1) as f32))
                        .bg(rgb(ACCENT)),
                );
            }
        }
        panel.when_some(browser.status.clone(), |d, status| {
            d.child(muted().max_h(px(72.)).overflow_hidden().child(status))
        })
    }
}

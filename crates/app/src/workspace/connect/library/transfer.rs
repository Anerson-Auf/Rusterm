use super::*;
use rusterm_session::{
    Hop,
    server_file::{self, Preview},
};

pub(super) enum Notice {
    Working,
    Error(String),
    Importing(usize),
    Imported(usize),
    Exported(usize),
    Skipped(usize, usize),
}

impl Notice {
    pub fn label(&self) -> String {
        match self {
            Self::Working | Self::Importing(_) => tr::server_file_busy().into(),
            Self::Error(error) => tr::server_file_error(error),
            Self::Imported(n) => tr::server_imported(*n),
            Self::Exported(n) => tr::server_exported(*n),
            Self::Skipped(0, n) => tr::server_unsupported(*n),
            Self::Skipped(n, 0) => tr::server_skipped(*n),
            Self::Skipped(n, m) => {
                format!("{}, {}", tr::server_skipped(*n), tr::server_unsupported(*m))
            }
        }
    }
}

pub(super) struct Review {
    data: Preview,
    selected: Vec<bool>,
    count: usize,
    cursor: usize,
    scroll: UniformListScrollHandle,
    pub(super) focus: FocusHandle,
}

impl Review {
    fn new(data: Preview, cx: &Context<Workspace>) -> Self {
        let count = data.entries.len();
        Self {
            data,
            selected: vec![true; count],
            count,
            cursor: 0,
            scroll: UniformListScrollHandle::default(),
            focus: cx.focus_handle(),
        }
    }

    fn toggle(&mut self, i: usize) {
        if let Some(selected) = self.selected.get_mut(i) {
            self.cursor = i;
            *selected = !*selected;
            if *selected {
                self.count += 1;
            } else {
                self.count -= 1;
            }
        }
    }

    fn item(&self, index: usize, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let server = &self.data.entries[index];
        let checked = self.selected[index];
        let via = &server.options.via;
        let mut detail = if via.is_empty() {
            format!(
                "{}, {}, {}",
                server.profile.label(),
                server.profile.port,
                server.folder
            )
        } else {
            let path = via
                .iter()
                .map(Hop::label)
                .chain([Hop::from(&server.profile).label()])
                .collect::<Vec<_>>();
            format!("{}, {}", path.join(" → "), server.folder)
        };
        if let Some(hints) = self.data.skipped_identity(index) {
            detail.push_str(&format!(", {} {hints}", tr::server_identity_skipped()));
        }
        row()
            .id(("import-server", index))
            .h(px(48.))
            .px_2()
            .rounded_md()
            .role(Role::Button)
            .aria_selected(checked)
            .aria_label(format!("{}, {detail}", server.name))
            .cursor_pointer()
            .when(self.cursor == index, |d| d.bg(rgb(colors(cx).selection)))
            .hover(|d| d.bg(rgb(colors(cx).hover)))
            .child(
                Icon::new(if checked {
                    IconName::CircleCheck
                } else {
                    IconName::Square
                })
                .text_color(rgb(if checked {
                    colors(cx).palette.accent
                } else {
                    colors(cx).muted
                })),
            )
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(server.name.clone()),
                            )
                            .when(!via.is_empty(), |d| {
                                d.child(muted(cx).child(format!(
                                    "{} ({})",
                                    tr::jump_via(),
                                    via.len()
                                )))
                            }),
                    )
                    .child(
                        muted(cx)
                            .id(("import-route", index))
                            .overflow_x_scroll()
                            .child(div().whitespace_nowrap().child(detail)),
                    ),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(review) = &mut this.form.library.review {
                    review.toggle(index);
                    review.focus.focus(w, cx);
                    cx.notify();
                }
            }))
            .test_support()
    }

    pub fn panel(&self, wide: bool, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let all = self.count == self.selected.len();
        column()
            .w(px(if wide { 680. } else { 460. }))
            .h(px(if wide { 460. } else { 308. }))
            .gap_2()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Workspace::review_keys))
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(18.))
                            .child(tr::server_preview()),
                    )
                    .child(
                        Button::new("select-servers")
                            .small()
                            .label(if all {
                                tr::server_uncheck_all()
                            } else {
                                tr::server_check_all()
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(review) = &mut this.form.library.review {
                                    review.selected.fill(!all);
                                    review.count = if all { 0 } else { review.selected.len() };
                                    review.focus.focus(w, cx);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(muted(cx).child(tr::server_import_note()))
            .when(self.data.unsupported > 0, |d| {
                d.child(muted(cx).child(tr::server_unsupported(self.data.unsupported)))
            })
            .child(
                uniform_list(
                    "import-list",
                    self.data.entries.len(),
                    move |range, _, cx| {
                        view.update(cx, |this, cx| {
                            let Some(review) = &this.form.library.review else {
                                return vec![];
                            };
                            range
                                .filter(|&i| i < review.data.entries.len())
                                .map(|i| review.item(i, cx))
                                .collect()
                        })
                    },
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
            .child(
                row()
                    .child(muted(cx).flex_1().when(self.data.skipped > 0, |d| {
                        d.child(tr::server_skipped(self.data.skipped))
                    }))
                    .child(
                        Button::new("cancel-import").label(tr::cancel()).on_click(
                            cx.listener(|this, _, w, cx| this.finish_import(false, w, cx)),
                        ),
                    )
                    .child(
                        Button::new("confirm-import")
                            .primary()
                            .label(tr::server_import_count(self.count))
                            .disabled(self.count == 0)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.finish_import(true, w, cx)),
                            ),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn import_servers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.library.busy {
            return;
        }
        self.form.library.busy = true;
        self.form.library.notice = Some(Notice::Working);
        let saved = self.profiles.saved.clone();
        let user = self.form.user.read(cx).value().to_string();
        let selection = pick_path(false, cx);
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let result = if let Some(path) = selection.await {
                Some(
                    cx.background_executor()
                        .spawn(async move { server_file::preview(&path, &saved, &user) })
                        .await,
                )
            } else {
                None
            };
            let _ = view.update_in(cx, |this, w, cx| {
                let list = &mut this.form.library;
                list.busy = false;
                list.notice = match result {
                    None => None,
                    Some(Err(error)) => Some(Notice::Error(error.to_string())),
                    Some(Ok(data)) if data.entries.is_empty() => {
                        Some(Notice::Skipped(data.skipped, data.unsupported))
                    }
                    Some(Ok(data)) => {
                        let review = Review::new(data, cx);
                        if this.active.is_none() && !this.equipment.visible && this.editor.is_none()
                        {
                            review.focus.focus(w, cx);
                        }
                        list.review = Some(review);
                        None
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn review_keys(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.form.library.review.as_mut() else {
            return;
        };
        match e.keystroke.key.as_str() {
            "up" => review.cursor = review.cursor.saturating_sub(1),
            "down" => review.cursor = (review.cursor + 1).min(review.selected.len() - 1),
            "space" => review.toggle(review.cursor),
            "escape" => self.finish_import(false, w, cx),
            _ => return,
        }
        if let Some(review) = &self.form.library.review {
            review
                .scroll
                .scroll_to_item(review.cursor, ScrollStrategy::Nearest);
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn finish_import(&mut self, accept: bool, w: &mut Window, cx: &mut Context<Self>) {
        let list = &mut self.form.library;
        let Some(review) = list.review.take() else {
            return;
        };
        if accept && review.count != 0 {
            let change = review.data.select(&review.selected);
            if self.store.edit(change) {
                list.busy = true;
                list.notice = Some(Notice::Importing(review.count));
            } else {
                list.notice = Some(Notice::Error(tr::store_unavailable().into()));
            }
        }
        self.focus_servers(w, cx);
        cx.notify();
    }

    pub(super) fn export_servers(&mut self, cx: &mut Context<Self>) {
        if self.form.library.busy || self.profiles.saved.is_empty() {
            return;
        }
        self.form.library.busy = true;
        self.form.library.notice = Some(Notice::Working);
        let saved = self.profiles.saved.clone();
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&dir, Some("servers.json"));
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            match server_file::export(&path, &saved) {
                                Ok(()) => Notice::Exported(saved.len()),
                                Err(e)
                                    if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                                        e.kind() == std::io::ErrorKind::AlreadyExists
                                    }) =>
                                {
                                    Notice::Error(tr::server_file_exists().into())
                                }
                                Err(e) => Notice::Error(e.to_string()),
                            }
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Notice::Error(tr::store_unavailable().into())),
            };
            let _ = view.update(cx, |this, cx| {
                this.form.library.busy = false;
                this.form.library.notice = result;
                cx.notify();
            });
        })
        .detach();
    }
}

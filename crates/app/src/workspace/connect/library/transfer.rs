use super::*;
use rusterm_session::{
    Hop,
    server_file::{self, Preview},
};

pub(super) enum Notice {
    Working,
    Error(String),
    Importing(usize, usize, String),
    Imported(usize, usize),
    Exported(usize),
    Skipped(usize, usize),
    LocalBookmarksPresent,
}

impl Notice {
    pub fn label(&self) -> String {
        match self {
            Self::Working | Self::Importing(..) => tr::server_file_busy().into(),
            Self::Error(error) => tr::server_file_error(error),
            Self::Imported(n, 0) => tr::server_imported(*n),
            Self::Imported(n, p) => tr::passwords_imported(*n, *p),
            Self::Exported(n) => tr::server_exported(*n),
            Self::LocalBookmarksPresent => tr::electerm_import_note().into(),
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
    pub(super) search: Entity<InputState>,
    fields: Vec<String>,
    visible: Vec<usize>,
    selected: Vec<bool>,
    include_passwords: bool,
    pub(super) count: usize,
    cursor: usize,
    scroll: UniformListScrollHandle,
    pub(super) focus: FocusHandle,
}

impl Review {
    fn new(data: Preview, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let count = data.entries.len();
        let search = field(w, cx, tr::server_search());
        cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if let Some(review) = &mut this.form.library.review
                && review.search == input
                && matches!(event, InputEvent::Change)
            {
                let query = input.read(cx).value().trim().to_lowercase();
                review.visible = review
                    .fields
                    .iter()
                    .enumerate()
                    .filter_map(|(i, text)| index::rank(text, &query).map(|_| i))
                    .collect();
                review.cursor = 0;
                if !review.visible.is_empty() {
                    review.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            }
        })
        .detach();
        Self {
            search,
            fields: data.entries.iter().map(index::searchable).collect(),
            visible: (0..count).collect(),
            data,
            include_passwords: false,
            selected: vec![true; count],
            count,
            cursor: 0,
            scroll: UniformListScrollHandle::default(),
            focus: cx.focus_handle(),
        }
    }

    fn toggle(&mut self, pos: usize) {
        let Some(&i) = self.visible.get(pos) else {
            return;
        };
        if let Some(selected) = self.selected.get_mut(i) {
            self.cursor = pos;
            *selected = !*selected;
            if *selected {
                self.count += 1;
            } else {
                self.count -= 1;
            }
        }
    }

    fn item(&self, pos: usize, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let index = self.visible[pos];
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
        if self.data.has_password(index) {
            let status = if self.data.password_only(index) {
                tr::import_password_only()
            } else {
                tr::password()
            };
            detail = format!("{status} · {detail}");
        }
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
            .when(self.cursor == pos, |d| d.bg(rgb(colors(cx).selection)))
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
                    review.toggle(pos);
                    review.focus.focus(w, cx);
                    cx.notify();
                }
            }))
            .test_support()
    }

    pub fn panel(&self, wide: bool, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let all = self.visible.iter().all(|&i| self.selected[i]);
        let (new, passwords) = self.data.selected_counts(&self.selected);
        let count = if self.include_passwords {
            self.count
        } else {
            new
        };
        column()
            .w(px(if wide { 680. } else { 460. }))
            .h(px(if wide { 460. } else { 308. }))
            .gap_2()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Workspace::review_keys))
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
                            .disabled(self.visible.is_empty())
                            .label(if all {
                                tr::server_uncheck_all()
                            } else {
                                tr::server_check_all()
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(review) = &mut this.form.library.review {
                                    for &i in &review.visible {
                                        review.selected[i] = !all;
                                    }
                                    review.count = review.selected.iter().filter(|&&v| v).count();
                                    review.focus.focus(w, cx);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .map(|panel| {
                if passwords > 0 {
                    panel.child(
                        Button::new("import-passwords")
                            .small()
                            .ghost()
                            .aria_selected(self.include_passwords)
                            .icon(if self.include_passwords {
                                IconName::CircleCheck
                            } else {
                                IconName::Square
                            })
                            .label(tr::import_passwords(passwords))
                            .tooltip(tr::import_passwords_help())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(review) = &mut this.form.library.review {
                                    review.include_passwords = !review.include_passwords;
                                    cx.notify();
                                }
                            })),
                    )
                } else {
                    panel.child(muted(cx).child(if self.data.local_electerm {
                        tr::electerm_import_note()
                    } else {
                        tr::server_import_note()
                    }))
                }
            })
            .child(
                Input::new(&self.search)
                    .id("import-search")
                    .cleanable(true)
                    .aria_label(tr::server_search()),
            )
            .when(self.visible.is_empty(), |d| {
                d.child(muted(cx).child(tr::no_servers()))
            })
            .when(self.data.unsupported > 0, |d| {
                d.child(muted(cx).child(tr::server_unsupported(self.data.unsupported)))
            })
            .child(
                uniform_list("import-list", self.visible.len(), move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(review) = &this.form.library.review else {
                            return vec![];
                        };
                        range
                            .filter(|&i| i < review.visible.len())
                            .map(|i| review.item(i, cx))
                            .collect()
                    })
                })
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
                            .label(if self.include_passwords && passwords > 0 {
                                tr::import_with_passwords(count)
                            } else {
                                tr::server_import_count(count)
                            })
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.finish_import(true, w, cx)),
                            ),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn import_servers(
        &mut self,
        electerm: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.library.busy {
            return;
        }
        self.form.library.busy = true;
        self.form.library.notice = Some(Notice::Working);
        let profiles = self.profiles.snapshot();
        let user = self.form.user.read(cx).value().to_string();
        let selection = (!electerm).then(|| pick_path(false, cx));
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let result = match selection {
                Some(pick) => match pick.await {
                    Some(path) => Some(
                        cx.background_executor()
                            .spawn(
                                async move { server_file::preview_file(&path, &profiles, &user) },
                            )
                            .await,
                    ),
                    None => None,
                },
                None => Some(
                    cx.background_executor()
                        .spawn(async move { server_file::preview_electerm(&profiles.saved, &user) })
                        .await,
                ),
            };
            let _ = view.update_in(cx, |this, w, cx| {
                let list = &mut this.form.library;
                list.busy = false;
                list.notice = match result {
                    None => None,
                    Some(Err(error)) => Some(Notice::Error(error.to_string())),
                    Some(Ok(data))
                        if data.entries.is_empty() && data.local_electerm && data.skipped > 0 =>
                    {
                        Some(Notice::LocalBookmarksPresent)
                    }
                    Some(Ok(data)) if data.entries.is_empty() => {
                        Some(Notice::Skipped(data.skipped, data.unsupported))
                    }
                    Some(Ok(data)) => {
                        let review = Review::new(data, w, cx);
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
            "f" if e.keystroke.modifiers.control => {
                review.search.update(cx, |input, cx| input.focus(w, cx));
            }
            "escape" => self.finish_import(false, w, cx),
            _ if review.visible.is_empty() => return,
            "enter" | "down" if !review.focus.is_focused(w) => review.focus.focus(w, cx),
            _ if !review.focus.is_focused(w) => return,
            "up" => review.cursor = review.cursor.saturating_sub(1),
            "down" => review.cursor = (review.cursor + 1).min(review.visible.len() - 1),
            "space" => review.toggle(review.cursor),
            _ => return,
        }
        if let Some(review) = &self.form.library.review
            && !review.visible.is_empty()
        {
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
        let (new, passwords) = review.data.selected_counts(&review.selected);
        let passwords = if review.include_passwords {
            passwords
        } else {
            0
        };
        if accept && (new > 0 || passwords > 0) {
            let mut folders = review
                .data
                .entries
                .iter()
                .zip(&review.selected)
                .enumerate()
                .filter_map(|(i, (s, &checked))| {
                    (checked && (review.include_passwords || !review.data.password_only(i)))
                        .then_some(&s.folder)
                });
            let folder = folders
                .next()
                .filter(|first| folders.all(|f| f == *first))
                .cloned()
                .unwrap_or_default();
            let change = if passwords > 0 {
                review.data.select_with_passwords(&review.selected)
            } else {
                review.data.select(&review.selected)
            };
            if self.store.edit(change) {
                list.busy = true;
                list.notice = Some(Notice::Importing(new, passwords, folder));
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

use super::*;
use gpui_kit::base::TestSupportExt as _;
use index::{Filter, Index, Item};
use rusterm_session::{Server, ServerChange};

mod edit;
mod index;
#[cfg(test)]
mod tests;
mod transfer;

const ROW_HEIGHT: f32 = 48.;

pub(super) struct Library {
    index: Index,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    cursor: usize,
    selected: Option<i64>,
    editor: Option<edit::Editor>,
    busy: bool,
    review: Option<transfer::Review>,
    notice: Option<transfer::Notice>,
    compact: bool,
}

impl Library {
    pub fn new(profiles: &Profiles, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = field(w, cx, tr::server_search());
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.form.library.filter(&this.profiles, cx, false);
                cx.notify();
            }
        })
        .detach();
        Self {
            index: Index::new(profiles),
            search,
            scroll: UniformListScrollHandle::default(),
            cursor: 0,
            selected: None,
            editor: None,
            busy: false,
            review: None,
            notice: None,
            compact: false,
        }
    }

    pub fn refresh_language(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.search.update(cx, |input, cx| {
            input.set_placeholder(tr::server_search(), w, cx)
        });
        if let Some(review) = &self.review {
            review.search.update(cx, |input, cx| {
                input.set_placeholder(tr::server_search(), w, cx)
            });
        }
        if let Some(editor) = &self.editor {
            editor.refresh_language(w, cx);
        }
    }

    pub fn showing_form(&self, w: &Window) -> bool {
        self.review.is_none() && self.editor.is_none() && (!self.compact || wide_form(w))
    }

    pub(super) fn selected_id(&self) -> Option<i64> {
        self.selected
    }

    pub(super) fn busy(&self) -> bool {
        self.busy
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.editor = None;
        self.review = None;
        self.compact = false;
    }

    fn filter(&mut self, profiles: &Profiles, cx: &App, keep: bool) {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let offset = (-f32::from(handle.offset().y)).max(0.);
        let first = (offset / ROW_HEIGHT) as usize;
        let anchor = self.index.rows.get(first).cloned();
        let previous = self.index.rows.get(self.cursor).cloned();
        self.index.filter(profiles, &self.search.read(cx).value());
        if !keep {
            self.cursor = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            return;
        }
        let position = |old: Item| {
            self.index.rows.iter().position(|row| match (row, &old) {
                (Item::Saved(_, a), Item::Saved(_, b)) => a == b,
                (Item::Folder(a, _), Item::Folder(b, _)) => a == b,
                _ => row == &old,
            })
        };
        self.cursor = previous.and_then(position).unwrap_or(0);
        if first != 0
            && let Some(i) = anchor.and_then(position)
        {
            let y = i as f32 * ROW_HEIGHT + offset % ROW_HEIGHT;
            handle.set_offset(point(px(0.), px(-y)));
        }
    }
}

impl Workspace {
    fn recent_server(&self, profile: &Profile) -> Option<i64> {
        let mut matches = self.profiles.saved.iter().filter(|entry| {
            entry.server.profile == *profile && entry.server.options.via.is_empty()
        });
        let id = matches.next()?.id;
        if matches.next().is_some() {
            return None;
        }
        self.profiles.password_reference(id)?;
        Some(id)
    }

    pub(in crate::workspace) fn matching_servers(&self, query: &str) -> Vec<usize> {
        self.form.library.index.quick_matches(&self.profiles, query)
    }

    pub(in crate::workspace) fn choose_server(
        &mut self,
        id: i64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.profiles.saved.iter().position(|s| s.id == id) {
            self.open_server(&Item::Saved(i, id), false, w, cx);
        }
    }

    fn matching_server(
        &self,
        id: Option<i64>,
        profile: &Profile,
    ) -> Option<&rusterm_session::SavedServer> {
        let id = id?;
        self.profiles
            .saved
            .iter()
            .find(|s| s.id == id && s.server.profile == *profile)
    }

    pub(in crate::workspace) fn server_for(
        &self,
        profile: &Profile,
    ) -> Option<&rusterm_session::SavedServer> {
        self.matching_server(self.form.library.selected, profile)
            .filter(|s| s.server.options.via == self.form.via.path)
    }

    pub(in crate::workspace) fn restore_server(&mut self, id: Option<i64>, profile: &Profile) {
        self.form.library.selected = self.matching_server(id, profile).map(|s| s.id);
    }

    pub(in crate::workspace) fn show_profiles(&mut self, profiles: Profiles, cx: &App) {
        let list = &mut self.form.library;
        let updated = !std::sync::Arc::ptr_eq(&self.profiles.saved, &profiles.saved);
        if updated {
            list.index.rebuild(&profiles);
        }
        if profiles.saved.is_empty()
            && self.profiles.recent.is_empty()
            && !profiles.recent.is_empty()
            && list.index.filter == Filter::Saved
        {
            list.index.filter = Filter::Recent;
        }
        if updated || list.index.filter == Filter::Recent {
            list.filter(&profiles, cx, true);
        }
        self.profiles = profiles;
        if updated && self.commands.is_some() {
            self.refresh_commands(cx);
        }
    }

    pub(in crate::workspace) fn command_servers(
        &self,
        query: &str,
        quick: bool,
    ) -> Vec<(usize, i64)> {
        let library = &self.form.library;
        if library.busy || library.editor.is_some() || library.review.is_some() {
            return Vec::new();
        }
        let hits = if quick {
            self.matching_servers(query)
        } else {
            library.index.matching(query)
        };
        hits.into_iter()
            .filter_map(|i| self.profiles.saved.get(i).map(|s| (i, s.id)))
            .collect()
    }

    pub(in crate::workspace) fn select_command_recent(
        &mut self,
        index: usize,
        profile: &Profile,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_server(&Item::Recent(index, profile.clone()), false, w, cx);
    }

    fn browse_servers(
        &mut self,
        filter: Filter,
        folder: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = &mut self.form.library;
        library.index.filter = filter;
        library.index.folder = folder;
        library.search.update(cx, |state, cx| {
            state.set_value("", w, cx);
            state.focus(w, cx);
        });
        library.filter(&self.profiles, cx, false);
        cx.notify();
    }

    fn open_server(&mut self, item: &Item, connect: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.library.busy
            || self.form.library.editor.is_some()
            || self.form.library.review.is_some()
        {
            return;
        }
        let (profile, selected) = match item {
            Item::Folder(path, _) => {
                self.browse_servers(Filter::Saved, path.clone(), w, cx);
                return;
            }
            Item::Recent(_, profile) => (profile.clone(), self.recent_server(profile)),
            Item::Saved(index, id) => {
                let Some(entry) = self.profiles.saved.get(*index).filter(|s| s.id == *id) else {
                    return;
                };
                (entry.server.profile.clone(), Some(*id))
            }
        };
        let explicit = self.active.is_none() && self.form.via.selected.is_some();
        let path = self
            .matching_server(selected, &profile)
            .map(|s| s.server.options.via.clone())
            .unwrap_or_default();
        let changed = explicit && !path.is_empty() && self.form.via.path != path;
        let via = if explicit && !changed {
            self.form.via.clone()
        } else {
            JumpRoute::saved(path)
        };
        self.load_profile(&profile, w, cx);
        self.form.via = via;
        self.form.library.selected = selected;
        if connect && !changed && (profile.key.is_some() || self.saved_action(cx).is_some()) {
            self.connect(w, cx);
        }
        cx.notify();
    }

    fn server_keys(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let library = &mut self.form.library;
        let end = library.index.rows.len().saturating_sub(1);
        match e.keystroke.key.as_str() {
            "up" => library.cursor = library.cursor.saturating_sub(1),
            "down" => library.cursor = (library.cursor + 1).min(end),
            "enter" => {
                if let Some(item) = library.index.rows.get(library.cursor).cloned() {
                    self.open_server(&item, true, w, cx);
                }
            }
            "escape" => {
                if library.search.read(cx).value().is_empty() {
                    library.compact = false;
                    self.form.host.update(cx, |input, cx| input.focus(w, cx));
                } else {
                    library
                        .search
                        .update(cx, |input, cx| input.set_value("", w, cx));
                }
            }
            _ => return,
        }
        let library = &self.form.library;
        library
            .scroll
            .scroll_to_item(library.cursor, ScrollStrategy::Nearest);
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }

    fn server_row(
        &self,
        item: &Item,
        index: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let library = &self.form.library;
        let palette = colors(cx);
        let mut favorite = false;
        let mut selected = false;
        let mut color = None;
        let (key, icon_name, name, subtitle): (ElementId, _, _, _) = match item {
            Item::Folder(path, count) => (
                SharedString::from(format!("group-{path}")).into(),
                IconName::FolderClosed,
                path.rsplit('/').next().unwrap_or(path).to_owned(),
                count.to_string(),
            ),
            Item::Saved(index, id) => {
                let s = &self.profiles.saved[*index].server;
                favorite = s.favorite;
                color = s.color;
                selected = library.selected == Some(*id);
                let mut detail = format!("{}, {}", s.profile.label(), s.profile.port);
                if self.profiles.password_reference(*id).is_some() {
                    detail.push_str(", ");
                    detail.push_str(if s.profile.key.is_some() {
                        tr::key_saved()
                    } else {
                        tr::password_saved()
                    });
                } else if s.profile.key.is_some() {
                    detail.push_str(", ");
                    detail.push_str(tr::key());
                }
                if !s.options.via.is_empty() {
                    detail.push_str(", ProxyJump");
                }
                if !s.folder.is_empty() && s.folder != library.index.folder {
                    detail.push_str(&format!(", {}", s.folder));
                }
                if !s.tags.is_empty() {
                    detail.push_str(&format!(", {}", s.tags.join(", ")));
                }
                (
                    ("saved-server", *id as usize).into(),
                    IconName::SquareTerminal,
                    s.name.clone(),
                    detail,
                )
            }
            Item::Recent(id, p) => {
                let saved = self.recent_server(p);
                selected = saved.is_some() && library.selected == saved;
                let method = match &p.key {
                    None if saved.is_some() => tr::password_saved(),
                    Some(_) if saved.is_some() => tr::key_saved(),
                    Some(LoginKey::Agent { agent, .. }) => agent.label(),
                    Some(LoginKey::Certificate { .. }) => tr::certificate(),
                    Some(LoginKey::File(_)) => tr::key(),
                    Some(LoginKey::Interactive { .. }) => tr::interactive_login(),
                    None => tr::password(),
                };
                (
                    ("recent-host", *id).into(),
                    IconName::SquareTerminal,
                    p.label(),
                    format!("{}, {method}", p.port),
                )
            }
        };
        let row_item = item.clone();
        let direct = item.clone();
        row()
            .id(key)
            .h(px(ROW_HEIGHT))
            .gap_2()
            .px_2()
            .rounded_md()
            .role(Role::Button)
            .focusable()
            .tab_stop(true)
            .aria_label(format!("{name}, {subtitle}"))
            .aria_selected(selected)
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(palette.selection)))
            .when(index == library.cursor, |row| {
                row.border_l_2().border_color(rgb(palette.palette.accent))
            })
            .hover(|row| row.bg(rgb(palette.hover)))
            .focus_visible(|row| row.bg(rgb(palette.selection)))
            .child(
                Icon::new(icon_name)
                    .small()
                    .text_color(rgb(color.unwrap_or(palette.muted))),
            )
            .child(
                column()
                    .flex_1()
                    .child(div().truncate().child(name))
                    .child(muted(cx).truncate().child(subtitle)),
            )
            .when(favorite, |row| {
                row.child(
                    Icon::new(IconName::StarFill)
                        .small()
                        .text_color(rgb(palette.palette.accent)),
                )
            })
            .when(!matches!(item, Item::Folder(..)), |row| {
                row.child(
                    icon(("open-server", index), IconName::ArrowRight, tr::connect()).on_click(
                        cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.open_server(&direct, true, w, cx);
                        }),
                    ),
                )
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.form.library.cursor = index;
                this.open_server(&row_item, e.click_count() >= 2, w, cx);
            }))
            .test_support()
    }

    fn server_list(&self, wide: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let list = &self.form.library;
        let index = &list.index;
        let view = cx.entity();
        let searching = !list.search.read(cx).value().trim().is_empty();
        let cannot_import = list.busy || list.editor.is_some() || self.storage_error.is_some();
        let mut top = row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr::servers()),
            )
            .child(
                Button::new("import-electerm")
                    .xsmall()
                    .ghost()
                    .label("Electerm")
                    .tooltip(tr::electerm_local())
                    .disabled(cannot_import)
                    .on_click(cx.listener(|this, _, w, cx| this.import_servers(true, w, cx))),
            )
            .child(
                icon("import-servers", IconName::ArrowDown, tr::server_import())
                    .disabled(cannot_import)
                    .on_click(cx.listener(|this, _, w, cx| this.import_servers(false, w, cx))),
            )
            .child(
                icon("export-servers", IconName::ArrowUp, tr::server_export())
                    .tooltip(format!(
                        "{}. {}",
                        tr::server_export(),
                        tr::server_export_note()
                    ))
                    .disabled(list.busy || list.editor.is_some() || self.profiles.saved.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.export_servers(cx))),
            )
            .child(
                icon("new-server", IconName::Plus, tr::new_server())
                    .disabled(list.busy || list.editor.is_some())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.load_profile(
                            &Profile {
                                host: String::new(),
                                user: String::new(),
                                port: 22,
                                key: None,
                            },
                            w,
                            cx,
                        );
                        this.form.host.update(cx, |input, cx| input.focus(w, cx));
                    })),
            );
        if !wide {
            top = top.child(icon("hide-servers", IconName::Close, tr::close()).on_click(
                cx.listener(|this, _, w, cx| {
                    this.form.library.compact = false;
                    this.form.host.update(cx, |input, cx| input.focus(w, cx));
                    cx.notify();
                }),
            ));
        }
        let mut panel = column()
            .w(px(if wide { 300. } else { 440. }))
            .max_w_full()
            .h(px(if wide { 450. } else { 330. }))
            .gap_2()
            .child(top)
            .when_some(list.notice.as_ref(), |p, n| {
                p.child(
                    row()
                        .child(muted(cx).min_w_0().flex_1().child(n.label()))
                        .when(!list.busy, |line| {
                            line.child(
                                icon("close-server-notice", IconName::Close, tr::close()).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.form.library.notice = None;
                                        cx.notify();
                                    }),
                                ),
                            )
                        }),
                )
            })
            .child(
                div()
                    .capture_key_down(cx.listener(Self::server_keys))
                    .child(
                        Input::new(&list.search)
                            .id("server-search")
                            .cleanable(true)
                            .aria_label(tr::server_search()),
                    ),
            )
            .child(
                row().gap_1().children(
                    [
                        ("server-all", Filter::Saved, tr::saved_servers()),
                        ("server-stars", Filter::Favorites, tr::favorites()),
                        ("server-recent", Filter::Recent, tr::recent()),
                    ]
                    .map(|(id, filter, label)| {
                        Button::new(id)
                            .small()
                            .label(label)
                            .aria_selected(index.filter == filter)
                            .when(index.filter == filter, |b| b.primary())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.browse_servers(filter, String::new(), w, cx)
                            }))
                    }),
                ),
            );
        if !searching && index.filter == Filter::Saved && !index.folder.is_empty() {
            let up = index.folder.rsplit_once('/').map_or("", |v| v.0).to_owned();
            panel =
                panel.child(
                    row()
                        .child(icon("server-up", IconName::ArrowUp, tr::up()).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.browse_servers(Filter::Saved, up.clone(), w, cx)
                            }),
                        ))
                        .child(div().flex_1().truncate().child(index.folder.clone())),
                );
        }
        if index.rows.is_empty() {
            panel = panel.child(muted(cx).pt_3().child(if searching {
                tr::no_servers()
            } else if index.filter == Filter::Favorites {
                tr::server_star_hint()
            } else {
                tr::empty_servers()
            }));
        } else {
            panel = panel.child(
                uniform_list("server-list", index.rows.len(), move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        range
                            .filter_map(|i| {
                                this.form
                                    .library
                                    .index
                                    .rows
                                    .get(i)
                                    .map(|item| this.server_row(item, i, cx))
                            })
                            .collect()
                    })
                })
                .track_scroll(&list.scroll)
                .min_h_0()
                .flex_1(),
            );
        }
        panel
    }

    pub(super) fn connection_layout(
        &self,
        wide: bool,
        form: Div,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let library = &self.form.library;
        let mut content = div()
            .flex()
            .gap_5()
            .p_5()
            .mx_auto()
            .my_auto()
            .flex_shrink_0();
        if let Some(review) = &library.review {
            return column()
                .id("connection")
                .flex_1()
                .overflow_y_scroll()
                .child(content.child(review.panel(wide, cx)))
                .into_any_element();
        }
        if wide || library.compact {
            content = content.child(
                div()
                    .when(library.editor.is_some(), |panel| panel.opacity(0.55))
                    .child(self.server_list(wide, cx)),
            );
        }
        if wide || !library.compact {
            content = content.child(if let Some(editor) = library.editor.as_ref() {
                editor.panel(library, self.form.error.clone(), cx)
            } else {
                form
            });
        }
        column()
            .id("connection")
            .flex_1()
            .overflow_y_scroll()
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.modifiers.control && e.keystroke.key == "f" {
                    this.focus_servers(w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .child(content)
            .into_any_element()
    }

    pub(in crate::workspace) fn open_library(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.switch(None, w, cx);
        self.focus_servers(w, cx);
    }

    pub(super) fn focus_servers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = &self.form.library.review {
            review.focus.focus(w, cx);
            return;
        }
        if self.form.library.editor.is_some() {
            return;
        }
        self.form.library.compact = !wide_form(w);
        self.form
            .library
            .search
            .update(cx, |state, cx| state.focus(w, cx));
        cx.notify();
    }

    pub(super) fn server_label(&self) -> &'static str {
        if self.form.library.selected.is_some() {
            tr::edit_server()
        } else {
            tr::save_server()
        }
    }
}

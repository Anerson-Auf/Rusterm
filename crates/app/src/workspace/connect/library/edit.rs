use super::*;
use rusterm_session::ServerOptions;

mod tmux;

pub(super) struct Editor {
    profile: Profile,
    connect_after_save: bool,
    remember_secret: Option<bool>,
    via: Vec<rusterm_session::Hop>,
    name: Entity<InputState>,
    folder: Entity<InputState>,
    tags: Entity<InputState>,
    favorite: bool,
    color: Option<u32>,
    confirm: bool,
    options_page: bool,
    keepalive: Entity<InputState>,
    tmux: Entity<InputState>,
    picker: Option<tmux::Picker>,
    custom_font: bool,
    font: Option<appearance::FontControls>,
}

impl Editor {
    pub fn refresh_language(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.folder.update(cx, |input, cx| {
            input.set_placeholder(tr::server_folder_hint(), w, cx)
        });
        self.tags.update(cx, |input, cx| {
            input.set_placeholder(tr::server_tags_hint(), w, cx)
        });
    }

    fn server(&self, cx: &App) -> anyhow::Result<Server> {
        let keepalive = self
            .keepalive
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .map_err(|_| anyhow::anyhow!(tr::invalid_keepalive()))?;
        let tmux = self.tmux.read(cx).value();
        let tmux = if tmux.is_empty() {
            None
        } else {
            Some(
                rusterm_session::TmuxSession::new(&tmux)
                    .ok_or_else(|| anyhow::anyhow!(tr::tmux_invalid()))?,
            )
        };
        Ok(Server {
            options: ServerOptions {
                keepalive,
                tmux,
                via: self.via.clone(),
                tunnels: Vec::new(),
                typography: self
                    .font
                    .as_ref()
                    .filter(|_| self.custom_font)
                    .map(|font| font.draft.clone()),
            },
            name: self.name.read(cx).value().to_string(),
            folder: self.folder.read(cx).value().to_string(),
            tags: self
                .tags
                .read(cx)
                .value()
                .split(',')
                .map(str::to_owned)
                .collect(),
            favorite: self.favorite,
            color: self.color,
            profile: self.profile.clone(),
        })
    }

    pub fn panel(&self, list: &Library, error: Option<String>, cx: &Context<Workspace>) -> Div {
        let saved = list.selected.is_some();
        let mut panel = column()
            .w(px(440.))
            .max_w_full()
            .flex_shrink_0()
            .p_5()
            .gap_3()
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).border))
            .rounded_xl()
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => this.cancel_edit(w, cx),
                    "enter"
                        if !this
                            .form
                            .library
                            .editor
                            .as_ref()
                            .is_some_and(|e| e.confirm || e.options_page) =>
                    {
                        this.save_server(false, false, cx)
                    }
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
            .child(
                row()
                    .child(
                        column()
                            .flex_1()
                            .child(div().text_size(px(18.)).child(if saved {
                                tr::edit_server()
                            } else {
                                tr::save_server()
                            }))
                            .child(muted(cx).truncate().child(format!(
                                "{}, {}",
                                self.profile.label(),
                                self.profile.port
                            ))),
                    )
                    .child(
                        icon("close-server-editor", IconName::Close, tr::cancel())
                            .disabled(list.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.cancel_edit(w, cx))),
                    ),
            );
        if let Some(picker) = &self.picker {
            return panel.child(picker.render(cx));
        }
        if self.confirm {
            panel = panel
                .child(div().child(tr::remove_server_prompt()))
                .child(div().truncate().child(self.name.read(cx).value()))
                .child(
                    row()
                        .justify_end()
                        .child(
                            Button::new("cancel-removal")
                                .label(tr::cancel())
                                .disabled(list.busy)
                                .on_click(cx.listener(|this, _, w, cx| this.cancel_edit(w, cx))),
                        )
                        .child(
                            Button::new("confirm-removal")
                                .danger()
                                .label(tr::remove_server())
                                .disabled(list.busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(id) = this.form.library.selected {
                                        this.queue_edit(ServerChange::Remove(id), cx);
                                    }
                                })),
                        ),
                );
        } else {
            panel = panel.child(
                row().children(
                    [
                        ("server-general", tr::server_general(), false),
                        ("server-options", tr::server_options(), true),
                    ]
                    .map(|(id, label, options)| {
                        Button::new(id)
                            .small()
                            .label(label)
                            .aria_selected(self.options_page == options)
                            .when(self.options_page == options, |b| b.primary())
                            .disabled(list.busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(editor) = this.form.library.editor.as_mut() {
                                    editor.options_page = options;
                                    editor.focus(w, cx);
                                    cx.notify();
                                }
                            }))
                    }),
                ),
            );
            panel = if self.options_page {
                panel.child(self.session_settings(list.busy, cx))
            } else {
                panel
                    .child(labeled(
                        cx,
                        tr::server_name(),
                        Input::new(&self.name)
                            .id("server-name")
                            .aria_label(tr::server_name())
                            .disabled(list.busy),
                    ))
                    .child(labeled(
                        cx,
                        tr::folder(),
                        Input::new(&self.folder)
                            .id("server-folder")
                            .aria_label(tr::folder())
                            .disabled(list.busy),
                    ))
                    .child(labeled(
                        cx,
                        tr::server_tags(),
                        Input::new(&self.tags)
                            .id("server-tags")
                            .aria_label(tr::server_tags())
                            .disabled(list.busy),
                    ))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                Button::new("server-favorite")
                                    .small()
                                    .label(tr::server_favorite())
                                    .icon(if self.favorite {
                                        IconName::StarFill
                                    } else {
                                        IconName::Star
                                    })
                                    .aria_selected(self.favorite)
                                    .disabled(list.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(editor) = this.form.library.editor.as_mut() {
                                            editor.favorite = !editor.favorite;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(self.swatches(list.busy, cx)),
                    )
            };
            if let Some(remember) = self.remember_secret {
                panel = panel.child(
                    Button::new("remember-server-secret")
                        .small()
                        .ghost()
                        .icon(if remember {
                            IconName::CircleCheck
                        } else {
                            IconName::Square
                        })
                        .aria_selected(remember)
                        .label(if self.profile.key.is_some() {
                            tr::remember_key_copy()
                        } else {
                            tr::remember_secret()
                        })
                        .tooltip(if self.profile.key.is_some() {
                            tr::copy_destination()
                        } else {
                            tr::password_destination()
                        })
                        .disabled(list.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = this.form.library.editor.as_mut()
                                && let Some(remember) = &mut editor.remember_secret
                            {
                                *remember = !*remember;
                                cx.notify();
                            }
                        })),
                );
            }
            panel = panel
                .child(
                    row()
                        .when(saved, |buttons| {
                            buttons.child(
                                Button::new("remove-server")
                                    .small()
                                    .ghost()
                                    .label(tr::remove_server())
                                    .disabled(list.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(editor) = this.form.library.editor.as_mut() {
                                            editor.confirm = true;
                                            cx.notify();
                                        }
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when(saved, |buttons| {
                            buttons.child(
                                icon("copy-server", IconName::Copy, tr::duplicate_server())
                                    .disabled(list.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_server(true, false, cx)
                                    })),
                            )
                        })
                        .child(
                            Button::new("commit-server")
                                .small()
                                .label(if list.busy { tr::saving() } else { tr::save() })
                                .disabled(list.busy)
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.save_server(false, false, cx)
                                    }),
                                ),
                        ),
                )
                .child(
                    Button::new("save-and-connect")
                        .primary()
                        .label(tr::save_and_connect())
                        .disabled(list.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.save_server(false, true, cx))),
                );
        }
        panel.when_some(error, |panel, error| {
            panel.child(muted(cx).text_color(rgb(colors(cx).error)).child(error))
        })
    }

    fn focus(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        let input = if self.options_page {
            &self.keepalive
        } else {
            &self.name
        };
        input.update(cx, |input, cx| input.focus(w, cx));
    }

    fn session_settings(&self, busy: bool, cx: &Context<Workspace>) -> Div {
        column()
            .gap_3()
            .child(
                row()
                    .child(
                        column()
                            .flex_1()
                            .child(tr::server_keepalive())
                            .child(muted(cx).child(tr::server_keepalive_hint())),
                    )
                    .child(
                        Input::new(&self.keepalive)
                            .id("server-keepalive")
                            .aria_label(tr::server_keepalive())
                            .disabled(busy)
                            .w(px(90.)),
                    ),
            )
            .child(
                column()
                    .gap_1()
                    .child(
                        row()
                            .child(div().min_w_0().flex_1().child(tr::tmux_session()))
                            .child(
                                Input::new(&self.tmux)
                                    .id("server-tmux")
                                    .aria_label(tr::tmux_session())
                                    .disabled(busy)
                                    .cleanable(true)
                                    .w(px(156.)),
                            )
                            .child(
                                Button::new("browse-tmux")
                                    .small()
                                    .label(tr::tmux_list())
                                    .disabled(busy)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.browse_tmux(w, cx)),
                                    ),
                            ),
                    )
                    .child(muted(cx).child(tr::tmux_hint())),
            )
            .child(
                row().children(
                    [
                        ("server-font-default", tr::server_use_default(), false),
                        ("server-font-custom", tr::server_use_font(), true),
                    ]
                    .map(|(id, label, custom)| {
                        Button::new(id)
                            .small()
                            .label(label)
                            .disabled(busy)
                            .aria_selected(self.custom_font == custom)
                            .when(self.custom_font == custom, |b| b.primary())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(editor) = this.form.library.editor.as_mut() {
                                    editor.custom_font = custom;
                                    if custom {
                                        editor.font.get_or_insert_with(|| {
                                            appearance::FontControls::for_server(
                                                appearance::typography(cx).clone(),
                                                w,
                                                cx,
                                            )
                                        });
                                    }
                                    cx.notify();
                                }
                            }))
                    }),
                ),
            )
            .when_some(
                self.font.as_ref().filter(|_| self.custom_font),
                |panel, font| panel.child(font.render(busy, cx)),
            )
    }

    fn swatches(&self, busy: bool, cx: &Context<Workspace>) -> Div {
        let labels = [
            (None, tr::no_color()),
            (Some(0xebbd82), tr::amber()),
            (Some(0x74c59a), tr::green()),
            (Some(0x72aee6), tr::blue()),
            (Some(0xc29dea), tr::purple()),
            (Some(0xe88e92), tr::red()),
        ];
        row()
            .gap_1()
            .children(labels.into_iter().enumerate().map(|(i, (color, label))| {
                let selected = self.color == color;
                let name = match (color, selected) {
                    (None, _) => IconName::Dash,
                    (_, true) => IconName::CircleCheck,
                    _ => IconName::Square,
                };
                Button::new(("server-color", i))
                    .small()
                    .ghost()
                    .aria_selected(selected)
                    .accessibility_label(format!("{}, {label}", tr::server_color()))
                    .tooltip(label)
                    .disabled(busy)
                    .icon(Icon::new(name).text_color(rgb(color.unwrap_or(colors(cx).muted))))
                    .when(selected, |b| b.bg(rgb(colors(cx).selection)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(editor) = this.form.library.editor.as_mut() {
                            editor.color = color;
                            cx.notify();
                        }
                    }))
            }))
    }
}

impl Workspace {
    pub(in crate::workspace) fn server_font(&mut self) -> Option<&mut appearance::FontControls> {
        let list = &mut self.form.library;
        let editor = list
            .editor
            .as_mut()
            .filter(|e| !list.busy && e.custom_font)?;
        editor.font.as_mut()
    }

    pub(in crate::workspace::connect) fn edit_server(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.library.busy {
            return;
        }
        let profile = match self.form.profile(cx) {
            Ok(p) => p,
            Err(error) => {
                self.form.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let list = &mut self.form.library;
        let saved = self
            .profiles
            .saved
            .iter()
            .find(|s| Some(s.id) == list.selected)
            .map(|s| &s.server);
        let name = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value(saved.map_or_else(|| profile.label(), |s| s.name.clone()))
        });
        let folder = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(tr::server_folder_hint())
                .default_value(
                    saved.map_or_else(|| list.index.folder.clone(), |s| s.folder.clone()),
                )
        });
        let tags = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(tr::server_tags_hint())
                .default_value(saved.map(|s| s.tags.join(", ")).unwrap_or_default())
        });
        name.update(cx, |input, cx| input.focus(w, cx));
        let options = saved.map(|s| s.options.clone()).unwrap_or_default();
        let keepalive =
            cx.new(|cx| InputState::new(w, cx).default_value(options.keepalive.to_string()));
        let remember_secret = (self.profiles.can_store_passwords()
            && !self.form.file_only
            && self.form.via.path.is_empty()
            && (profile.key.is_some() || !self.form.secret.read(cx).value().is_empty())
            && !matches!(
                profile.key,
                Some(LoginKey::Agent { .. } | LoginKey::Interactive { .. })
            )
            && list
                .selected
                .and_then(|id| self.profiles.password_reference(id))
                .is_none())
        .then_some(profile.key.is_none());
        list.editor = Some(Editor {
            connect_after_save: false,
            remember_secret,
            via: self.form.via.path.clone(),
            options_page: false,
            keepalive,
            picker: None,
            tmux: cx.new(|cx| {
                InputState::new(w, cx).default_value(
                    options
                        .tmux
                        .map(|t| t.name().to_owned())
                        .unwrap_or_default(),
                )
            }),
            custom_font: options.typography.is_some(),
            font: options
                .typography
                .map(|draft| appearance::FontControls::for_server(draft, w, cx)),
            profile,
            name,
            folder,
            tags,
            favorite: saved.is_some_and(|s| s.favorite),
            color: saved.and_then(|s| s.color),
            confirm: false,
        });
        self.form.error = None;
        cx.notify();
    }

    fn cancel_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let list = &mut self.form.library;
        if list.busy {
            return;
        }
        self.form.error = None;
        if let Some(editor) = list.editor.as_mut()
            && editor.picker.take().is_some()
        {
            editor.tmux.update(cx, |field, cx| field.focus(w, cx));
        } else if let Some(editor) = list.editor.as_mut()
            && editor.confirm
        {
            editor.confirm = false;
            editor.focus(w, cx);
        } else {
            list.editor = None;
            self.form.host.update(cx, |input, cx| input.focus(w, cx));
        }
        cx.notify();
    }

    fn save_server(&mut self, duplicate: bool, connect: bool, cx: &mut Context<Self>) {
        let list = &mut self.form.library;
        let Some(editor) = list.editor.as_mut() else {
            return;
        };
        let id = if duplicate { None } else { list.selected };
        match editor.server(cx) {
            Ok(server) => {
                editor.connect_after_save = connect;
                self.queue_edit(ServerChange::Save(id, server), cx);
            }
            Err(error) => {
                editor.options_page = true;
                self.form.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub(in crate::workspace::connect) fn queue_edit(
        &mut self,
        change: ServerChange,
        cx: &mut Context<Self>,
    ) {
        if self.form.library.busy {
            return;
        }
        if self.store.edit(change) {
            self.form.library.busy = true;
            self.form.error = None;
        } else {
            self.form.error = Some(tr::store_unavailable().into());
        }
        cx.notify();
    }

    pub(in crate::workspace) fn finish_server_edit(
        &mut self,
        result: anyhow::Result<(Profiles, Option<i64>)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = &mut self.form.library;
        list.busy = false;
        if let Some(super::transfer::Notice::Importing(count, passwords, folder)) = &list.notice {
            match result {
                Err(error) => list.notice = Some(super::transfer::Notice::Error(error.to_string())),
                Ok((profiles, _)) => {
                    list.index.folder = folder.clone();
                    list.notice = Some(super::transfer::Notice::Imported(*count, *passwords));
                    list.index.filter = Filter::Saved;
                    list.search
                        .update(cx, |input, cx| input.set_value("", w, cx));
                    self.show_profiles(profiles, cx);
                }
            }
            cx.notify();
            return;
        }
        match result {
            Err(error) => self.form.error = Some(tr::save_profile(error)),
            Ok((profiles, id)) => {
                let editor = list.editor.take();
                let editing = editor.is_some();
                if editing {
                    list.selected = id;
                    list.index.filter = Filter::Saved;
                    list.index.folder = profiles
                        .saved
                        .iter()
                        .find(|s| Some(s.id) == id)
                        .map(|s| s.server.folder.clone())
                        .unwrap_or_default();
                    self.form.error = None;
                }
                self.show_profiles(profiles, cx);
                if editing {
                    let list = &mut self.form.library;
                    list.search.update(cx, |input, cx| {
                        if !input.value().is_empty() {
                            input.set_value("", w, cx);
                        }
                    });
                    list.filter(&self.profiles, cx, false);
                    if let Some(pos) = list
                        .index
                        .rows
                        .iter()
                        .position(|row| matches!(row, Item::Saved(_, key) if Some(*key) == id))
                    {
                        list.cursor = pos;
                        list.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
                    }
                    if self.active.is_none() && !self.equipment.visible && self.editor.is_none() {
                        if let Some(editor) = editor.filter(|e| e.connect_after_save)
                            && let Some(id) = id
                            && self.form.profile(cx).ok().as_ref() == Some(&editor.profile)
                            && self.server_for(&editor.profile).is_some_and(|s| s.id == id)
                        {
                            if editor.remember_secret == Some(true) {
                                self.login(LoginAction::Save(id), w, cx);
                            } else {
                                self.connect(w, cx);
                            }
                            return;
                        }
                        self.form.host.update(cx, |state, cx| state.focus(w, cx));
                    }
                }
            }
        }
        cx.notify();
    }
}

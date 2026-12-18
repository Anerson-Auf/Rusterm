use super::*;
#[cfg(test)]
mod tests;
use gpui_kit::base::TestSupportExt as _;
use rusterm_session::SavedServer;

pub(super) struct Library {
    pub id: Option<String>,
    pub name: Entity<InputState>,
    pub group: Entity<InputState>,
    pub filter: Entity<InputState>,
    pub favorite: bool,
    recent: bool,
    saving: bool,
}

impl Library {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let filter = field(w, cx, tr::filter_servers());
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            id: None,
            name: field(w, cx, tr::server_name()),
            group: field(w, cx, tr::server_group()),
            filter,
            favorite: false,
            recent: false,
            saving: false,
        }
    }

    pub fn edit(
        &mut self,
        server: Option<&SavedServer>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.id = server.map(|s| s.id.clone());
        self.favorite = server.is_some_and(|s| s.favorite);
        for (field, value) in [
            (&self.name, server.map(|s| s.name.clone())),
            (&self.group, server.map(|s| s.group.clone())),
        ] {
            field.update(cx, |field, cx| {
                field.set_value(value.unwrap_or_default(), w, cx)
            });
        }
    }

    pub fn editor(&self, cx: &Context<Workspace>) -> Div {
        row()
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.name)
                        .id("server-name")
                        .aria_label(tr::server_name()),
                ),
            )
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.group)
                        .id("server-group")
                        .aria_label(tr::server_group()),
                ),
            )
            .child(
                icon(
                    "favorite-server",
                    if self.favorite {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    },
                    tr::favorite_server(),
                )
                .aria_selected(self.favorite)
                .when(self.favorite, |b| {
                    b.text_color(rgb(colors(cx).palette.accent))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    let library = &mut this.form.library;
                    library.favorite = !library.favorite;
                    cx.notify();
                })),
            )
    }
}

impl Workspace {
    pub(in crate::workspace) fn load_server(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.profiles.servers.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.load_profile(&server.profile, w, cx);
        self.form.library.edit(Some(&server), w, cx);
    }

    fn new_server(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.load_profile(
            &Profile {
                host: String::new(),
                user: String::new(),
                port: 22,
                key: None,
            },
            w,
            cx,
        );
        self.default_agent(w, cx);
        self.form.host.update(cx, |input, cx| input.focus(w, cx));
    }

    fn save_server(&mut self, cx: &mut Context<Self>) {
        let form = &mut self.form;
        if form.library.saving || self.storage_error.is_some() {
            return;
        }
        let result = (|| -> anyhow::Result<SavedServer> {
            let profile = form.profile(cx)?;
            let name = form.library.name.read(cx).value().trim().to_owned();
            let server = SavedServer {
                id: form
                    .library
                    .id
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                name: if name.is_empty() {
                    profile.label()
                } else {
                    name
                },
                group: form.library.group.read(cx).value().trim().to_owned(),
                favorite: form.library.favorite,
                profile,
            };
            server.validate()?;
            Ok(server)
        })();
        match result {
            Ok(server) => {
                let id = server.id.clone();
                if self.store.save_server(server) {
                    form.error = None;
                    form.library.id = Some(id);
                    form.library.saving = true;
                } else {
                    form.error = Some(tr::store_unavailable().into());
                }
            }
            Err(error) => form.error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::workspace) fn server_written(
        &mut self,
        id: String,
        deleted: bool,
        error: Option<String>,
    ) {
        let lib = &mut self.form.library;
        lib.saving = false;
        if lib.id.as_ref() == Some(&id) {
            if error.is_none() {
                lib.recent = false;
                if deleted {
                    lib.id = None;
                }
            }
            self.form.error = error;
        } else if error.is_some() {
            self.form.error = error;
        }
    }

    fn remove_server(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.form.library.id.clone() else {
            return;
        };
        let answer = w.prompt(
            PromptLevel::Warning,
            tr::remove_server(),
            Some(tr::remove_server_detail()),
            &[tr::cancel(), tr::remove_server()],
            cx,
        );
        cx.spawn(async move |view, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = view.update(cx, |this, cx| {
                    if this.form.library.id.as_ref() != Some(&id) || this.form.library.saving {
                        return;
                    }
                    if this.store.remove_server(id) {
                        this.form.library.saving = true;
                    } else {
                        this.form.error = Some(tr::store_unavailable().into());
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn library_actions(&self, cx: &Context<Self>) -> Div {
        let lib = &self.form.library;
        row()
            .gap_1()
            .when(
                lib.id
                    .as_ref()
                    .is_some_and(|id| self.profiles.servers.iter().any(|s| s.id == *id)),
                |r| {
                    r.child(
                        icon("delete-server", IconName::Close, tr::remove_server())
                            .disabled(lib.saving)
                            .on_click(cx.listener(|this, _, w, cx| this.remove_server(w, cx))),
                    )
                },
            )
            .child(
                Button::new("save-server")
                    .small()
                    .label(if lib.saving { tr::saving() } else { tr::save() })
                    .tooltip(tr::save_server())
                    .disabled(lib.saving || self.storage_error.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.save_server(cx))),
            )
    }

    pub(super) fn server_list(&self, wide: bool, cx: &Context<Self>) -> Div {
        let lib = &self.form.library;
        let query = lib.filter.read(cx).value().trim().to_lowercase();
        let scheme = colors(cx);
        let recent = lib.recent;
        let matches = |p: &Profile| {
            query.is_empty()
                || p.label().to_lowercase().contains(&query)
                || p.port.to_string().contains(&query)
        };
        let indices: Vec<usize> = if recent {
            self.profiles
                .recent
                .iter()
                .enumerate()
                .filter(|(_, p)| matches(p))
                .map(|(i, _)| i)
                .collect()
        } else {
            self.profiles
                .servers
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    matches(&s.profile)
                        || s.name.to_lowercase().contains(&query)
                        || s.group.to_lowercase().contains(&query)
                })
                .map(|(i, _)| i)
                .collect()
        };
        let mut panel = column()
            .w(px(if wide { 300. } else { 440. }))
            .max_w_full()
            .gap_2()
            .pt_2()
            .child(
                row()
                    .gap_1()
                    .children([(false, tr::servers()), (true, tr::recent())].map(
                        |(mode, label)| {
                            Button::new(if mode { "show-recent" } else { "show-saved" })
                                .small()
                                .ghost()
                                .label(label)
                                .aria_selected(recent == mode)
                                .when(recent == mode, |b| b.bg(rgb(scheme.selection)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.form.library.recent = mode;
                                    cx.notify();
                                }))
                        },
                    ))
                    .child(div().flex_1())
                    .child(
                        icon("new-server", IconName::Plus, tr::new_server())
                            .on_click(cx.listener(|this, _, w, cx| this.new_server(w, cx))),
                    ),
            )
            .child(
                Input::new(&lib.filter)
                    .id("filter-servers")
                    .aria_label(tr::filter_servers())
                    .cleanable(true),
            );
        if indices.is_empty() {
            return panel.child(muted(cx).p_2().child(
                if !recent && self.profiles.servers.is_empty() {
                    tr::no_servers()
                } else {
                    tr::no_matches()
                },
            ));
        }
        let view = cx.entity();
        let height = indices.len().min(if wide { 7 } else { 4 }) as f32 * 52.;
        panel = panel.child(
            uniform_list(
                if recent { "recent" } else { "saved" },
                indices.len(),
                move |range, _, cx| {
                    view.update(cx, |v, cx| {
                        range
                            .filter_map(|index| {
                                let i = *indices.get(index)?;
                                v.server_row(i, recent, wide, cx)
                            })
                            .collect()
                    })
                },
            )
            .h(px(height)),
        );
        panel
    }

    fn server_row(
        &self,
        i: usize,
        recent: bool,
        wide: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let saved = if recent {
            None
        } else {
            Some(self.profiles.servers.get(i)?)
        };
        let p = match saved {
            Some(s) => &s.profile,
            None => self.profiles.recent.get(i)?,
        };
        let title = saved.map_or_else(|| p.label(), |s| s.name.clone());
        let method = match &p.key {
            Some(LoginKey::Agent { agent, .. }) => agent.label(),
            Some(LoginKey::File(_)) => tr::key(),
            None => tr::password(),
        };
        let detail = format!("{}:{} · {method}", p.label(), p.port);
        let chosen = saved.is_some_and(|s| Some(&s.id) == self.form.library.id.as_ref());
        let id = saved.map(|s| s.id.clone());
        let profile = p.clone();
        let favorite = saved.is_some_and(|s| s.favorite);
        let group = saved.map(|s| s.group.clone()).filter(|g| !g.is_empty());
        Some(
            row()
                .id((if recent { "recent-host" } else { "saved-host" }, i))
                .role(Role::Button)
                .aria_label(format!("{title} {detail}"))
                .aria_selected(chosen)
                .focusable()
                .tab_stop(true)
                .focus_visible(|r| r.bg(rgb(colors(cx).selection)))
                .w(px(if wide { 300. } else { 440. }))
                .min_w_0()
                .overflow_hidden()
                .h(px(52.))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .when(chosen, |r| r.bg(rgb(colors(cx).selection)))
                .hover(|r| r.bg(rgb(colors(cx).hover)))
                .child(
                    Icon::new(if favorite {
                        IconName::StarFill
                    } else {
                        IconName::HardDrive
                    })
                    .small()
                    .text_color(rgb(colors(cx).palette.accent)),
                )
                .child(
                    column()
                        .flex_1()
                        .child(
                            row()
                                .child(div().min_w_0().flex_1().truncate().child(title))
                                .when_some(group, |r, g| {
                                    r.child(muted(cx).max_w(relative(0.45)).truncate().child(g))
                                }),
                        )
                        .child(muted(cx).truncate().child(detail)),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(id) = &id {
                        this.load_server(id, w, cx)
                    } else {
                        this.load_profile(&profile, w, cx)
                    }
                }))
                .test_support(),
        )
    }
}

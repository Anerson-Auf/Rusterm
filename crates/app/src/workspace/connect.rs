mod agent;
mod jump;
mod library;
pub(super) use jump::Route as JumpRoute;
mod passwords;
mod requests;
pub(super) use requests::Pending;
mod sftp;
use passwords::LoginAction;
#[cfg(windows)]
mod vault;

use super::*;
use gpui_kit::component::input::InputEvent;
use rusterm_session::LoginKey;
use std::path::PathBuf;

fn wide_form(w: &Window) -> bool {
    w.viewport_size().width >= px(820. + navigation::RAIL)
}

pub(super) struct Form {
    library: library::Library,
    pub host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    key: Entity<InputState>,
    certificate: Entity<InputState>,
    secret: Entity<InputState>,
    agent: Option<agent::Picker>,
    interactive: bool,
    pub(super) via: JumpRoute,
    launch: Option<jump::Launch>,
    pub(super) file_only: bool,
    #[cfg(windows)]
    remember: bool,
    #[cfg(windows)]
    vault_busy: bool,
    #[cfg(windows)]
    vault_notice: bool,
    error: Option<String>,
}

impl Form {
    pub fn new(profiles: &Profiles, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let form = Self {
            library: library::Library::new(profiles, w, cx),
            host: field(w, cx, tr::host_hint()),
            port: cx.new(|cx| InputState::new(w, cx).default_value("22")),
            user: field(w, cx, tr::user_hint()),
            key: field(w, cx, tr::key_hint()),
            certificate: field(w, cx, tr::certificate_hint()),
            secret: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(tr::secret_hint())
            }),
            agent: None,
            interactive: false,
            via: JumpRoute::default(),
            launch: None,
            file_only: false,
            #[cfg(windows)]
            remember: false,
            #[cfg(windows)]
            vault_busy: false,
            #[cfg(windows)]
            vault_notice: false,
            error: None,
        };
        #[cfg(windows)]
        for field in [
            &form.host,
            &form.port,
            &form.user,
            &form.key,
            &form.certificate,
        ] {
            cx.subscribe(field, |v, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.form.remember = false;
                    v.form.vault_notice = false;
                    cx.notify();
                }
            })
            .detach();
        }
        for input in [
            &form.host,
            &form.port,
            &form.user,
            &form.secret,
            &form.key,
            &form.certificate,
        ] {
            cx.subscribe_in(input, w, |this, field, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::Change)
                    && (this.form.library.selected_id().is_some()
                        || *field == this.form.key
                        || *field == this.form.certificate)
                {
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter { .. })
                    && this.active.is_none()
                    && !this.equipment.visible
                    && this.form.library.showing_form(w)
                {
                    this.connect(w, cx);
                }
            })
            .detach();
        }
        form
    }

    pub(super) fn cancel_route(&mut self) {
        self.launch = None;
    }

    pub(super) fn refresh_language(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.library.refresh_language(w, cx);
        for (field, hint) in [
            (&self.host, tr::host_hint()),
            (&self.user, tr::user_hint()),
            (&self.key, tr::key_hint()),
            (&self.certificate, tr::certificate_hint()),
            (&self.secret, tr::secret_hint()),
        ] {
            field.update(cx, |input, cx| input.set_placeholder(hint, w, cx));
        }
        if self.error.is_some() {
            self.error = self.profile(cx).err().map(|error| error.to_string());
        }
    }

    fn profile(&self, cx: &App) -> anyhow::Result<Profile> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let key = if self.interactive {
            Some(LoginKey::Interactive {
                keyboard_interactive: true,
            })
        } else if let Some(picker) = &self.agent {
            Some(
                picker
                    .key(cx)
                    .ok_or_else(|| anyhow::anyhow!(tr::agent_choose()))?,
            )
        } else {
            let path = value(&self.key);
            let certificate = value(&self.certificate);
            if certificate.is_empty() {
                (!path.is_empty()).then(|| LoginKey::File(PathBuf::from(path)))
            } else {
                Some(LoginKey::Certificate {
                    key: path.into(),
                    certificate: certificate.into(),
                })
            }
        };
        let profile = Profile {
            host: value(&self.host),
            user: value(&self.user),
            port: value(&self.port)
                .parse()
                .map_err(|_| anyhow::anyhow!(tr::invalid_port()))?,
            key,
        };
        profile.validate()?;
        rusterm_session::Hop::validate(&self.via.path, &profile)?;
        Ok(profile)
    }
}

pub(super) fn pick_path(
    directory: bool,
    cx: &mut Context<Workspace>,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let path = cx.prompt_for_paths(PathPromptOptions {
        files: !directory,
        directories: directory,
        multiple: false,
        prompt: None,
    });
    async move { path.await.ok()?.ok()??.into_iter().next() }
}

fn labeled(cx: &App, label: &'static str, field: impl IntoElement) -> Div {
    column().gap_1().child(muted(cx).child(label)).child(field)
}

impl Workspace {
    fn connect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let action = self.saved_action(cx).unwrap_or(LoginAction::Manual);
        self.login(action, w, cx);
    }

    fn login(&mut self, action: LoginAction, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.form.vault_busy {
            return;
        }
        if self.shutting_down || self.storage_error.is_some() {
            return;
        }
        let profile = match self.form.profile(cx) {
            Ok(p) => p,
            Err(e) => {
                self.form.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        if self
            .form
            .launch
            .as_ref()
            .is_some_and(|launch| !launch.matches(&self.form, &profile))
        {
            self.form.error = Some(tr::jump_edited().into());
            cx.notify();
            return;
        }
        if self.store.replacing_key(Some(&profile)) {
            self.form.error = Some(tr::host_saving().into());
            cx.notify();
            return;
        }
        let gateway = if self.form.via.path.is_empty() {
            None
        } else {
            let Some(gateway) = self.form.via.choose(&self.tabs) else {
                cx.notify();
                return;
            };
            Some(gateway)
        };
        self.form.error = None;
        let (target, pending) = match self.login_target(action, profile, cx) {
            Ok(login) => login,
            Err(error) => {
                self.form.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.form.secret.update(cx, |field, cx| {
            field.set_masked(true, w, cx);
            field.set_value("", w, cx);
        });
        #[cfg(windows)]
        {
            self.form.remember = false;
            self.form.vault_notice = false;
        }
        let launch = self.form.launch.take();
        self.start_login(target, pending, gateway, w, cx);
        if let Some(launch) = launch {
            launch.wait_for_hop(self, w, cx);
        }
    }

    pub(super) fn load_profile(
        &mut self,
        profile: &Profile,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch(None, w, cx);
        self.form.library.deselect();
        self.form.via = JumpRoute::default();
        self.form.error = None;
        #[cfg(windows)]
        {
            self.form.remember = false;
            self.form.vault_notice = false;
        }
        self.form.agent = agent::Picker::restore(profile);
        self.form.interactive = matches!(profile.key, Some(LoginKey::Interactive { .. }));
        for (input, value) in [
            (&self.form.host, profile.host.clone()),
            (&self.form.port, profile.port.to_string()),
            (&self.form.user, profile.user.clone()),
            (
                &self.form.key,
                match &profile.key {
                    Some(LoginKey::File(path) | LoginKey::Certificate { key: path, .. }) => {
                        path.display().to_string()
                    }
                    _ => String::new(),
                },
            ),
            (
                &self.form.certificate,
                match &profile.key {
                    Some(LoginKey::Certificate { certificate, .. }) => {
                        certificate.display().to_string()
                    }
                    _ => String::new(),
                },
            ),
            (&self.form.secret, String::new()),
        ] {
            input.update(cx, |state, cx| state.set_value(value, w, cx));
        }
        self.form.secret.update(cx, |state, cx| {
            state.set_masked(true, w, cx);
            if self.form.agent.is_none() && !self.form.interactive {
                state.focus(w, cx);
            }
        });
    }

    fn choose_key(&mut self, certificate: bool, w: &mut Window, cx: &mut Context<Self>) {
        let path = pick_path(false, cx);
        cx.spawn_in(w, async move |view, cx| {
            if let Some(path) = path.await {
                let _ = view.update_in(cx, |this, w, cx| {
                    if this.form.interactive || this.form.agent.is_some() || this.active.is_some() {
                        return;
                    }
                    let input = if certificate {
                        &this.form.certificate
                    } else {
                        &this.form.key
                    };
                    input.update(cx, |field, cx| {
                        field.set_value(path.display().to_string(), w, cx)
                    });
                    this.form.secret.update(cx, |state, cx| state.focus(w, cx));
                });
            }
        })
        .detach();
    }

    fn identity_files(&self, cx: &Context<Self>) -> Div {
        let show_certificate = !self.form.key.read(cx).value().trim().is_empty()
            || !self.form.certificate.read(cx).value().is_empty();
        let picker = |input: &Entity<InputState>,
                      id: &'static str,
                      action: &'static str,
                      hint: &'static str,
                      certificate: bool| {
            row()
                .child(
                    div().min_w_0().flex_1().child(
                        Input::new(input)
                            .id(id)
                            .aria_label(if certificate { hint } else { tr::private_key() })
                            .cleanable(true),
                    ),
                )
                .child(icon(action, IconName::FolderOpen, hint).on_click(
                    cx.listener(move |this, _, w, cx| this.choose_key(certificate, w, cx)),
                ))
        };
        row()
            .gap_2()
            .child(
                labeled(
                    cx,
                    if show_certificate {
                        tr::private_key()
                    } else {
                        tr::optional_key()
                    },
                    picker(&self.form.key, "key", "pick-key", tr::choose_key(), false),
                )
                .min_w_0()
                .flex_1(),
            )
            .when(show_certificate, |r| {
                r.child(
                    labeled(
                        cx,
                        tr::certificate(),
                        picker(
                            &self.form.certificate,
                            "certificate",
                            "pick-certificate",
                            tr::certificate_hint(),
                            true,
                        ),
                    )
                    .min_w_0()
                    .flex_1(),
                )
            })
    }

    pub(super) fn connect_page(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let wide = wide_form(w);
        let form = column()
            .w(px(440.))
            .max_w_full()
            .flex_shrink_0()
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).border))
            .rounded_xl()
            .p_5()
            .gap_3()
            .child(
                row()
                    .when(self.form.launch.is_none(), |row| {
                        row.child(self.connection_modes(cx))
                    })
                    .child(div().flex_1())
                    .when(!wide, |bar| {
                        bar.child(
                            icon("show-servers", IconName::Search, tr::servers())
                                .on_click(cx.listener(|this, _, w, cx| this.focus_servers(w, cx))),
                        )
                    }),
            )
            .when(self.form.file_only, |d| {
                d.child(muted(cx).child(tr::sftp_no_shell()))
            })
            .map(|form| match rusterm_session::Proxy::configured() {
                Ok(None) => form,
                Ok(Some(proxy)) => form.child(muted(cx).truncate().child(format!(
                    "{}  {}",
                    tr::ssh_proxy(),
                    proxy.label()
                ))),
                Err(_) => form.child(
                    div()
                        .text_color(rgb(colors(cx).error))
                        .child(tr::proxy_failed()),
                ),
            })
            .children(self.jump_path(cx))
            .child(
                row()
                    .child(
                        labeled(
                            cx,
                            tr::server(),
                            Input::new(&self.form.host)
                                .id("host")
                                .aria_label(tr::server()),
                        )
                        .flex_1(),
                    )
                    .child(
                        labeled(
                            cx,
                            tr::port(),
                            Input::new(&self.form.port)
                                .id("port")
                                .aria_label(tr::port()),
                        )
                        .w(px(86.)),
                    ),
            )
            .child(labeled(
                cx,
                tr::user(),
                Input::new(&self.form.user)
                    .id("user")
                    .aria_label(tr::user()),
            ))
            .child(self.login_methods(cx))
            .map(|form| match &self.form.agent {
                Some(picker) => form.child(picker.render(cx)),
                None if self.form.interactive => {
                    form.child(muted(cx).child(tr::interactive_hint()))
                }
                None => form.child(self.identity_files(cx)).child(labeled(
                    cx,
                    tr::password_or_passphrase(),
                    Input::new(&self.form.secret)
                        .id("secret")
                        .aria_label(tr::password_or_passphrase())
                        .mask_toggle(),
                )),
            })
            .when_some(
                self.form
                    .profile(cx)
                    .ok()
                    .and_then(|p| self.server_for(&p))
                    .and_then(|s| s.server.options.tmux.as_ref())
                    .filter(|_| !self.form.file_only),
                |form, tmux| {
                    form.child(muted(cx).truncate().child(format!(
                        "{}    {}",
                        tr::tmux_session(),
                        tmux.name()
                    )))
                },
            )
            .map(|form| {
                #[cfg(windows)]
                if self.form.account_password_allowed(cx) {
                    return form
                        .child(self.vault_controls(cx))
                        .when(self.form.vault_notice, |form| {
                            form.child(muted(cx).child(tr::vault_forgotten()))
                        });
                }
                form.when_some(self.password_controls(cx), |form, controls| {
                    form.child(controls)
                })
            })
            .when_some(
                self.storage_error
                    .as_ref()
                    .map(tr::read_profiles)
                    .or(self.form.error.clone()),
                |form, e| form.child(muted(cx).text_color(rgb(colors(cx).error)).child(e)),
            )
            .child(
                row()
                    .justify_between()
                    .mt_1()
                    .child(
                        Button::new("save-server")
                            .small()
                            .label(self.server_label())
                            .disabled(self.storage_error.is_some())
                            .on_click(cx.listener(|this, _, w, cx| this.edit_server(w, cx))),
                    )
                    .child(
                        Button::new(if self.saved_action(cx).is_some() {
                            "use-password"
                        } else {
                            "connect"
                        })
                        .primary()
                        .label(tr::connect())
                        .icon(IconName::ArrowRight)
                        .disabled(
                            self.storage_error.is_some()
                                || (!self.form.via.path.is_empty()
                                    && self.form.via.choose(&self.tabs).is_none())
                                || self
                                    .form
                                    .agent
                                    .as_ref()
                                    .is_some_and(|picker| picker.fingerprint(cx).is_none()),
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.connect(w, cx))),
                    ),
            );
        self.connection_layout(wide, form, cx)
    }

    pub(super) fn verify_page(
        &self,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = tab.trust.as_ref().unwrap().0.clone();
        let id = tab.id;
        column()
            .track_focus(&self.focus)
            .flex_1()
            .items_center()
            .justify_center()
            .child(
                column()
                    .w(px(528.))
                    .p_5()
                    .gap_3()
                    .bg(rgb(colors(cx).palette.panel))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(colors(cx).border))
                    .child(div().text_size(px(18.)).child(tr::trust_host()))
                    .child(
                        div()
                            .truncate()
                            .child(tab.profile.as_ref().unwrap().endpoint()),
                    )
                    .child(muted(cx).child(tr::confirm_fingerprint()))
                    .child(
                        div()
                            .font_family("Consolas")
                            .text_size(px(14.))
                            .text_color(rgb(colors(cx).palette.accent))
                            .child(key),
                    )
                    .when_some(tab.error.clone(), |d, e| {
                        d.child(muted(cx).text_color(rgb(colors(cx).error)).child(e))
                    })
                    .child(
                        row()
                            .justify_end()
                            .child(Button::new("reject").label(tr::cancel()).on_click(
                                cx.listener(move |this, _, w, cx| this.cancel(id, w, cx)),
                            ))
                            .child(
                                Button::new("trust")
                                    .primary()
                                    .disabled(tab.saving)
                                    .label(if tab.saving {
                                        tr::saving()
                                    } else {
                                        tr::trust_connect()
                                    })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(tab) = this.tabs.iter_mut().find(|t| t.id == id)
                                        else {
                                            return;
                                        };
                                        if let Some((key, _)) = &tab.trust {
                                            this.store.save(tab, Some(key.clone()));
                                            this.focus.focus(w, cx);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

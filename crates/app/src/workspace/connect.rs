use super::*;
use gpui_kit::component::input::InputEvent;
use std::path::PathBuf;

pub(super) struct Form {
    pub host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    key: Entity<InputState>,
    secret: Entity<InputState>,
    error: Option<String>,
}

impl Form {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let form = Self {
            host: field(w, cx, "example.org или IP"),
            port: cx.new(|cx| InputState::new(w, cx).default_value("22")),
            user: field(w, cx, "Имя пользователя"),
            key: field(w, cx, "Путь к приватному ключу"),
            secret: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder("Не сохраняется")
            }),
            error: None,
        };
        for input in [&form.host, &form.port, &form.user, &form.secret, &form.key] {
            cx.subscribe_in(input, w, |this, _, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.active.is_none() {
                    this.connect(w, cx);
                }
            })
            .detach();
        }
        form
    }

    fn profile(&self, cx: &App) -> anyhow::Result<Profile> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let key = value(&self.key);
        let profile = Profile {
            host: value(&self.host),
            user: value(&self.user),
            port: value(&self.port)
                .parse()
                .map_err(|_| anyhow::anyhow!("Порт должен быть числом от 1 до 65535"))?,
            key: (!key.is_empty()).then(|| PathBuf::from(key)),
        };
        profile.validate()?;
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

fn labeled(label: &'static str, field: impl IntoElement) -> Div {
    column().gap_1().child(muted().child(label)).child(field)
}

impl Workspace {
    fn connect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.storage_error.is_some() {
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
        self.form.error = None;
        let secret = self.form.secret.read(cx).value().to_string();
        self.form.secret.update(cx, |field, cx| {
            field.set_masked(true, w, cx);
            field.set_value("", w, cx);
        });
        let pin = self.profiles.fingerprint(&profile);
        self.start(
            Target::Ssh {
                profile,
                secret,
                pin,
            },
            w,
            cx,
        );
    }

    pub(super) fn load_profile(
        &mut self,
        profile: &Profile,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch(None, w, cx);
        self.form.error = None;
        for (input, value) in [
            (&self.form.host, profile.host.clone()),
            (&self.form.port, profile.port.to_string()),
            (&self.form.user, profile.user.clone()),
            (
                &self.form.key,
                profile
                    .key
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            (&self.form.secret, String::new()),
        ] {
            input.update(cx, |state, cx| state.set_value(value, w, cx));
        }
        self.form.secret.update(cx, |state, cx| {
            state.set_masked(true, w, cx);
            state.focus(w, cx);
        });
    }

    fn choose_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let path = pick_path(false, cx);
        cx.spawn_in(w, async move |view, cx| {
            if let Some(path) = path.await {
                let _ = view.update_in(cx, |this, w, cx| {
                    this.form.key.update(cx, |field, cx| {
                        field.set_value(path.display().to_string(), w, cx)
                    });
                    this.form.secret.update(cx, |state, cx| state.focus(w, cx));
                });
            }
        })
        .detach();
    }

    pub(super) fn connect_page(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let wide = w.viewport_size().width >= px(820.);
        let form = column()
            .w(px(440.))
            .max_w_full()
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_xl()
            .p_5()
            .gap_3()
            .child(
                row()
                    .child(Icon::new(IconName::Globe).text_color(rgb(ACCENT)))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("SSH-подключение"),
                    ),
            )
            .child(
                row()
                    .child(
                        labeled(
                            "Сервер",
                            Input::new(&self.form.host).id("host").aria_label("Сервер"),
                        )
                        .flex_1(),
                    )
                    .child(
                        labeled(
                            "Порт",
                            Input::new(&self.form.port).id("port").aria_label("Порт"),
                        )
                        .w(px(86.)),
                    ),
            )
            .child(labeled(
                "Пользователь",
                Input::new(&self.form.user)
                    .id("user")
                    .aria_label("Пользователь"),
            ))
            .child(labeled(
                "Приватный ключ · необязательно",
                row()
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.form.key)
                                .id("key")
                                .aria_label("Приватный ключ")
                                .cleanable(true),
                        ),
                    )
                    .child(
                        icon("pick-key", IconName::FolderOpen, "Выбрать ключ")
                            .on_click(cx.listener(|this, _, w, cx| this.choose_key(w, cx))),
                    ),
            ))
            .child(labeled(
                "Пароль или фраза ключа",
                Input::new(&self.form.secret)
                    .id("secret")
                    .aria_label("Пароль или фраза ключа")
                    .mask_toggle(),
            ))
            .when_some(
                self.storage_error.clone().or(self.form.error.clone()),
                |form, e| form.child(muted().text_color(rgb(ERROR)).child(e)),
            )
            .child(
                row()
                    .justify_between()
                    .mt_1()
                    .child(muted().child("SSH  ·  SFTP"))
                    .child(
                        Button::new("connect")
                            .primary()
                            .label("Подключиться")
                            .icon(IconName::ArrowRight)
                            .disabled(self.storage_error.is_some())
                            .on_click(cx.listener(|this, _, w, cx| this.connect(w, cx))),
                    ),
            );
        let mut content = div()
            .flex()
            .gap_5()
            .p_5()
            .mx_auto()
            .my_auto()
            .when(!wide, |d| d.flex_col())
            .child(form);
        if !self.profiles.recent.is_empty() {
            let mut list = column()
                .gap_1()
                .id("recent")
                .overflow_y_scroll()
                .max_h(px(342.));
            for (i, p) in self.profiles.recent.iter().enumerate() {
                let profile = p.clone();
                list = list.child(
                    div()
                        .id(("recent-host", i))
                        .role(Role::Button)
                        .aria_label(p.label())
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.bg(rgb(0x29354a)))
                        .cursor_pointer()
                        .rounded_md()
                        .p_2()
                        .hover(|d| d.bg(rgb(0x243044)))
                        .child(
                            row()
                                .child(Icon::new(IconName::SquareTerminal).text_color(rgb(ACCENT)))
                                .child(
                                    column()
                                        .flex_1()
                                        .child(div().truncate().child(p.label()))
                                        .child(muted().truncate().child(format!(
                                            "{}  ·  {}",
                                            p.port,
                                            if p.key.is_some() {
                                                "Ключ"
                                            } else {
                                                "Пароль"
                                            }
                                        ))),
                                ),
                        )
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.load_profile(&profile, w, cx)),
                        ),
                );
            }
            content = content.child(
                column()
                    .w(px(if wide { 250. } else { 440. }))
                    .gap_2()
                    .pt_2()
                    .child(muted().child("НЕДАВНИЕ"))
                    .child(list),
            );
        }
        column()
            .id("connection")
            .flex_1()
            .overflow_y_scroll()
            .child(content.flex_shrink_0())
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
                    .bg(rgb(PANEL))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(div().text_size(px(18.)).child("Доверять новому серверу?"))
                    .child(
                        div()
                            .truncate()
                            .child(tab.profile.as_ref().unwrap().endpoint()),
                    )
                    .child(
                        muted()
                            .child("Сверь отпечаток ключа с администратором перед подключением."),
                    )
                    .child(
                        div()
                            .font_family("Consolas")
                            .text_size(px(14.))
                            .text_color(rgb(ACCENT))
                            .child(key),
                    )
                    .when_some(tab.error.clone(), |d, e| {
                        d.child(muted().text_color(rgb(ERROR)).child(e))
                    })
                    .child(
                        row()
                            .justify_end()
                            .child(Button::new("reject").label("Отмена").on_click(
                                cx.listener(move |this, _, w, cx| this.remove(id, w, cx)),
                            ))
                            .child(
                                Button::new("trust")
                                    .primary()
                                    .label("Доверять и подключиться")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(tab) = this.tabs.iter_mut().find(|t| t.id == id)
                                        else {
                                            return;
                                        };
                                        if let Some((key, answer)) = tab.trust.take() {
                                            match this
                                                .profiles
                                                .trust(tab.profile.as_ref().unwrap(), key.clone())
                                            {
                                                Ok(()) => {
                                                    tab.error = None;
                                                    let _ = answer.send(());
                                                    this.focus.focus(w, cx);
                                                }
                                                Err(e) => {
                                                    tab.error = Some(e.to_string());
                                                    tab.trust = Some((key, answer));
                                                }
                                            }
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

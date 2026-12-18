use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use rusterm_session::equipment::{self, Check, Device, Status};
use tokio_util::sync::CancellationToken;

enum Message {
    Label(fn() -> &'static str),
    ImportError(String),
}

impl Message {
    fn text(&self) -> SharedString {
        match self {
            Self::Label(label) => label().into(),
            Self::ImportError(error) => tr::import_error(error).into(),
        }
    }
}

pub(super) struct Equipment {
    pub visible: bool,
    user: Entity<InputState>,
    password: Entity<InputState>,
    commands: Entity<TextareaState>,
    pub(super) rows: Vec<(Device, Status)>,
    message: Message,
    importing: bool,
    confirming: bool,
    stop: Option<CancellationToken>,
}

impl Equipment {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            visible: false,
            user: field(w, cx, tr::ssh_user()),
            password: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(tr::check_password())
            }),
            commands: cx.new(|cx| {
                TextareaState::new(w, cx)
                    .auto_grow(2, 4)
                    .placeholder(tr::commands_hint())
            }),
            rows: Vec::new(),
            message: Message::Label(tr::import_hint),
            importing: false,
            confirming: false,
            stop: None,
        }
    }

    pub(super) fn refresh_language(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.user
            .update(cx, |field, cx| field.set_placeholder(tr::ssh_user(), w, cx));
        self.password.update(cx, |field, cx| {
            field.set_placeholder(tr::check_password(), w, cx)
        });
        self.commands.update(cx, |field, cx| {
            field.set_placeholder(tr::commands_hint(), w, cx)
        });
    }

    pub fn running(&self) -> bool {
        self.stop.is_some()
    }
    pub fn stop(&self) {
        if let Some(token) = &self.stop {
            token.cancel();
        }
    }
    fn busy(&self) -> bool {
        self.importing || self.confirming || self.running()
    }

    fn finish(&mut self, failed: bool) {
        let cancelled = self.stop.take().is_some_and(|s| s.is_cancelled());
        let mut blocked = false;
        for (_, state) in &mut self.rows {
            match *state {
                Status::Connecting => *state = Status::Pending,
                Status::Executing(i) => *state = Status::Uncertain(i),
                _ => {}
            }
            blocked |= matches!(
                state,
                Status::AuthFailed | Status::ChangedKey | Status::Uncertain(_)
            );
        }
        self.message = Message::Label(if failed {
            tr::checks_failed
        } else if cancelled {
            tr::checks_cancelled
        } else if blocked {
            tr::checks_blocked
        } else if self.rows.iter().any(|r| r.1 == Status::Untrusted) {
            tr::untrusted_devices
        } else {
            tr::all_checked
        });
    }
}

impl Workspace {
    fn import_devices(&mut self, cx: &mut Context<Self>) {
        if self.equipment.busy() {
            return;
        }
        self.equipment.importing = true;
        cx.notify();
        let selection = connect::pick_path(false, cx);
        let runtime = self.runtime.clone();
        cx.spawn(async move |view, cx| {
            let result = if let Some(path) = selection.await {
                Some(
                    runtime
                        .spawn_blocking(move || equipment::import(&path))
                        .await
                        .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::read_error()))),
                )
            } else {
                None
            };
            let _ = view.update(cx, |this, cx| {
                let e = &mut this.equipment;
                e.importing = false;
                match result {
                    Some(Ok(list)) => {
                        e.rows = list.into_iter().map(|d| (d, Status::Pending)).collect();
                        e.message = Message::Label(tr::verify_device);
                    }
                    Some(Err(error)) => e.message = Message::ImportError(error.to_string()),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_checks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let e = &mut self.equipment;
        if e.busy() || self.shutting_down {
            return;
        }
        let user = e.user.read(cx).value().trim().to_owned();
        let commands: Vec<_> = e
            .commands
            .read(cx)
            .value()
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if user.is_empty() || commands.is_empty() || e.password.read(cx).value().is_empty() {
            e.message = Message::Label(tr::missing_credentials);
            cx.notify();
            return;
        }
        let mut jobs = Vec::new();
        for (i, (device, status)) in e.rows.iter_mut().enumerate() {
            if !status.eligible() {
                continue;
            }
            if let Some(job) = Check::new(i, device.profile(&user), &self.profiles) {
                *status = Status::Pending;
                jobs.push(job);
            } else {
                *status = Status::Untrusted;
            }
        }
        cx.notify();
        if jobs.is_empty() {
            e.message = Message::Label(tr::no_eligible_devices);
            return;
        }
        let detail = tr::run_summary(jobs.len(), e.rows.len(), &user, commands.len());
        let answer = w.prompt(
            PromptLevel::Warning,
            tr::confirm_commands(),
            Some(&detail),
            &[tr::cancel(), tr::run()],
            cx,
        );
        e.confirming = true;
        cx.spawn_in(w, async move |view, cx| {
            let accepted = matches!(answer.await, Ok(1));
            let _ = view.update_in(cx, |this, w, cx| {
                let e = &mut this.equipment;
                e.confirming = false;
                cx.notify();
                if !accepted || this.shutting_down {
                    return;
                }
                let password = e.password.read(cx).value().to_string();
                e.password.update(cx, |p, cx| p.set_value("", w, cx));
                let stop = CancellationToken::new();
                e.stop = Some(stop.clone());
                e.message = Message::Label(tr::check_schedule);
                let (updates, mut recv) = tokio::sync::mpsc::channel(16);
                let task = this
                    .runtime
                    .spawn(equipment::run(jobs, password, commands, updates, stop));
                cx.spawn(async move |view, cx| {
                    while let Some((i, state)) = recv.recv().await {
                        if view
                            .update(cx, |this, cx| {
                                this.equipment.rows[i].1 = state;
                                if this.equipment.visible {
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    let failed = task.await.is_err();
                    let _ = view.update(cx, |this, cx| {
                        this.equipment.finish(failed);
                        cx.notify();
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    pub(super) fn equipment_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let e = &self.equipment;
        let done = e.rows.iter().filter(|r| r.1 == Status::Checked).count();
        let view = cx.entity();
        let list = uniform_list("devices", e.rows.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                let e = &this.equipment;
                let user = e.user.read(cx).value();
                range
                    .filter_map(|i| {
                        let (device, state) = e.rows.get(i)?;
                        let profile = device.profile(user.trim());
                        let color = match state {
                            Status::Checked => colors(cx).success,
                            Status::ChangedKey | Status::Uncertain(_) | Status::AuthFailed => {
                                colors(cx).error
                            }
                            Status::Offline | Status::Untrusted => colors(cx).palette.accent,
                            _ => colors(cx).muted,
                        };
                        Some(
                            row()
                                .w_full()
                                .min_w_0()
                                .h(px(32.))
                                .px_2()
                                .rounded_md()
                                .when(i % 2 == 0, |r| r.bg(rgb(colors(cx).palette.panel)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(device.ip.to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(device.name.clone()),
                                )
                                .child(muted(cx).text_color(rgb(color)).child(state.label()))
                                .child(
                                    Button::new(("device-ssh", i))
                                        .ghost()
                                        .xsmall()
                                        .label("SSH")
                                        .disabled(e.busy())
                                        .tooltip(tr::verify_profile())
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.load_profile(&profile, w, cx)
                                        })),
                                ),
                        )
                    })
                    .collect()
            })
        })
        .flex_1()
        .min_w_0()
        .w_full()
        .min_h_0();
        column()
            .track_focus(&self.focus)
            .flex_1()
            .p_3()
            .gap_2()
            .child(
                row()
                    .child(
                        Button::new("import")
                            .small()
                            .label(if e.importing {
                                tr::reading()
                            } else {
                                tr::import_list()
                            })
                            .disabled(e.busy())
                            .on_click(cx.listener(|this, _, _, cx| this.import_devices(cx))),
                    )
                    .child(
                        muted(cx)
                            .flex_1()
                            .truncate()
                            .child(tr::device_progress(done, e.rows.len())),
                    )
                    .when_else(
                        e.running(),
                        |r| {
                            r.child(
                                Button::new("stop-checks")
                                    .small()
                                    .label(tr::stop())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.equipment.stop();
                                        cx.notify();
                                    })),
                            )
                        },
                        |r| {
                            r.child(
                                Button::new("run-checks")
                                    .primary()
                                    .small()
                                    .label(tr::check())
                                    .disabled(e.busy() || !e.rows.iter().any(|r| r.1.eligible()))
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.confirm_checks(w, cx)),
                                    ),
                            )
                        },
                    ),
            )
            .child(
                row()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&e.user)
                                .id("equipment-user")
                                .aria_label(tr::ssh_user())
                                .disabled(e.busy()),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&e.password)
                                .id("equipment-password")
                                .aria_label(tr::ssh_password())
                                .disabled(e.busy()),
                        ),
                    ),
            )
            .child(
                Textarea::new(&e.commands)
                    .h(px(76.))
                    .accessibility_id("equipment-commands")
                    .aria_label(tr::ssh_commands())
                    .disabled(e.busy()),
            )
            .child(muted(cx).max_w_full().child(e.message.text()))
            .when(!e.rows.is_empty(), |r| r.child(list))
    }
}

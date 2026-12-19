use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use rusterm_session::equipment::{self, Check, Device, Status};
use tokio_util::sync::CancellationToken;

mod export;
mod results;
#[cfg(test)]
mod tests;

use export::Export;
use results::{Filter, Pass, ROW_HEIGHT, Results, Row};
use std::time::Instant;

enum Message {
    Label(fn() -> &'static str),
    ImportError(String),
}

impl Message {
    fn history_error(error: anyhow::Error) -> Self {
        use equipment::history::Conflict;
        Self::Label(match error.downcast_ref::<Conflict>() {
            Some(Conflict::Busy) => tr::device_history_busy,
            Some(Conflict::Stale) => tr::device_history_stale,
            None => tr::device_history_error,
        })
    }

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
    rows: Vec<Row>,
    revision: Option<String>,
    results: Results,
    pass: Pass,
    export: Export,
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
            revision: None,
            results: Results::default(),
            pass: Pass::default(),
            export: Export::default(),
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
    pub(super) fn background_progress(&self) -> Option<String> {
        (self.running() && !self.visible).then(|| {
            format!(
                "{}, {}",
                tr::equipment(),
                tr::device_progress(self.pass.checked, self.pass.total)
            )
        })
    }

    pub fn stop(&self) {
        if let Some(token) = &self.stop {
            token.cancel();
        }
    }
    pub(super) fn checking(&self) -> bool {
        self.confirming || self.running()
    }
    fn busy(&self) -> bool {
        self.importing || self.checking()
    }

    fn prepare_checks(&mut self, user: &str, profiles: &Profiles) -> Vec<Check> {
        let mut jobs = Vec::new();
        let mut untrusted = Vec::new();
        for &i in &self.results.indices {
            let row = &self.rows[i];
            if !row.status.eligible() {
                continue;
            }
            if let Some(job) = Check::new(i, row.device.profile(user), profiles) {
                jobs.push(job);
            } else {
                untrusted.push(i);
            }
        }
        for i in untrusted {
            self.record(i, Status::Untrusted);
        }
        self.refresh_filter();
        jobs
    }

    fn finish(&mut self, failed: bool) {
        let cancelled = self.stop.take().is_some_and(|s| s.is_cancelled());
        let pass = std::mem::take(&mut self.pass);
        for i in 0..self.rows.len() {
            match self.rows[i].status {
                Status::Connecting => self.record(i, Status::Pending),
                Status::Executing(n) => self.record(i, Status::Uncertain(n)),
                _ => {}
            }
        }
        self.refresh_filter();
        self.message = Message::Label(if failed {
            tr::checks_failed
        } else if cancelled {
            tr::checks_cancelled
        } else if pass.blocked {
            tr::checks_blocked
        } else if self.rows.iter().any(|r| r.status == Status::Untrusted) {
            tr::untrusted_devices
        } else if self.rows.iter().any(|r| r.status != Status::Checked) {
            tr::checks_partial
        } else {
            tr::all_checked
        });
    }
}

impl Workspace {
    fn last_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let e = &mut self.equipment;
        if e.busy() || e.export.saving() {
            return;
        }
        let Some(history) = self.store.history.clone() else {
            e.message = Message::Label(tr::device_history_error);
            cx.notify();
            return;
        };
        let prompt = (!e.rows.is_empty()
            || !e.password.read(cx).value().is_empty()
            || !e.commands.read(cx).value().is_empty()
            || !e.user.read(cx).value().is_empty())
        .then(|| {
            w.prompt(
                PromptLevel::Warning,
                tr::device_history_open(),
                None,
                &[tr::cancel(), tr::device_history()],
                cx,
            )
        });
        e.importing = true;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |view, cx| {
            let accepted = match prompt {
                Some(answer) => matches!(answer.await, Ok(1)),
                None => true,
            };
            let result = if accepted {
                Some(executor.spawn(async move { history.last() }).await)
            } else {
                None
            };
            let _ = view.update_in(cx, |v, w, cx| {
                let e = &mut v.equipment;
                e.importing = false;
                match result {
                    Some(Ok(Some(snapshot))) => {
                        e.rows = snapshot.rows;
                        e.revision = snapshot.revision;
                        e.results = Default::default();
                        e.export = Default::default();
                        e.refresh_filter();
                        e.user.update(cx, |p, cx| p.set_value("", w, cx));
                        e.password.update(cx, |p, cx| p.set_value("", w, cx));
                        e.commands.update(cx, |p, cx| p.set_value("", w, cx));
                        e.message = Message::Label(tr::device_history_loaded);
                    }
                    Some(Ok(None)) => e.message = Message::Label(tr::device_history_none),
                    Some(Err(error)) => e.message = Message::history_error(error),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_devices(&mut self, cx: &mut Context<Self>) {
        if self.equipment.busy() || self.equipment.export.saving() {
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
                        e.replace_devices(list.into_iter().map(|d| (d, Status::Pending)));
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
        if self.store.replacing_key(None) {
            e.message = Message::Label(tr::host_saving);
            cx.notify();
            return;
        }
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
        let jobs = e.prepare_checks(&user, &self.profiles);
        cx.notify();
        if jobs.is_empty() {
            e.message = Message::Label(tr::no_eligible_devices);
            return;
        }
        let Some(history) = self.store.history.clone() else {
            e.message = Message::Label(tr::device_history_error);
            return;
        };
        let detail = format!(
            "{}\n{}",
            tr::run_summary(jobs.len(), e.rows.len(), &user, commands.len()),
            tr::device_history_replace()
        );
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
                for job in &jobs {
                    e.record(job.index, Status::Pending);
                }
                e.pass = Pass::start(jobs.len());
                e.refresh_filter();
                let password = e.password.read(cx).value().to_string();
                e.password.update(cx, |p, cx| p.set_value("", w, cx));
                let stop = CancellationToken::new();
                e.stop = Some(stop.clone());
                e.message = Message::Label(tr::check_schedule);
                let (updates, mut recv) = tokio::sync::mpsc::channel(16);
                let snapshot = equipment::history::Snapshot {
                    rows: e.rows.clone(),
                    revision: e.revision.clone(),
                };
                let task = this.runtime.spawn(equipment::run_recorded(
                    jobs, password, commands, updates, stop, history, snapshot,
                ));
                cx.spawn(async move |view, cx| {
                    while let Some((i, state)) = recv.recv().await {
                        if view
                            .update(cx, |this, cx| {
                                this.device_update(i, state, cx);
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    let result = task.await;
                    let _ = view.update(cx, |this, cx| {
                        let e = &mut this.equipment;
                        e.finish(!matches!(result, Ok(Ok(_))));
                        match result {
                            Ok(Ok(revision)) => e.revision = Some(revision),
                            Ok(Err(error)) => e.message = Message::history_error(error),
                            Err(_) => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    fn device_update(&mut self, i: usize, state: Status, cx: &mut Context<Self>) {
        let e = &mut self.equipment;
        e.record(i, state);
        e.refresh_filter();
        e.pass.observe(state, Instant::now());
        if let Some(deadline) = e.pass.deadline {
            cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let keep = view.update(cx, |this, cx| {
                        if this.equipment.pass.deadline != Some(deadline) {
                            return false;
                        }
                        if this.equipment.visible {
                            cx.notify();
                        }
                        Instant::now() < deadline
                    });
                    if !matches!(keep, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        }
        if e.visible || state == Status::Checked {
            cx.notify();
        }
    }

    pub(super) fn equipment_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let e = &self.equipment;
        let done = e.results.checked;
        let notice = e
            .pass
            .next_round(Instant::now())
            .map(|(count, seconds)| tr::retry_seconds(count, seconds).into())
            .unwrap_or_else(|| e.message.text());
        let view = cx.entity();
        let list = uniform_list("devices", e.results.indices.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                let e = &this.equipment;
                let user = e.user.read(cx).value();
                range
                    .filter_map(|slot| {
                        let i = *e.results.indices.get(slot)?;
                        let Row {
                            device,
                            status: state,
                            ..
                        } = e.rows.get(i)?;
                        let profile = device.profile(user.trim());
                        let color = match state {
                            Status::Checked => colors(cx).success,
                            _ if state.blocks_run() => colors(cx).error,
                            Status::Offline | Status::Untrusted => colors(cx).palette.accent,
                            _ => colors(cx).muted,
                        };
                        Some(
                            row()
                                .w_full()
                                .min_w_0()
                                .h(px(ROW_HEIGHT))
                                .px_2()
                                .rounded_md()
                                .when(slot % 2 == 0, |r| r.bg(rgb(colors(cx).palette.panel)))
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
        .track_scroll(&e.results.scroll)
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
                    .flex_wrap()
                    .child(
                        Button::new("import")
                            .small()
                            .label(if e.importing {
                                tr::reading()
                            } else {
                                tr::import_list()
                            })
                            .disabled(e.busy() || e.export.saving())
                            .on_click(cx.listener(|this, _, _, cx| this.import_devices(cx))),
                    )
                    .child(
                        Button::new("last-check")
                            .small()
                            .label(tr::device_history())
                            .disabled(e.busy() || e.export.saving() || self.store.history.is_none())
                            .on_click(cx.listener(|this, _, w, cx| this.last_check(w, cx))),
                    )
                    .child(
                        Button::new("export-devices")
                            .small()
                            .label("XLSX")
                            .tooltip(tr::report_export())
                            .accessibility_label(tr::report_export())
                            .disabled(
                                e.results.indices.is_empty()
                                    || e.importing
                                    || e.confirming
                                    || e.export.saving(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.export_devices(cx))),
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
                                    .disabled(e.busy() || !e.results.eligible)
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
            .child(
                row()
                    .child(muted(cx).flex_1().min_w_0().truncate().child(notice))
                    .when_some(e.export.message(), |r, message| {
                        r.child(muted(cx).max_w_full().truncate().child(message))
                    }),
            )
            .when(!e.rows.is_empty(), |r| {
                r.child(row().gap_1().flex_wrap().children(Filter::choices().map(
                    |(filter, id, label)| {
                        let active = e.results.filter == filter;
                        Button::new(id)
                            .xsmall()
                            .label(label)
                            .aria_selected(active)
                            .when(active, |b| b.primary())
                            .disabled(e.confirming)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.equipment.filter(filter);
                                cx.notify();
                            }))
                    },
                )))
                .when_else(
                    !e.results.indices.is_empty(),
                    |d| d.child(list),
                    |d| d.child(muted(cx).child(tr::no_matching_devices())),
                )
            })
    }
}

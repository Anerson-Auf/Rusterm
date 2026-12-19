use super::*;
use std::collections::VecDeque;

mod overview;
pub(in crate::workspace) use overview::Overview;

#[derive(Default)]
pub(super) struct Activity {
    current: Option<Transfer>,
    serial: u64,
    log: VecDeque<(Transfer, Outcome)>,
    pub history: bool,
}

struct Transfer {
    serial: u64,
    name: String,
    route: String,
    upload: bool,
}

enum Outcome {
    Complete,
    Skipped,
    Stopped,
    Failed,
}

impl Activity {
    pub fn begin(&mut self, remote: &str, action: &FileAction) {
        let (name, route, upload) = match action {
            FileAction::Resume(item) => {
                let remote = &item.remote;
                let local = item.local.display();
                let route = if item.upload {
                    format!("{local}  →  {remote}")
                } else {
                    format!("{remote}  →  {local}")
                };
                let name = if item.upload {
                    remote.rsplit('/').next().unwrap_or_default().to_owned()
                } else {
                    item.local
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                };
                (name, route, item.upload)
            }
            FileAction::Relay(relay) => (
                relay.item.name.clone(),
                format!("{remote}  →  {} {}", relay.peer.label(), relay.directory),
                true,
            ),
            FileAction::Upload(source) => (
                source
                    .path()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format!(
                    "{}  →  {remote}",
                    source
                        .path()
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new(""))
                        .display()
                ),
                true,
            ),
            FileAction::CopyFolder(copy) => {
                let local = copy.local.display();
                let upload = copy.direction == Direction::Upload;
                let route = if upload {
                    format!("{local}  →  {remote}")
                } else {
                    format!("{remote}  →  {local}")
                };
                (copy.item.name.clone(), route, upload)
            }
            FileAction::Download(name, dest) => (
                name.clone(),
                format!("{remote}  →  {}", dest.display()),
                false,
            ),
            _ => return,
        };
        self.serial += 1;
        self.current = Some(Transfer {
            serial: self.serial,
            name,
            route,
            upload,
        });
        self.history = false;
    }

    pub fn skipped(&mut self) {
        self.finish(Outcome::Skipped);
    }

    pub fn saved_as(&mut self, name: &str) {
        if let Some(item) = &mut self.current {
            item.name = name.to_owned();
        }
    }

    pub fn end(&mut self, success: bool, cancelled: bool) {
        self.finish(if success {
            Outcome::Complete
        } else if cancelled {
            Outcome::Stopped
        } else {
            Outcome::Failed
        });
    }

    fn finish(&mut self, outcome: Outcome) {
        if let Some(item) = self.current.take() {
            self.log.push_front((item, outcome));
            self.log.truncate(100);
        }
    }
}

impl Browser {
    pub(in crate::workspace) fn has_transfers(&self) -> bool {
        self.transferring() || !self.activity.log.is_empty() || !self.recovery.rows.is_empty()
    }
}

impl Workspace {
    pub(in crate::workspace) fn show_transfers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.all_queues(w, cx) {
            return;
        }
        let available =
            |t: &&Tab| t.state.ready() && t.profile.is_some() && t.files.has_transfers();
        let Some(id) = self
            .current()
            .filter(available)
            .filter(|t| t.files.transferring())
            .or_else(|| {
                self.tabs
                    .iter()
                    .filter(available)
                    .find(|t| t.files.transferring())
            })
            .or_else(|| self.current().filter(available))
            .or_else(|| self.tabs.iter().rev().find(available))
            .map(|t| t.id)
        else {
            return;
        };
        self.show_queue(id, w, cx);
    }

    fn show_queue(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.switch(Some(id), w, cx);
        self.set_layout(Layout::Files, w, cx);
        self.file_layout.set_collapsed(false);
        if let Some(tab) = self.current_mut() {
            tab.files.activity.history = !tab.files.transferring();
            tab.files.recovery.visible =
                !tab.files.transferring() && !tab.files.recovery.rows.is_empty();
        }
        cx.notify();
    }

    pub(super) fn activity(
        &self,
        tab: &Tab,
        compact: bool,
        short: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let files = &tab.files;
        let activity = &files.activity;
        let scheme = colors(cx);
        let count = files.remaining() + usize::from(files.transferring());
        let recovery = files.recovery.visible && !files.recovery.rows.is_empty();
        let history = !recovery && (activity.history || !files.transferring());
        let collapsed = self.file_layout.collapsed();
        let mut panel = column()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(scheme.border))
            .bg(rgb(scheme.palette.background))
            .child(
                row()
                    .h(px(32.))
                    .gap_1()
                    .px_1()
                    .child(
                        Button::new("active-transfers")
                            .ghost()
                            .xsmall()
                            .aria_selected(!history && !recovery)
                            .label(format!("{}  {count}", tr::transfers()))
                            .disabled(count == 0)
                            .when(!history && !recovery, |b| b.bg(rgb(scheme.selection)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(tab) = this.current_mut() {
                                    tab.files.activity.history = false;
                                    tab.files.recovery.visible = false;
                                    this.file_layout.set_collapsed(false);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("transfer-history")
                            .ghost()
                            .xsmall()
                            .label(tr::history())
                            .aria_selected(history)
                            .when(history, |b| b.bg(rgb(scheme.selection)))
                            .disabled(activity.log.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(tab) = this.current_mut() {
                                    tab.files.activity.history = true;
                                    tab.files.recovery.visible = false;
                                    this.file_layout.set_collapsed(false);
                                    cx.notify();
                                }
                            })),
                    )
                    .when(!files.recovery.rows.is_empty(), |r| {
                        r.child(
                            Button::new("interrupted-transfers")
                                .xsmall()
                                .ghost()
                                .label(tr::interrupted_count(files.recovery.rows.len()))
                                .aria_selected(recovery)
                                .when(recovery, |b| b.bg(rgb(scheme.selection)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(tab) = this.current_mut() {
                                        tab.files.recovery.visible = true;
                                        this.file_layout.set_collapsed(false);
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .child(div().min_w_0().flex_1())
                    .when_some(files.pause.as_ref().filter(|_| {
                        matches!(files.progress,
                            Some(Progress::Running { done, total, .. } | Progress::Paused { done, total })
                                if done < total
                        ) && files.pending.as_ref().is_some_and(|token| !token.is_cancelled())
                    }), |d, pause| {
                        let pause = pause.clone();
                        let requested = pause.requested();
                        let (symbol, hint) = if requested {
                            (IconName::Play, tr::resume_transfer())
                        } else {
                            (IconName::Pause, tr::pause_transfer())
                        };
                        d.child(icon("pause-transfer", symbol, hint).on_click(
                            cx.listener(move |_, _, _, cx| {
                                pause.set(!requested);
                                cx.notify();
                            }),
                        ))
                    })
                    .when(files.transferring(), |r| {
                        r.child(icon("stop", IconName::Close, tr::stop_queue()).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(tab) = this.current() {
                                    tab.files.cancel();
                                    cx.notify();
                                }
                            }),
                        ))
                    })
                    .when(tab.shell_ready() && tab.profile.is_some(), |r| {
                        let id = tab.session.id;
                        r.child(
                            icon("separate-transfer", IconName::FolderOpen, tr::sftp_dedicated())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    if this.current().is_some_and(|t| t.session.id == id) {
                                        this.separate_sftp(w, cx);
                                    }
                                })),
                        )
                    })
                    .child(
                        icon(
                            "toggle-transfers",
                            if collapsed {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            },
                            tr::toggle_transfers(),
                        )
                        .aria_expanded(!collapsed)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.file_layout.set_collapsed(!collapsed);
                            cx.notify();
                        })),
                    ),
            );
        if collapsed {
            return panel;
        }
        if recovery {
            return panel.child(self.recovery_list(tab, short, cx));
        }
        if history {
            let height = activity.log.len().min(if short { 1 } else { 4 }) as f32 * 28.;
            let id = tab.session.id;
            let view = cx.entity();
            return panel.child(
                uniform_list(
                    ("transfer-log", tab.id),
                    activity.log.len(),
                    move |range, _, cx| {
                        let Some(tab) = view.read(cx).current().filter(|tab| tab.session.id == id)
                        else {
                            return Vec::new();
                        };
                        let scheme = colors(cx);
                        range
                            .filter_map(|index| {
                                let (item, outcome) = tab.files.activity.log.get(index)?;
                                let (label, color) = match outcome {
                                    Outcome::Complete => (tr::transfer_done(), scheme.success),
                                    Outcome::Skipped => (tr::transfer_skipped(), scheme.muted),
                                    Outcome::Stopped => (tr::transfer_cancelled(), scheme.muted),
                                    Outcome::Failed => (tr::transfer_error(), scheme.error),
                                };
                                Some(
                                    row()
                                        .id(SharedString::from(format!(
                                            "transfer-{}-{}",
                                            id.0, item.serial
                                        )))
                                        .test_support()
                                        .px_2()
                                        .flex_shrink_0()
                                        .h(px(28.))
                                        .text_size(px(12.))
                                        .child(
                                            Icon::new(if item.upload {
                                                IconName::ArrowUp
                                            } else {
                                                IconName::ArrowDown
                                            })
                                            .small(),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .child(item.name.clone()),
                                        )
                                        .child(
                                            muted(cx)
                                                .max_w(relative(0.52))
                                                .truncate()
                                                .text_color(rgb(color))
                                                .child(label),
                                        ),
                                )
                            })
                            .collect()
                    },
                )
                .h(px(height)),
            );
        }
        let Some(item) = &activity.current else {
            return panel;
        };
        let running = match files.progress {
            Some(Progress::Running { done, total, .. } | Progress::Paused { done, total }) => {
                Some((done, total))
            }
            _ => None,
        };
        let mut current = column()
            .px_2()
            .py_1()
            .gap_1()
            .child(
                row()
                    .text_size(px(12.))
                    .child(
                        Icon::new(if item.upload {
                            IconName::ArrowUp
                        } else {
                            IconName::ArrowDown
                        })
                        .small()
                        .text_color(rgb(scheme.palette.accent)),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(item.name.clone()))
                    .when(files.progress == Some(Progress::Waiting), |r| {
                        r.child(muted(cx).child(tr::waiting_for_slot()))
                    })
                    .when_some(running, |r, (n, total)| {
                        let percent =
                            (n as f64 / total.max(1) as f64 * 100.).clamp(0., 100.) as u32;
                        r.when(
                            !compact || matches!(files.progress, Some(Progress::Paused { .. })),
                            |r| {
                                let label =
                                    if matches!(files.progress, Some(Progress::Paused { .. })) {
                                        tr::paused_at(pretty(n), pretty(total))
                                    } else {
                                        format!("{} / {}", pretty(n), pretty(total))
                                    };
                                r.child(muted(cx).min_w_0().truncate().child(label))
                            },
                        )
                        .child(format!("{percent}%"))
                    }),
            )
            .when(!short, |c| {
                c.child(
                    row().child(
                        muted(cx)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(item.route.clone()),
                    ),
                )
            });
        if let Some(
            progress @ Progress::Running {
                done,
                total,
                bytes_per_second: Some(rate),
            },
        ) = files.progress
            && done < total
        {
            current = current.child(
                row()
                    .justify_between()
                    .child(muted(cx).child(tr::per_second(&pretty(rate))))
                    .when_some(progress.eta(), |r, eta| {
                        let s = eta.as_secs();
                        let time = format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                        r.child(muted(cx).child(tr::time_remaining(time)))
                    })
                    .id("transfer-speed")
                    .test_support(),
            );
        }
        if let Some((n, total)) = running {
            current = current.child(
                div()
                    .h(px(3.))
                    .w_full()
                    .rounded_full()
                    .bg(rgb(scheme.border))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative((n as f32 / total.max(1) as f32).min(1.)))
                            .bg(rgb(scheme.palette.accent)),
                    ),
            );
        }
        panel = panel.child(current);
        if !short && files.remaining() > 0 {
            let id = tab.session.id;
            let view = cx.entity();
            panel = panel.child(
                uniform_list(
                    ("waiting", tab.id),
                    files.remaining(),
                    move |range, _, cx| {
                        view.update(cx, |v, cx| {
                            let Some(t) = v.current().filter(|t| t.session.id == id) else {
                                return vec![];
                            };
                            range
                                .filter_map(|index| {
                                    let name = t.files.queue.waiting_name(index)?.to_owned();
                                    Some(
                                        row()
                                            .h(px(26.))
                                            .px_2()
                                            .text_size(px(12.))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .child(name.clone()),
                                            )
                                            .child(muted(cx).child(tr::filter_waiting()))
                                            .child(
                                                icon(
                                                    SharedString::from(format!(
                                                        "remove-queued-{}-{name}",
                                                        id.0
                                                    )),
                                                    IconName::Close,
                                                    tr::remove_queued(),
                                                )
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    let runtime = v.runtime.clone();
                                                    if let Some(t) = v
                                                        .current_mut()
                                                        .filter(|t| t.session.id == id)
                                                        && t.files.queue.remove_waiting(
                                                            &name, &t.files.path(), &runtime,
                                                        )
                                                    {
                                                        cx.notify();
                                                    }
                                                })),
                                            ),
                                    )
                                })
                                .collect()
                        })
                    },
                )
                .h(px(files.remaining().min(2) as f32 * 26.)),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::{Activity, FileAction, Outcome};

    #[test]
    fn history_records_skips_and_the_actual_saved_name() {
        let mut activity = Activity::default();
        let file = FileAction::Download("notes".into(), "out".into());
        activity.begin("/var", &file);
        activity.skipped();
        activity.end(true, false);
        assert!(matches!(activity.log[0].1, Outcome::Skipped));
        activity.begin("/var", &file);
        activity.saved_as("notes (1)");
        activity.end(true, false);
        assert_eq!(activity.log.len(), 2);
        assert_eq!(activity.log[0].0.name, "notes (1)");
        assert!(matches!(activity.log[0].1, Outcome::Complete));
        assert!(matches!(activity.log[1].1, Outcome::Skipped));
    }
}

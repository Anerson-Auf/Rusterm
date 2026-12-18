use super::*;
use std::collections::VecDeque;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Activity {
    current: Option<Transfer>,
    log: VecDeque<(Transfer, Outcome)>,
    pub collapsed: bool,
    pub history: bool,
}

struct Transfer {
    name: String,
    route: String,
    upload: bool,
    started: Instant,
}

enum Outcome {
    Complete,
    Stopped,
    Failed,
}

impl Activity {
    pub fn begin(&mut self, remote: &str, action: &FileAction) {
        let (name, route, upload) = match action {
            FileAction::Upload(source) => (
                source
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format!(
                    "{}  →  {remote}",
                    source
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new(""))
                        .display()
                ),
                true,
            ),
            FileAction::Download(name, dest) => (
                name.clone(),
                format!("{remote}  →  {}", dest.display()),
                false,
            ),
            _ => return,
        };
        self.current = Some(Transfer {
            name,
            route,
            upload,
            started: Instant::now(),
        });
        self.history = false;
    }

    pub fn end(&mut self, success: bool, cancelled: bool) {
        if let Some(item) = self.current.take() {
            let outcome = if success {
                Outcome::Complete
            } else if cancelled {
                Outcome::Stopped
            } else {
                Outcome::Failed
            };
            self.log.push_front((item, outcome));
            self.log.truncate(100);
        }
    }
}

impl Browser {
    pub(in crate::workspace) fn has_transfers(&self) -> bool {
        self.transferring() || !self.activity.log.is_empty()
    }
    pub(in crate::workspace) fn expand_transfers(&mut self) {
        self.activity.collapsed = false;
        self.activity.history = !self.transferring();
    }
}

impl Workspace {
    pub(in crate::workspace) fn show_transfers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let available =
            |t: &&Tab| t.state.ready() && t.profile.is_some() && t.files.has_transfers();
        let Some(id) = self
            .current()
            .filter(available)
            .or_else(|| {
                self.tabs
                    .iter()
                    .filter(available)
                    .find(|t| t.files.transferring())
            })
            .or_else(|| self.tabs.iter().rev().find(available))
            .map(|t| t.id)
        else {
            return;
        };
        self.switch(Some(id), w, cx);
        self.set_layout(Layout::Files, w, cx);
        if let Some(tab) = self.current_mut() {
            tab.files.expand_transfers();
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
        let history = activity.history || !files.transferring();
        let collapsed = activity.collapsed;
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
                            .aria_selected(!history)
                            .label(format!("{}  {count}", tr::transfers()))
                            .disabled(count == 0)
                            .when(!history, |b| b.bg(rgb(scheme.selection)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(tab) = this.current_mut() {
                                    tab.files.activity.history = false;
                                    tab.files.activity.collapsed = false;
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
                                    tab.files.activity.collapsed = false;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().min_w_0().flex_1())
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
                            if let Some(tab) = this.current_mut() {
                                tab.files.activity.collapsed = !collapsed;
                                cx.notify();
                            }
                        })),
                    ),
            );
        if collapsed {
            return panel;
        }
        if history {
            let height = activity.log.len().min(if short { 1 } else { 4 }) as f32 * 28.;
            return panel.child(
                column()
                    .id(("transfer-log", tab.id))
                    .h(px(height))
                    .overflow_y_scroll()
                    .children(activity.log.iter().map(|(item, outcome)| {
                        let (label, color) = match outcome {
                            Outcome::Complete => (tr::transfer_done(), scheme.success),
                            Outcome::Stopped => (tr::transfer_cancelled(), scheme.muted),
                            Outcome::Failed => (tr::transfer_error(), scheme.error),
                        };
                        row()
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
                            .child(div().min_w_0().flex_1().truncate().child(item.name.clone()))
                            .child(
                                muted(cx)
                                    .max_w(relative(0.52))
                                    .truncate()
                                    .text_color(rgb(color))
                                    .child(label),
                            )
                    })),
            );
        }
        let Some(item) = &activity.current else {
            return panel;
        };
        let rate = files.progress.and_then(|(bytes, _)| {
            let elapsed = item.started.elapsed().as_secs_f64();
            (elapsed >= 0.25).then(|| tr::per_second(&pretty((bytes as f64 / elapsed) as u64)))
        });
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
                    .when_some(files.progress, |r, (n, total)| {
                        let percent =
                            (n as f64 / total.max(1) as f64 * 100.).clamp(0., 100.) as u32;
                        r.when(!compact, |r| {
                            r.child(muted(cx).child(format!("{} / {}", pretty(n), pretty(total))))
                        })
                        .child(format!("{percent}%"))
                    }),
            )
            .when(!short, |c| {
                c.child(
                    row()
                        .child(
                            muted(cx)
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(item.route.clone()),
                        )
                        .when_some(rate, |r, rate| r.child(muted(cx).child(rate))),
                )
            });
        if let Some((n, total)) = files.progress {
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
                                    let name = t.files.queue.names.get(index)?.clone();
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
                                                    ("remove-queued", index),
                                                    IconName::Close,
                                                    tr::remove_queued(),
                                                )
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    if let Some(t) = v
                                                        .current_mut()
                                                        .filter(|t| t.session.id == id)
                                                        && let Some(i) = t
                                                            .files
                                                            .queue
                                                            .names
                                                            .iter()
                                                            .position(|s| s == &name)
                                                    {
                                                        t.files.queue.names.remove(i);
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

use super::*;

pub(in crate::workspace) use rusterm_session::layout::View as Layout;

#[derive(Clone)]
pub(in crate::workspace) struct Divider;

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workspace {
    pub(in crate::workspace) fn set_layout(
        &mut self,
        layout: Layout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current().map(|tab| tab.session.id) else {
            return;
        };
        self.apply_file_layout(id, layout, cx);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn apply_file_layout(
        &mut self,
        id: rusterm_session::SessionId,
        layout: Layout,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|t| t.session.id == id)
            .filter(|t| t.profile.is_some() && t.state.ready())
        else {
            return;
        };
        if tab.file_only && layout != Layout::Files {
            return;
        }
        tab.files.layout = layout;
        tab.files.draft = None;
        tab.files.drop_review = None;
        if tab.files.checking_drop.take().is_some() {
            tab.files.status = None;
        }
        tab.files.location = None;
        if layout != Layout::Terminal {
            if tab.files.list.is_none() {
                tab.request(".".into(), FileAction::List);
            }
            if tab.files.local.path.is_none() && !tab.files.local.loading {
                let id = tab.session.id;
                self.read_local(id, None, Navigation::Open, cx);
            }
        }
    }

    pub(in crate::workspace) fn file_modes(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let small = w.viewport_size().width < px(760.);
        row().gap_1().children(
            [
                (
                    "terminal-only",
                    Layout::Terminal,
                    tr::terminal(),
                    IconName::SquareTerminal,
                ),
                (
                    "together",
                    Layout::Together,
                    tr::together(),
                    IconName::PanelRight,
                ),
                ("files", Layout::Files, tr::files(), IconName::FolderOpen),
            ]
            .map(|(key, mode, label, glyph)| {
                let active = tab.files.layout == mode;
                Button::new(key)
                    .small()
                    .icon(glyph)
                    .accessibility_label(label)
                    .tooltip(label)
                    .when(!small, |b| b.label(label))
                    .when(active, |b| b.primary())
                    .when(!active, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, w, cx| this.set_layout(mode, w, cx)))
            }),
        )
    }

    pub(in crate::workspace) fn workspace_files(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = f32::from(w.viewport_size().width);
        let full = tab.files.layout == Layout::Files;
        let paired = full || width >= 832.;
        let space = if full {
            width
        } else if paired {
            (width * tab.files.split).clamp(526., width - 298.)
        } else {
            258.
        };
        let files = &tab.files;
        let mut group = column()
            .h_full()
            .min_w_0()
            .flex_1()
            .bg(rgb(colors(cx).palette.panel))
            .child(self.transfer_buttons(files, paired, cx))
            .when(files.choosing_conflict && !files.busy(), |d| {
                d.child(self.conflict_buttons(files, cx))
            });
        let mut panes = row().flex_1().items_stretch().min_h_0().gap_0();
        let width = if paired { space / 2. } else { space };
        if let Some(review) = &files.drop_review {
            panes = panes.child(self.drop_panel(tab, review, cx));
        } else if let Some(draft) = &files.draft {
            panes = panes.child(self.change_panel(files, draft, cx));
        } else {
            if paired {
                panes = panes.child(self.local_panel(tab, width, cx));
            }
            panes = panes.child(self.file_panel(tab, width, cx));
        }
        group = group.child(panes);
        if files.pending.is_some() {
            let name = files.queue.current.as_deref().unwrap_or(if files.transfer {
                tr::transfer()
            } else if !files.reading {
                tr::changing_item()
            } else if files.preview.as_ref().is_some_and(|p| p.cached) {
                tr::cached_folder()
            } else {
                tr::reading_folder()
            });
            let left = files.remaining();
            let label = if left > 0 {
                tr::queued(name, left)
            } else {
                name.to_string()
            };
            group = group.child(
                row()
                    .border_t_1()
                    .border_color(rgb(colors(cx).border))
                    .px_2()
                    .py_1()
                    .child(muted(cx).min_w_0().flex_1().truncate().child(label))
                    .when_some(files.progress, |d, progress| {
                        let label = match progress {
                            Progress::Waiting => tr::waiting_for_slot().to_owned(),
                            Progress::Paused { done, total } => {
                                tr::paused_at(pretty(done), pretty(total))
                            }
                            Progress::Running { done, total, .. } => {
                                format!("{} / {}", pretty(done), pretty(total))
                            }
                        };
                        d.child(muted(cx).min_w_0().truncate().child(label))
                    })
                    .when(files.reading, |d| {
                        d.child(
                            icon("stop-reading-folder", IconName::Close, tr::stop_folder())
                                .on_click(cx.listener(|this, _, _, _| {
                                    if let Some(tab) = this.current() {
                                        tab.files.cancel();
                                    }
                                })),
                        )
                    })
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
                    .when(files.transfer, |d| {
                        d.child(icon("stop", IconName::Close, tr::stop_queue()).on_click(
                            cx.listener(|this, _, _, _| {
                                if let Some(t) = this.current() {
                                    t.files.cancel();
                                }
                            }),
                        ))
                    }),
            );
            if let Some(
                progress @ (Progress::Running { done: n, total, .. }
                | Progress::Paused { done: n, total }),
            ) = files.progress
            {
                if let Progress::Running {
                    bytes_per_second: Some(rate),
                    ..
                } = progress
                    && n < total
                {
                    let speed = tr::transfer_rate(pretty(rate));
                    group = group.child(
                        row()
                            .px_2()
                            .pb_1()
                            .justify_between()
                            .child(muted(cx).child(speed))
                            .when_some(progress.eta(), |d, eta| {
                                let s = eta.as_secs();
                                let time = format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                                d.child(muted(cx).child(tr::time_remaining(time)))
                            })
                            .id("transfer-speed")
                            .test_support(),
                    );
                }
                group = group.child(
                    div()
                        .h(px(3.))
                        .w(relative((n as f32 / total.max(1) as f32).min(1.)))
                        .bg(rgb(colors(cx).palette.accent)),
                );
            }
        }
        group = group.when_some(files.status.as_ref().map(Notice::text), |d, status| {
            d.child(
                muted(cx)
                    .px_2()
                    .py_1()
                    .max_h(px(66.))
                    .overflow_hidden()
                    .child(status),
            )
        });
        row()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .h_full()
            .when(full, |d| d.flex_1().min_w_0().track_focus(&self.focus))
            .when(!full, |d| d.w(px(space)).flex_shrink_0())
            .when(paired && !full, |d| {
                d.child(
                    div()
                        .id("files-divider")
                        .h_full()
                        .w(px(6.))
                        .flex_shrink_0()
                        .bg(rgb(colors(cx).border))
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(|s| s.bg(rgb(colors(cx).palette.accent)))
                        .on_drag(Divider, |d, _, _, cx| cx.new(|_| d.clone()))
                        .test_support(),
                )
            })
            .child(group)
    }

    pub(in crate::workspace) fn resize_files(
        &mut self,
        e: &DragMoveEvent<Divider>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = f32::from(w.viewport_size().width);
        if width >= 832.
            && let Some(tab) = self
                .current_mut()
                .filter(|t| t.files.layout == Layout::Together)
        {
            tab.files.split =
                ((width - f32::from(e.event.position.x)).clamp(526., width - 298.)) / width;
            cx.notify();
        }
    }
}

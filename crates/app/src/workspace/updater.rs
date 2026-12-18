use super::*;
use updates::{ApplyUpdate, UpdateProgress};

#[derive(Default)]
pub(super) enum Update {
    #[default]
    Idle,
    Checking,
    Offer(String),
    Download(UpdateProgress),
    Ready(Option<ApplyUpdate>),
    Message(String),
}

impl Workspace {
    pub(super) fn start_updates(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if let Some((text, _)) = updates::windows::window_ready() {
            self.update = Update::Message(text);
            cx.notify();
            return;
        }
        if self.installed {
            self.check_update(false, cx);
        }
    }

    fn check_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        self.update = Update::Checking;
        cx.notify();
        let task = self.runtime.spawn(updates::check(manual));
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.update = match result {
                    Ok(Ok(Some(v))) => Update::Offer(v),
                    _ if !manual => Update::Idle,
                    Ok(Ok(None)) => Update::Message(tr::up_to_date().into()),
                    Ok(Err(e)) => Update::Message(e),
                    Err(e) => Update::Message(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn download(&mut self, version: String, cx: &mut Context<Self>) {
        let (progress, mut rx) = tokio::sync::watch::channel(UpdateProgress::Connecting);
        self.update = Update::Download(UpdateProgress::Connecting);
        cx.notify();
        let task = self.runtime.spawn(updates::prepare(version, progress));
        cx.spawn(async move |view, cx| {
            while rx.changed().await.is_ok() {
                let progress = *rx.borrow_and_update();
                if view
                    .update(cx, |this, cx| {
                        this.update = Update::Download(progress);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.update = match result {
                    Ok(Ok(apply)) => Update::Ready(Some(apply)),
                    Ok(Err(e)) => Update::Message(e),
                    Err(e) => Update::Message(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut footer = row()
            .flex_shrink_0()
            .h(px(28.))
            .px_3()
            .border_t_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).palette.panel))
            .text_size(px(12.))
            .text_color(rgb(colors(cx).muted))
            .child(format!("Rusterm  v{}", env!("CARGO_PKG_VERSION")));
        match &self.update {
            Update::Idle => {
                if let Some(tab) = self.current() {
                    let n = self.tabs.iter().filter(|t| t.state.ready()).count();
                    let grid = tab.screen.size();
                    footer = footer
                        .child(
                            Icon::new(if tab.state.ready() {
                                IconName::CircleCheck
                            } else {
                                IconName::CircleAlert
                            })
                            .small(),
                        )
                        .child(tr::online_count(n, self.tabs.len()))
                        .child(div().flex_1().min_w_0().truncate().child(tab.label()))
                        .child(format!("UTF-8   {} × {}", grid.cols, grid.rows));
                } else {
                    footer = footer.child(div().flex_1().min_w_0().truncate().child(format!(
                        "{}   {}",
                        Binding::New.hint(cx),
                        tr::new_server()
                    )));
                }
                if self.installed && self.windows.alone() {
                    footer = footer.child(
                        Button::new("updates")
                            .ghost()
                            .xsmall()
                            .label(tr::check_updates())
                            .on_click(cx.listener(|this, _, _, cx| this.check_update(true, cx))),
                    );
                }
            }
            Update::Checking => footer = footer.child(tr::checking_updates()),
            Update::Offer(v) => {
                let version = v.clone();
                let later = v.clone();
                footer = footer
                    .child(div().flex_1())
                    .child(
                        Button::new("later")
                            .ghost()
                            .xsmall()
                            .label(tr::tomorrow())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.runtime.spawn(updates::postpone(later.clone()));
                                this.update = Update::Idle;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("update")
                            .primary()
                            .xsmall()
                            .label(tr::download_version(v))
                            .disabled(!self.windows.alone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.windows.alone() {
                                    this.download(version.clone(), cx)
                                }
                            })),
                    );
            }
            Update::Download(progress) => {
                footer = footer.child(match progress {
                    UpdateProgress::Connecting => tr::contact_github().into(),
                    UpdateProgress::Verifying => tr::verifying_update().into(),
                    UpdateProgress::Downloading {
                        bytes,
                        total,
                        bytes_per_second,
                    } => tr::update_progress(
                        bytes / 1048576,
                        total.map_or_else(|| "…".into(), |n| (n / 1048576).to_string()),
                        bytes_per_second / 1024,
                    ),
                })
            }
            Update::Ready(_) => {
                footer =
                    footer
                        .child(div().flex_1().min_w_0().truncate().child(
                            if !self.windows.alone() {
                                tr::other_windows()
                            } else if self.has_sessions() {
                                tr::close_for_update()
                            } else {
                                tr::verified()
                            },
                        ))
                        .child(
                            Button::new("apply")
                                .primary()
                                .xsmall()
                                .label(tr::install_restart())
                                .disabled(!self.windows.alone() || self.has_sessions())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.windows.alone()
                                        && !this.has_sessions()
                                        && let Update::Ready(apply) = &mut this.update
                                        && let Some(apply) = apply.take()
                                    {
                                        match apply() {
                                            Ok(()) => cx.quit(),
                                            Err(e) => {
                                                this.update = Update::Message(e);
                                                cx.notify();
                                            }
                                        }
                                    }
                                })),
                        )
            }
            Update::Message(text) => {
                footer = footer
                    .child(div().flex_1().min_w_0().truncate().child(text.clone()))
                    .child(
                        icon("dismiss-updates", IconName::Close, tr::dismiss_message()).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.update = Update::Idle;
                                cx.notify();
                            }),
                        ),
                    )
            }
        }
        footer
    }
}

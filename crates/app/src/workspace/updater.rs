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
                    Ok(Ok(None)) => Update::Message("Установлена последняя версия".into()),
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
            .h(px(34.))
            .px_3()
            .border_t_1()
            .border_color(rgb(colors(cx).border))
            .bg(rgb(colors(cx).palette.panel))
            .text_size(px(12.))
            .text_color(rgb(colors(cx).muted))
            .child(format!("Rusterm  v{}", env!("CARGO_PKG_VERSION")));
        match &self.update {
            Update::Idle => {
                let hint = if self.active.is_some() {
                    "Ctrl+Shift+C / V   Копировать / Вставить"
                } else {
                    "Ctrl+Shift+T   Новое подключение"
                };
                footer = footer.child(div().flex_1().min_w_0().truncate().child(hint));
                if self.installed {
                    footer = footer.child(
                        Button::new("updates")
                            .ghost()
                            .xsmall()
                            .label("Проверить обновления")
                            .on_click(cx.listener(|this, _, _, cx| this.check_update(true, cx))),
                    );
                }
            }
            Update::Checking => footer = footer.child("Проверка обновлений…"),
            Update::Offer(v) => {
                let version = v.clone();
                let later = v.clone();
                footer = footer
                    .child(div().flex_1())
                    .child(
                        Button::new("later")
                            .ghost()
                            .xsmall()
                            .label("Завтра")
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
                            .label(format!("Скачать v{v}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download(version.clone(), cx)
                            })),
                    );
            }
            Update::Download(progress) => {
                footer = footer.child(match progress {
                    UpdateProgress::Connecting => "Подключение к GitHub…".into(),
                    UpdateProgress::Verifying => "Проверка подписи…".into(),
                    UpdateProgress::Downloading {
                        bytes,
                        total,
                        bytes_per_second,
                    } => format!(
                        "{} / {} МиБ, {} КиБ/с",
                        bytes / 1048576,
                        total.map_or_else(|| "…".into(), |n| (n / 1048576).to_string()),
                        bytes_per_second / 1024
                    ),
                })
            }
            Update::Ready(_) => {
                footer = footer
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(if self.has_sessions() {
                                "Закрой сеансы для обновления"
                            } else {
                                "Обновление проверено"
                            }),
                    )
                    .child(
                        Button::new("apply")
                            .primary()
                            .xsmall()
                            .label("Установить и перезапустить")
                            .disabled(self.has_sessions())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.has_sessions()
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
                        icon("dismiss-updates", IconName::Close, "Закрыть сообщение").on_click(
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

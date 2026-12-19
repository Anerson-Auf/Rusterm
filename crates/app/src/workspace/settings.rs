use super::*;
use rusterm_session::appearance::{Appearance, Cursor};
use rusterm_session::settings::{ACTIONS, Keys, Settings};
use tr::{Language, Preference};

mod library;
pub(super) use library::installed;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Active {
    pub keys: Keys,
    saving: bool,
}

impl Global for Active {}

pub(crate) fn load(profiles: &anyhow::Result<Profiles>) -> Settings {
    if let Ok(profiles) = profiles
        && let Some(Ok(settings)) = &profiles.settings
    {
        return settings.clone();
    }
    Settings {
        language: language::Picker::legacy(),
        appearance: Appearance::load().unwrap_or_else(|_| appearance::default_palette().into()),
        shortcuts: dirs::config_local_dir()
            .and_then(|root| shortcuts::legacy(&root.join("Rusterm/shortcuts.json")))
            .unwrap_or_default(),
    }
}

pub(crate) fn init(settings: Settings, cx: &mut App) {
    cx.set_global(Active {
        keys: settings.shortcuts,
        saving: false,
    });
    gpui_kit::component::set_locale(Language::current().code());
    appearance::apply(settings.appearance, cx);
}

fn update_windows(peers: &[windows::Peer], before: &Settings, next: Settings, cx: &mut App) {
    cx.global_mut::<Active>().keys = next.shortcuts;
    let language_changed = before.language != next.language;
    let colors_changed = before.appearance != next.appearance;
    if language_changed {
        let lang = next.language.resolve();
        lang.activate();
        gpui_kit::component::set_locale(lang.code());
    }
    if colors_changed {
        appearance::apply(next.appearance.clone(), cx);
    }
    for peer in peers {
        peer.update(cx, |this, w, cx| {
            if language_changed {
                this.refresh_text(next.language, w, cx);
            }
            if colors_changed {
                this.refresh_terminal_colors(next.appearance.palette);
            }
            cx.notify();
        });
    }
    cx.refresh_windows();
}

pub(super) struct Review {
    previous: Option<FocusHandle>,
    pub(super) dav: Option<library::dav::Form>,
    library: Option<library::Panel>,
    pending: Option<(Settings, Settings)>,
    busy: bool,
    message: Option<Result<&'static str, String>>,
}

impl Workspace {
    pub(super) fn active_settings(&self, cx: &App) -> Settings {
        Settings {
            language: self.language.selection,
            appearance: Appearance {
                palette: colors(cx).palette,
                typography: appearance::typography(cx).clone(),
            },
            shortcuts: shortcuts::current(cx),
        }
    }

    pub(super) fn write_settings(
        &mut self,
        next: Settings,
        w: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, anyhow::Result<()>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if cx.try_global::<Active>().is_some_and(|p| p.saving) {
            finish(self, Err(anyhow::anyhow!(tr::settings_busy())), w, cx);
            return;
        }
        let before = self.active_settings(cx);
        cx.set_global(Active {
            keys: before.shortcuts.clone(),
            saving: true,
        });
        let windows = self.windows.clone();
        let reply = self.store.settings(next.clone());
        cx.notify();
        cx.spawn(async move |_, cx| {
            let result = reply
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::store_unavailable())));
            cx.update(|cx| {
                let peers = windows.all();
                cx.global_mut::<Active>().saving = false;
                if result.is_ok() {
                    update_windows(&peers, &before, next, cx);
                }
                if let Some(origin) = peers.iter().find(|peer| peer.number == windows.number) {
                    origin.update(cx, |this, w, cx| finish(this, result, w, cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn open_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() {
            return;
        }
        self.language.open = false;
        self.settings = Some(Review {
            previous: w.focused(cx),
            dav: None,
            library: None,
            pending: None,
            busy: false,
            message: None,
        });
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn exit_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.settings.as_mut().filter(|review| !review.busy) else {
            return;
        };
        if review.dav.take().is_some()
            || review.library.take().is_some()
            || review.pending.take().is_some()
        {
            self.focus.focus(w, cx);
            review.message = None;
        } else if let Some(focus) = self.settings.take().and_then(|r| r.previous) {
            focus.focus(w, cx);
        }
        cx.notify();
    }

    fn import_settings(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.settings.as_mut().filter(|review| !review.busy) else {
            return;
        };
        review.busy = true;
        review.message = None;
        let selection = connect::pick_path(false, cx);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = if let Some(path) = selection.await {
                Some(
                    cx.background_executor()
                        .spawn(async move { Settings::import(&path) })
                        .await,
                )
            } else {
                None
            };
            let _ = view.update(cx, |this, cx| {
                let current = this.active_settings(cx);
                let Some(review) = this.settings.as_mut() else {
                    return;
                };
                review.busy = false;
                match result {
                    Some(Ok(next)) => review.pending = Some((current, next)),
                    Some(Err(e)) => review.message = Some(Err(e.to_string())),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_settings(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.settings.as_mut().filter(|review| !review.busy) else {
            return;
        };
        review.busy = true;
        review.message = None;
        let current = self.active_settings(cx);
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&dir, Some("rusterm-settings.json"));
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move { current.export(&path) })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err(anyhow::anyhow!(tr::store_unavailable()))),
            };
            let _ = view.update(cx, |this, cx| {
                let Some(review) = this.settings.as_mut() else {
                    return;
                };
                review.busy = false;
                review.message = result.map(|result| match result {
                    Ok(()) => Ok(tr::settings_exported()),
                    Err(e)
                        if e.downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) =>
                    {
                        Err(tr::server_file_exists().into())
                    }
                    Err(e) => Err(e.to_string()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let current = self.active_settings(cx);
        let Some(review) = self.settings.as_mut().filter(|review| !review.busy) else {
            return;
        };
        let Some((before, next)) = &review.pending else {
            return;
        };
        if *before != current {
            review.message = Some(Err(tr::settings_changed().into()));
            cx.notify();
            return;
        }
        review.busy = true;
        review.message = None;
        let next = next.clone();
        self.write_settings(next, w, cx, |this, result, _, cx| {
            if let Some(review) = this.settings.as_mut() {
                review.busy = false;
                review.message = Some(match result {
                    Ok(()) => {
                        review.pending = None;
                        Ok(tr::settings_applied())
                    }
                    Err(e) => Err(e.to_string()),
                });
                cx.notify();
            }
        });
    }

    pub(super) fn settings_page(&self, review: &Review, cx: &Context<Self>) -> Div {
        if let Some(form) = &review.dav {
            return form.render(review, cx);
        }
        if let Some(panel) = &review.library {
            return column()
                .flex_1()
                .child(panel.view(review, cx).track_focus(&self.focus));
        }
        let current = self.active_settings(cx);
        let mut sections =
            row()
                .items_start()
                .child(summary(tr::settings_current(), &current, None, cx));
        let mut actions = row().flex_shrink_0().child(div().flex_1()).child(
            Button::new("settings-close")
                .small()
                .label(if review.pending.is_some() {
                    tr::cancel()
                } else {
                    tr::close()
                })
                .disabled(review.busy)
                .on_click(cx.listener(|this, _, w, cx| this.exit_settings(w, cx))),
        );
        if let Some((_, next)) = &review.pending {
            sections = sections.child(summary(tr::settings_proposed(), next, Some(&current), cx));
            actions = actions.child(
                Button::new("apply-settings")
                    .small()
                    .primary()
                    .label(tr::settings_apply())
                    .disabled(review.busy)
                    .on_click(cx.listener(|this, _, w, cx| this.apply_settings(w, cx))),
            );
        } else {
            actions = actions
                .child(
                    Button::new("export-settings")
                        .small()
                        .label(tr::settings_export())
                        .disabled(review.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.export_settings(cx))),
                )
                .child(
                    Button::new("import-settings")
                        .small()
                        .primary()
                        .label(tr::settings_import())
                        .disabled(review.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.import_settings(cx))),
                );
        }
        let theme = colors(cx);
        let body = column()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(840.))
            .p_3()
            .gap_2()
            .child(div().child(tr::portable_settings()))
            .when(review.pending.is_none(), |d| {
                d.child(library::actions(review.busy, cx))
            })
            .child(muted(cx).child(tr::settings_info()))
            .child(
                column()
                    .id("settings-review")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(sections),
            )
            .when_some(review.message.as_ref(), |d, message| match message {
                Ok(text) => d.child(muted(cx).child(*text)),
                Err(error) => d.child(div().text_color(rgb(theme.error)).child(error.clone())),
            })
            .child(actions);
        column()
            .flex_1()
            .items_center()
            .track_focus(&self.focus)
            .child(body)
    }
}

fn summary(title: &'static str, settings: &Settings, previous: Option<&Settings>, cx: &App) -> Div {
    let theme = colors(cx);
    let p = settings.appearance.palette;
    let font = &settings.appearance.typography;
    let lang = match settings.language {
        Preference::System => tr::system(),
        Preference::Fixed(Language::English) => "English",
        Preference::Fixed(Language::Russian) => "Русский",
    };
    let cursor = match font.cursor {
        Cursor::Block => tr::cursor_block(),
        Cursor::Beam => tr::cursor_beam(),
        Cursor::Underline => tr::cursor_underline(),
    };
    let line = |label: &'static str, value: String, changed: bool| {
        row()
            .min_w_0()
            .h(px(26.))
            .child(muted(cx).flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(changed, |d| d.text_color(rgb(theme.palette.accent)))
                    .child(value),
            )
    };
    column()
        .min_w_0()
        .flex_1()
        .p_3()
        .rounded_md()
        .bg(rgb(theme.palette.panel))
        .child(
            row()
                .pb_2()
                .child(title)
                .child(div().flex_1())
                .children(p.values().map(|n| {
                    div()
                        .size(px(16.))
                        .rounded_sm()
                        .bg(rgb(n))
                        .border_1()
                        .border_color(rgb(theme.border))
                })),
        )
        .child(
            column()
                .min_w_0()
                .p_2()
                .rounded_md()
                .bg(rgb(p.terminal))
                .text_color(rgb(p.foreground))
                .child(div().min_w_0().truncate().child(font.family.clone()))
                .child(
                    div()
                        .font_family(font.family.clone())
                        .min_w_0()
                        .truncate()
                        .child("Aa  Бб  0O  1l  9g"),
                ),
        )
        .child(line(
            tr::language(),
            lang.into(),
            previous.is_some_and(|old| old.language != settings.language),
        ))
        .child(line(
            tr::font_size(),
            font.size.to_string(),
            previous.is_some_and(|old| old.appearance.typography.size != font.size),
        ))
        .child(line(
            tr::line_gap(),
            font.gap.to_string(),
            previous.is_some_and(|old| old.appearance.typography.gap != font.gap),
        ))
        .child(line(
            tr::cursor_shape(),
            cursor.into(),
            previous.is_some_and(|old| old.appearance.typography.cursor != font.cursor),
        ))
        .child(
            div()
                .mt_2()
                .pt_2()
                .border_t_1()
                .border_color(rgb(theme.border))
                .child(tr::shortcuts()),
        )
        .children(ACTIONS.into_iter().map(|action| {
            line(
                action.label(),
                settings.shortcuts.label(action),
                previous.is_some_and(|old| {
                    old.shortcuts.label(action) != settings.shortcuts.label(action)
                }),
            )
        }))
}

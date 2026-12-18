use super::*;
mod model;
use model::{ACTIONS, Keys, Preferences, current};
pub(super) use model::{Binding, binding};

pub(crate) fn init(cx: &mut App, path: Option<std::path::PathBuf>) {
    cx.set_global(Preferences::load(path));
}

pub(super) struct Editor {
    previous: Option<FocusHandle>,
    initial: Keys,
    draft: Keys,
    listening: Option<Binding>,
    saving: bool,
    error: Option<String>,
}

impl Workspace {
    pub(super) fn open_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() {
            return;
        }
        self.language.open = false;
        let keys = current(cx);
        self.shortcuts = Some(Editor {
            previous: w.focused(cx),
            initial: keys,
            draft: keys,
            listening: None,
            saving: false,
            error: None,
        });
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn close_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.shortcuts.take()
            && let Some(previous) = editor.previous
        {
            previous.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.shortcuts else {
            return;
        };
        let key = &event.keystroke;
        if !editor.saving && !event.is_held {
            if key.key == "escape" {
                if editor.listening.take().is_none() {
                    self.close_shortcuts(w, cx);
                } else {
                    editor.error = None;
                }
            } else if let Some(action) = editor.listening {
                editor.error = editor.draft.assign(action, key).err();
                if editor.error.is_none() {
                    editor.listening = None;
                }
            } else if key.key == "enter"
                && key.modifiers.control
                && !key.modifiers.shift
                && !key.modifiers.alt
                && !key.modifiers.platform
            {
                self.save_shortcuts(w, cx);
            } else {
                return;
            }
            cx.notify();
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn save_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .shortcuts
            .as_mut()
            .filter(|e| !e.saving && e.listening.is_none())
        else {
            return;
        };
        let Some(path) = cx
            .try_global::<Preferences>()
            .and_then(|prefs| prefs.path.clone())
        else {
            editor.error = Some(tr::config_missing().into());
            cx.notify();
            return;
        };
        let prefs = cx.global_mut::<Preferences>();
        if prefs.saving || prefs.keys != editor.initial {
            editor.error = Some(tr::shortcuts_changed().into());
            cx.notify();
            return;
        }
        prefs.saving = true;
        editor.saving = true;
        let keys = editor.draft;
        cx.notify();
        let write = cx
            .background_executor()
            .spawn(async move { keys.save(&path) });
        cx.spawn_in(w, async move |view, cx| {
            let result = write.await;
            AsyncApp::update(cx, |cx| {
                let preferences = cx.global_mut::<Preferences>();
                preferences.saving = false;
                if result.is_ok() {
                    preferences.keys = keys;
                    cx.refresh_windows();
                }
            });
            let _ = view.update_in(cx, |this, w, cx| match result {
                Ok(()) => this.close_shortcuts(w, cx),
                Err(err) => {
                    if let Some(editor) = &mut this.shortcuts {
                        editor.saving = false;
                        editor.error = Some(tr::shortcut_save(err));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn shortcut_page(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let theme = colors(cx);
        let saving = editor.saving;
        let rows = ACTIONS.into_iter().map(|action| {
            let listening = editor.listening == Some(action);
            row()
                .flex_shrink_0()
                .h(px(38.))
                .px_3()
                .rounded_md()
                .when(listening, |d| d.bg(rgb(theme.selection)))
                .child(div().flex_1().min_w_0().truncate().child(action.label()))
                .child(
                    Button::new(("shortcut", action as usize))
                        .small()
                        .w(px(180.))
                        .accessibility_label(format!(
                            "{} {}",
                            action.label(),
                            editor.draft.label(action)
                        ))
                        .label(if listening {
                            tr::shortcut_listen().to_owned()
                        } else {
                            editor.draft.label(action)
                        })
                        .disabled(saving)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(editor) = &mut this.shortcuts {
                                editor.listening = Some(action);
                                editor.error = None;
                                this.focus.focus(w, cx);
                                cx.notify();
                            }
                        })),
                )
        });
        let panel = column()
            .flex_1()
            .w_full()
            .max_w(px(680.))
            .max_h(px(598.))
            .p_3()
            .gap_2()
            .child(row().px_3().child(tr::shortcuts()))
            .child(muted(cx).px_3().child(tr::shortcut_help()))
            .child(
                column()
                    .flex_1()
                    .id("shortcut-list")
                    .overflow_y_scroll()
                    .children(rows),
            )
            .when_some(editor.error.clone(), |d, message| {
                d.child(div().px_3().text_color(rgb(theme.error)).child(message))
            })
            .child(
                row()
                    .px_3()
                    .child(
                        Button::new("reset-keys")
                            .small()
                            .ghost()
                            .label(tr::shortcut_reset())
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(editor) = &mut this.shortcuts {
                                    editor.draft = Keys::default();
                                    editor.listening = None;
                                    editor.error = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel-keys")
                            .ghost()
                            .label(tr::cancel())
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, w, cx| this.close_shortcuts(w, cx))),
                    )
                    .child(
                        Button::new("save-keys")
                            .primary()
                            .label(if saving { tr::saving() } else { tr::save() })
                            .disabled(saving || editor.listening.is_some())
                            .on_click(cx.listener(|this, _, w, cx| this.save_shortcuts(w, cx))),
                    ),
            );
        column()
            .flex_1()
            .items_center()
            .track_focus(&self.focus)
            .child(panel)
    }
}

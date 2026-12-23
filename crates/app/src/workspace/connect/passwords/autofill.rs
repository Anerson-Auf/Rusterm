use super::*;
use gpui_kit::component::{WindowExt as _, input::InputContentType, notification::Notification};

#[cfg(windows)]
mod clipboard;

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    profile: Profile,
    reference: ForgetPassword,
    pin: String,
    id: i64,
}

fn write_password(w: &Window, cx: &mut Context<Workspace>, value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    #[cfg(windows)]
    if !cfg!(test) {
        return clipboard::copy(w, cx, value);
    }
    cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
    true
}

pub(in crate::workspace::connect) struct Autofill {
    binding: Binding,
    field: Entity<InputState>,
    copied: bool,
}

impl Workspace {
    pub(in crate::workspace) fn can_copy_password(&self, tab: &Tab) -> bool {
        tab.shell_ready()
            && tab.options.via.is_empty()
            && tab.profile.as_ref().is_some_and(|p| p.key.is_none())
            && tab
                .server_id
                .and_then(|id| self.profiles.password_reference(id))
                .is_some()
            && self.storage_error.is_none()
    }

    fn terminal_binding(&self) -> Option<(rusterm_session::SessionId, Binding)> {
        let tab = self.current()?;
        if self.shutting_down || !self.can_copy_password(tab) {
            return None;
        }
        let id = tab.server_id?;
        let profile = tab.profile.clone()?;
        Some((
            tab.session.id,
            Binding {
                reference: self.profiles.password_reference(id)?,
                pin: self.profiles.fingerprint(&profile)?,
                profile,
                id,
            },
        ))
    }

    pub(in crate::workspace) fn copy_terminal_password(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.terminal_binding() else {
            return;
        };
        let Some(login) = self.profiles.saved_login(target.1.id, &target.1.profile) else {
            return;
        };
        cx.spawn_in(w, async move |view, cx| {
            let value = cx
                .background_executor()
                .spawn(async move { login.read_saved_password() })
                .await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.terminal_binding().as_ref() != Some(&target) {
                    return;
                }
                let note = match value {
                    None => Notification::error(tr::password_unavailable()),
                    Some(value) if write_password(w, cx, &value) => {
                        Notification::success(tr::password_copied())
                    }
                    Some(_) => Notification::error(tr::password_copy_failed()),
                };
                w.push_notification(note, cx);
            });
        })
        .detach();
    }

    fn password_binding(&self, w: &Window, cx: &App) -> Option<Binding> {
        if self.active.is_some()
            || self.shutting_down
            || self.storage_error.is_some()
            || !self.form.library.showing_form(w)
            || self.form.library.busy()
            || !self.form.via.path.is_empty()
            || !self.form.secret.read(cx).value().is_empty()
        {
            return None;
        }
        let id = self.form.library.selected_id()?;
        let reference = self.profiles.password_reference(id)?;
        let profile = self.form.profile(cx).ok()?;
        if profile.key.is_some() || self.server_for(&profile)?.id != id {
            return None;
        }
        Some(Binding {
            pin: self.profiles.fingerprint(&profile)?,
            profile,
            id,
            reference,
        })
    }

    pub(in crate::workspace) fn sync_password_field(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.password_binding(w, cx) else {
            self.form.autofill = None;
            return;
        };
        if self
            .form
            .autofill
            .as_ref()
            .is_some_and(|active| active.binding == binding)
        {
            return;
        }
        self.form.autofill = None;
        let Some(login) = self.profiles.saved_login(binding.id, &binding.profile) else {
            return;
        };
        let field = cx.new(|cx| InputState::new(w, cx).masked(true));
        self.form.autofill = Some(Autofill {
            binding,
            field: field.clone(),
            copied: false,
        });
        cx.subscribe_in(&field, w, |this, field, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.bound_field(&field, w, cx) {
                this.connect(w, cx);
            }
        })
        .detach();
        cx.spawn_in(w, async move |view, cx| {
            let password = cx
                .background_executor()
                .spawn(async move { login.read_saved_password() })
                .await;
            let _ = view.update_in(cx, |this, w, cx| {
                if !this.bound_field(&field, w, cx) {
                    return;
                }
                if let Some(password) = password {
                    let focused = this.form.secret.focus_handle(cx).is_focused(w);
                    field.update(cx, |input, cx| {
                        input.set_value(password.to_string(), w, cx);
                        if focused {
                            input.focus(w, cx);
                        }
                    });
                } else {
                    this.form.error = Some(tr::password_unavailable().into());
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn bound_field(&self, field: &Entity<InputState>, w: &Window, cx: &App) -> bool {
        self.form.autofill.as_ref().is_some_and(|active| {
            active.field == *field && self.password_binding(w, cx).as_ref() == Some(&active.binding)
        })
    }

    pub(in crate::workspace::connect) fn password_field(&self, cx: &Context<Self>) -> Input {
        let input = |field: &Entity<InputState>| {
            Input::new(field)
                .id("secret")
                .content_type(InputContentType::Password)
                .aria_label(tr::password_or_passphrase())
                .mask_toggle()
        };
        let Some(active) = self
            .form
            .autofill
            .as_ref()
            .filter(|a| a.field.read(cx).text().len() > 0)
        else {
            return input(&self.form.secret);
        };
        let copy = active.field.clone();
        let clear = active.field.clone();
        input(&active.field).readonly(true).suffix(
            row()
                .gap_1()
                .child(
                    icon(
                        "copy-password",
                        if active.copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        },
                        if active.copied {
                            tr::password_copied()
                        } else {
                            tr::password_copy()
                        },
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.copy_password(&copy, w, cx))),
                )
                .child(
                    icon(
                        "override-password",
                        IconName::Close,
                        tr::password_override(),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.bound_field(&clear, w, cx) {
                            clear.update(cx, |field, cx| field.set_value("", w, cx));
                            this.form.secret.update(cx, |field, cx| {
                                field.set_masked(true, w, cx);
                                field.focus(w, cx);
                            });
                            cx.notify();
                        }
                    })),
                ),
        )
    }

    fn copy_password(
        &mut self,
        field: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.bound_field(field, w, cx) {
            return;
        }
        let value = field.read(cx).value();
        if value.is_empty() {
            return;
        }
        if !write_password(w, cx, &value) {
            self.form.error = Some(tr::password_copy_failed().into());
            cx.notify();
            return;
        }
        self.form.error = None;
        self.form.autofill.as_mut().unwrap().copied = true;
        cx.notify();
        let field = field.entity_id();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = view.update(cx, |this, cx| {
                if let Some(active) = &mut this.form.autofill
                    && active.field.entity_id() == field
                {
                    active.copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

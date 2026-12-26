use super::*;
use rusterm_session::{ForgetPassword, PasswordSave, ServerChange};

mod autofill;
pub(super) use autofill::Autofill;

pub(super) enum LoginAction {
    Manual,
    #[cfg(windows)]
    Account,
    Save(i64),
    Saved(i64, ForgetPassword),
}

impl Workspace {
    pub(in crate::workspace) fn can_reconnect(&self, tab: &Tab) -> bool {
        let (Some(id), Some(profile), Some(reference), Some(pin)) = (
            tab.server_id,
            tab.profile.as_ref(),
            tab.retry_login,
            tab.session.verified_fingerprint(),
        ) else {
            return false;
        };
        matches!(
            tab.state,
            SessionState::Disconnected(rusterm_session::DisconnectReason::TransportLost)
        ) && self.storage_error.is_none()
            && !self.form.library.busy()
            && tab.options.via.is_empty()
            && self.profiles.password_reference(id) == Some(reference)
            && self.profiles.fingerprint(profile).as_deref() == Some(pin)
            && !self.store.replacing_key(Some(profile))
            && self.profiles.saved.iter().any(|entry| {
                entry.id == id
                    && entry.server.profile == *profile
                    && entry.server.options == tab.options
            })
    }

    pub(in crate::workspace) fn reconnect_saved(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.saved_action(cx) {
            self.login(action, w, cx);
        }
    }

    pub(super) fn saved_action(&self, cx: &App) -> Option<LoginAction> {
        if !self.form.secret.read(cx).value().is_empty() || !self.form.via.path.is_empty() {
            return None;
        }
        let profile = self.form.profile(cx).ok()?;
        let id = self.server_for(&profile)?.id;
        Some(LoginAction::Saved(
            id,
            self.profiles.password_reference(id)?,
        ))
    }

    pub(super) fn login_target(
        &self,
        action: LoginAction,
        profile: Profile,
        cx: &App,
    ) -> anyhow::Result<(Target, Option<PasswordSave>)> {
        anyhow::ensure!(
            self.form.via.path.is_empty() || matches!(action, LoginAction::Manual),
            tr::password_unavailable()
        );
        let typed = self.form.secret.read(cx).value();
        let selected = || self.server_for(&profile).map(|s| s.id);
        let pending = match action {
            #[cfg(windows)]
            LoginAction::Manual
                if !self.form.file_only
                    && self.form.remember
                    && self.form.account_password_allowed(cx)
                    && profile.key.is_none()
                    && !typed.is_empty() =>
            {
                Some(self.profiles.remember_account(&profile, &typed)?)
            }
            LoginAction::Manual => None,
            #[cfg(windows)]
            LoginAction::Account => {
                anyhow::ensure!(
                    self.form.account_password_allowed(cx) && typed.is_empty(),
                    tr::password_unavailable()
                );
                let login = self
                    .profiles
                    .account_login(&profile)
                    .ok_or_else(|| anyhow::anyhow!(tr::vault_unverified()))?;
                return Ok((Target::Saved(login), None));
            }
            LoginAction::Saved(id, expected) => {
                anyhow::ensure!(
                    selected() == Some(id)
                        && self.profiles.password_reference(id) == Some(expected)
                        && !self.form.library.busy()
                        && typed.is_empty(),
                    tr::password_unavailable()
                );
                let login = self
                    .profiles
                    .saved_login(id, &profile)
                    .ok_or_else(|| anyhow::anyhow!(tr::password_unavailable()))?;
                return Ok((Target::Saved(login), None));
            }
            LoginAction::Save(id) => {
                anyhow::ensure!(
                    !self.form.file_only && selected() == Some(id) && !self.form.library.busy(),
                    tr::password_save_failed()
                );
                let save = self.profiles.save_on_login(id, &profile, &typed)?;
                if let Some(target) = save.key_target() {
                    return Ok((target, Some(save)));
                }
                Some(save)
            }
        };
        let secret = if self.form.interactive || self.form.agent.is_some() {
            String::new()
        } else {
            typed.to_string()
        };
        let pin = self.profiles.fingerprint(&profile);
        Ok((
            Target::Ssh {
                profile,
                secret,
                pin,
            },
            pending,
        ))
    }

    pub(super) fn password_controls(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.form.via.path.is_empty()
            || self.storage_error.is_some()
            || !self.profiles.can_store_passwords()
        {
            return None;
        }
        self.form.library.selected_id()?;
        let profile = self.form.profile(cx).ok()?;
        if matches!(
            profile.key,
            Some(LoginKey::Interactive { .. } | LoginKey::Agent { .. })
        ) {
            return None;
        }
        let key = profile.key.is_some();
        let id = self.server_for(&profile)?.id;
        let empty = self.form.secret.read(cx).value().is_empty();
        let busy = self.form.library.busy();
        let Some(reference) = self.profiles.password_reference(id) else {
            if self.form.file_only {
                return None;
            }
            return Some(
                row().child(
                    Button::new("save-password")
                        .small()
                        .label(if key {
                            tr::save_key_copy()
                        } else {
                            tr::save_password()
                        })
                        .tooltip(if key {
                            tr::copy_destination()
                        } else {
                            tr::password_destination()
                        })
                        .disabled((empty && !key) || busy)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.login(LoginAction::Save(id), w, cx)
                        })),
                ),
            );
        };
        Some(
            row()
                .justify_between()
                .child(muted(cx).child(if !empty {
                    tr::use_typed_secret()
                } else if key {
                    tr::key_saved()
                } else {
                    tr::password_saved()
                }))
                .child(
                    Button::new("forget-password")
                        .small()
                        .ghost()
                        .label(if key {
                            tr::forget_key()
                        } else {
                            tr::forget_password()
                        })
                        .disabled(busy)
                        .on_click(cx.listener(move |_, _, w, cx| {
                            Self::confirm_forget(id, reference, profile.clone(), w, cx);
                        })),
                ),
        )
    }

    fn confirm_forget(
        id: i64,
        reference: ForgetPassword,
        profile: Profile,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = format!("{}, {}", profile.label(), profile.port);
        let answer = w.prompt(
            PromptLevel::Warning,
            tr::confirm_forget(),
            Some(&detail),
            &[
                tr::cancel(),
                if profile.key.is_some() {
                    tr::forget_key()
                } else {
                    tr::forget_password()
                },
            ],
            cx,
        );

        cx.spawn_in(w, async move |view, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = view.update_in(cx, |this, w, cx| {
                    if !this.shutting_down
                        && this.active.is_none()
                        && this.form.library.showing_form(w)
                        && this.form.profile(cx).ok().as_ref() == Some(&profile)
                        && this.server_for(&profile).is_some_and(|s| s.id == id)
                        && this.profiles.password_reference(id) == Some(reference)
                    {
                        this.queue_edit(ServerChange::ForgetPassword(reference), cx);
                    }
                });
            }
        })
        .detach();
    }
}

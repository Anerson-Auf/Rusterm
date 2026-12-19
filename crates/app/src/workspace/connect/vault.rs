use super::*;

impl Form {
    pub(super) fn account_password_allowed(&self, cx: &App) -> bool {
        self.library.selected_id().is_none()
            && self.via.path.is_empty()
            && !self.interactive
            && self.agent.is_none()
            && self.key.read(cx).value().trim().is_empty()
            && self.certificate.read(cx).value().trim().is_empty()
    }
}

impl Workspace {
    pub(super) fn vault_controls(&self, cx: &Context<Self>) -> Div {
        let remember = self.form.remember;
        let enabled = !self.form.vault_busy && self.storage_error.is_none() && !self.shutting_down;
        row()
            .gap_1()
            .when(!self.form.file_only, |r| {
                r.child(
                    Button::new("remember-password")
                        .ghost()
                        .xsmall()
                        .icon(if remember {
                            IconName::Check
                        } else {
                            IconName::Plus
                        })
                        .label(tr::vault_save())
                        .tooltip(tr::vault_save_hint())
                        .aria_selected(remember)
                        .when(remember, |b| b.bg(rgb(colors(cx).selection)))
                        .disabled(!enabled)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if v.form.file_only || !v.form.account_password_allowed(cx) {
                                return;
                            }
                            v.form.remember = !remember;
                            cx.notify();
                        })),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("use-account-password")
                    .small()
                    .label(tr::vault_login())
                    .disabled(!enabled || !self.form.secret.read(cx).value().is_empty())
                    .on_click(cx.listener(|v, _, w, cx| v.vault_request(false, w, cx))),
            )
            .child(
                icon(
                    "forget-account-password",
                    IconName::Close,
                    tr::vault_forget(),
                )
                .disabled(!enabled)
                .on_click(cx.listener(|v, _, w, cx| v.vault_request(true, w, cx))),
            )
    }

    fn vault_request(&mut self, delete: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.shutting_down
            || self.form.vault_busy
            || self.storage_error.is_some()
            || !self.form.account_password_allowed(cx)
            || !self.form.library.showing_form(w)
            || self.active.is_some()
            || self.equipment.visible
        {
            return;
        }
        if !delete {
            self.login(LoginAction::Account, w, cx);
            return;
        }
        let Ok(profile) = self.form.profile(cx) else {
            self.form.error = Some(tr::vault_unverified().into());
            cx.notify();
            return;
        };
        let Some(login) = self.profiles.account_login(&profile) else {
            self.form.error = Some(tr::vault_unverified().into());
            cx.notify();
            return;
        };
        self.form.error = None;
        self.form.vault_notice = false;
        let pin = self.profiles.fingerprint(&profile);
        let prompt = w.prompt(
            PromptLevel::Warning,
            tr::vault_forget(),
            Some(&format!("{}:{}", profile.label(), profile.port)),
            &[tr::cancel(), tr::vault_forget()],
            cx,
        );
        self.form.vault_busy = true;
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let confirmed = matches!(prompt.await, Ok(1));
            let result = if confirmed {
                Some(
                    cx.background_executor()
                        .spawn(async move { login.forget_account() })
                        .await,
                )
            } else {
                None
            };
            let _ = view.update_in(cx, |v, w, cx| {
                v.form.vault_busy = false;
                cx.notify();
                if v.active.is_some()
                    || !v.form.account_password_allowed(cx)
                    || !v.form.library.showing_form(w)
                    || v.form.profile(cx).as_ref().ok() != Some(&profile)
                    || v.profiles.fingerprint(&profile) != pin
                {
                    return;
                }
                match result {
                    Some(Ok(())) => {
                        v.form.remember = false;
                        v.form.vault_notice = true;
                    }
                    Some(Err(_)) => v.form.error = Some(tr::vault_unavailable().into()),
                    None => {}
                }
            });
        })
        .detach();
    }
}

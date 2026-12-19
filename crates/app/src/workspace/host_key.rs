use super::*;
use rusterm_session::{DisconnectReason, HostKeyChange, SessionId};

#[cfg(test)]
mod tests;

pub(super) struct Review {
    session: SessionId,
    profile: Profile,
    change: HostKeyChange,
    input: Entity<InputState>,
    busy: bool,
    error: Option<String>,
}

impl Workspace {
    pub(super) fn can_review_host_key(&self, tab: &Tab) -> bool {
        self.commands_allowed()
            && matches!(&tab.state, SessionState::Failed(e) if e.host_keys.is_some())
            && tab.profile.is_some()
    }

    pub(super) fn review_host_key(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self
            .current()
            .filter(|t| t.id == id && self.can_review_host_key(t))
        else {
            return;
        };
        let SessionState::Failed(error) = &tab.state else {
            return;
        };
        let (Some(change), Some(profile)) = (error.host_keys.clone(), tab.profile.clone()) else {
            return;
        };
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("SHA256:")
                .validate(|text, _| text.len() <= 128)
        });
        input.update(cx, |input, cx| input.focus(w, cx));
        self.host_review = Some(Review {
            session: tab.session.id,
            profile,
            change,
            input,
            busy: false,
            error: None,
        });
        self.find = None;
        self.language.open = false;
        cx.notify();
    }

    pub(super) fn cancel_host_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.host_review.as_ref().is_some_and(|r| !r.busy) {
            self.host_review = None;
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    fn submit_host_change(&self, review: &Review, cx: &App) -> Result<(), &'static str> {
        if !self.current().is_some_and(|t| {
            t.session.id == review.session && t.profile.as_ref() == Some(&review.profile)
        }) || self.profiles.fingerprint(&review.profile).as_deref()
            != Some(review.change.expected())
        {
            return Err(tr::host_changed());
        }
        let verified = review.input.read(cx).value();
        if !review.change.matches(verified.trim()) {
            return Err(tr::host_mismatch());
        }
        let endpoint = review.profile.endpoint();
        let in_use = |v: &Workspace| {
            v.equipment.checking()
                || v.tabs.iter().any(|t| {
                    (!t.state.closed() || t.saving)
                        && t.profile.as_ref().is_some_and(|p| p.endpoint() == endpoint)
                })
        };
        if self.store.replacing_key(None)
            || self.windows.opening()
            || in_use(self)
            || self
                .windows
                .others()
                .iter()
                .filter_map(|p| p.view.upgrade())
                .any(|peer| in_use(peer.read(cx)))
        {
            return Err(tr::host_in_use());
        }
        if !self.store.replace_host_key(
            review.profile.clone(),
            review.change.clone(),
            verified.trim().to_owned(),
        ) {
            return Err(tr::store_unavailable());
        }
        Ok(())
    }

    fn confirm_host_change(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.host_review.as_ref().filter(|r| !r.busy) else {
            return;
        };
        let result = self.submit_host_change(review, cx);
        if let Some(review) = &mut self.host_review {
            review.busy = result.is_ok();
            review.error = result.err().map(String::from);
        }
        cx.notify();
    }

    pub(super) fn finish_host_change(
        &mut self,
        result: anyhow::Result<Profiles>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(profiles) => {
                self.show_profiles(profiles, cx);
                if let Some(review) = self.host_review.take()
                    && let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|t| t.session.id == review.session)
                {
                    tab.state = SessionState::Disconnected(DisconnectReason::HostKeyReplaced);
                    tab.error = None;
                    self.window_notice = Some(tr::host_replaced());
                    self.focus.focus(w, cx);
                }
            }
            Err(error) => {
                if let Some(review) = &mut self.host_review {
                    review.busy = false;
                    review.error = Some(error.to_string());
                    review.input.update(cx, |input, cx| input.focus(w, cx));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn host_key_page(&self, review: &Review, cx: &Context<Self>) -> Div {
        let form = column()
            .id("host-review")
            .w_full()
            .max_w(px(580.))
            .overflow_y_scroll()
            .gap_3()
            .p_3()
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child(tr::host_changed()),
            )
            .child(div().child(review.profile.endpoint()))
            .child(
                column()
                    .gap_1()
                    .child(muted(cx).child(tr::host_previous()))
                    .child(
                        div()
                            .font_family("Consolas")
                            .child(review.change.expected().to_owned()),
                    ),
            )
            .child(
                column()
                    .gap_1()
                    .child(div().child(tr::host_confirm()))
                    .child(
                        Input::new(&review.input)
                            .id("review-fingerprint")
                            .aria_label(tr::host_confirm())
                            .disabled(review.busy),
                    ),
            )
            .child(muted(cx).child(tr::host_key_scope()))
            .when_some(review.error.clone(), |d, error| {
                d.child(div().text_color(rgb(colors(cx).error)).child(error))
            })
            .child(
                row()
                    .justify_end()
                    .child(
                        Button::new("cancel-host-review")
                            .label(tr::cancel())
                            .disabled(review.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.cancel_host_review(w, cx))),
                    )
                    .child(
                        Button::new("replace-host-key")
                            .danger()
                            .label(if review.busy {
                                tr::saving()
                            } else {
                                tr::host_replace()
                            })
                            .disabled(review.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_host_change(cx))),
                    ),
            );
        column()
            .track_focus(&self.focus)
            .flex_1()
            .items_center()
            .p_2()
            .child(form)
    }
}

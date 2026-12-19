use super::*;
mod wire;
pub(super) use wire::Remote;

pub(in crate::workspace) struct Form {
    address: Entity<InputState>,
    user: Entity<InputState>,
    pub(super) password: Entity<InputState>,
}

impl Form {
    pub(in crate::workspace::settings) fn render(
        &self,
        r: &Review,
        cx: &Context<Workspace>,
    ) -> Div {
        column()
            .p_3()
            .flex_1()
            .gap_2()
            .child(div().text_size(px(18.)).child("WebDAV"))
            .child(muted(cx).child(tr::dav_explain()))
            .child(
                Input::new(&self.address)
                    .id("dav-address")
                    .aria_label(tr::dav_url()),
            )
            .child(Input::new(&self.user).id("dav-user").aria_label(tr::user()))
            .child(
                Input::new(&self.password)
                    .id("dav-pass")
                    .aria_label(tr::dav_password()),
            )
            .when_some(r.message.as_ref().and_then(|m| m.as_ref().err()), |d, m| {
                d.child(div().text_color(rgb(colors(cx).error)).child(m.clone()))
            })
            .child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("dav-back")
                            .small()
                            .label(tr::back())
                            .disabled(r.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.exit_settings(w, cx))),
                    )
                    .child(
                        Button::new("dav-read")
                            .small()
                            .primary()
                            .label(tr::dav_pull())
                            .disabled(r.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.review_dav(false, w, cx))),
                    )
                    .child(
                        Button::new("dav-write")
                            .small()
                            .label(tr::dav_push())
                            .disabled(r.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.review_dav(true, w, cx))),
                    ),
            )
    }
}

impl Workspace {
    pub(in crate::workspace::settings::library) fn open_dav(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = self.settings.as_mut().filter(|r| !r.busy) else {
            return;
        };
        let address = field(w, cx, tr::dav_url());
        address.update(cx, |v, cx| v.focus(w, cx));
        r.dav = Some(Form {
            address,
            user: field(w, cx, tr::user()),
            password: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(tr::dav_password())
            }),
        });
        r.message = None;
        cx.notify();
    }

    fn review_dav(&mut self, push: bool, w: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_settings(cx);
        let Some(r) = self.settings.as_mut().filter(|r| !r.busy) else {
            return;
        };
        let Some(form) = r.dav.as_ref() else { return };
        let connect = wire::Connection::new(
            &form.address.read(cx).value(),
            &form.user.read(cx).value(),
            &form.password.read(cx).value(),
        );
        form.password
            .update(cx, |field, cx| field.set_value("", w, cx));
        let connection = match connect {
            Ok(c) => c,
            Err(m) => {
                r.message = Some(Err(m.into()));
                cx.notify();
                return;
            }
        };
        r.busy = true;
        r.message = None;
        let local = self.store.bundle(active.clone());
        let job = self.runtime.spawn(async move {
            let snapshot = local
                .await
                .ok()
                .and_then(Result::ok)
                .ok_or_else(tr::store_unavailable)?;
            connection.review(snapshot, push).await
        });
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.unwrap_or_else(|_| Err(tr::dav_failed()));
            let _ = view.update_in(cx, |v, w, cx| {
                let Some(r) = v.settings.as_mut() else { return };
                r.busy = false;
                match result {
                    Ok((plan, remote)) => {
                        r.dav = None;
                        v.focus.focus(w, cx);
                        if plan.is_empty() {
                            r.message = Some(Ok(tr::bundle_none()));
                        } else {
                            let mut panel = Panel::new(plan, active, push);
                            panel.remote = Some(remote);
                            r.library = Some(panel);
                        }
                    }
                    Err(e) => r.message = Some(Err(e.into())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn put_dav(
        &mut self,
        remote: Remote,
        plan: Arc<Plan>,
        choices: Vec<bool>,
        cx: &mut Context<Self>,
    ) {
        let job = self.runtime.spawn(async move {
            let bytes = plan.encode(&choices).map_err(|_| tr::bundle_invalid())?;
            remote.save(bytes).await
        });
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = job.await.unwrap_or_else(|_| Err(tr::dav_failed()));
            let _ = view.update(cx, |v, cx| {
                if let Some(r) = v.settings.as_mut() {
                    r.busy = false;
                    r.library = None;
                    r.message = Some(result.map(|()| tr::dav_saved()).map_err(String::from));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

use super::*;

fn message(error: Error) -> &'static str {
    match error {
        Error::Invalid => tr::tunnel_invalid(),
        Error::Bind => tr::tunnel_bind(),
        Error::Disconnected => tr::session_closed(),
        Error::RemoteDenied => tr::tunnel_denied(),
        Error::CancelUnconfirmed => tr::tunnel_uncertain(),
    }
}

fn describe(rule: &Rule, phase: Phase) -> String {
    let source = match phase {
        Phase::Listening(port) => port.to_string(),
        _ if rule.listen == 0 => tr::tunnel_auto().into(),
        _ => rule.listen.to_string(),
    };
    match &rule.mode {
        Mode::Local { host, port } => {
            let name = if host.contains(':') {
                format!("[{host}]")
            } else {
                host.clone()
            };
            format!("{}  127.0.0.1:{source} → {name}:{port}", tr::tunnel_local())
        }
        Mode::Remote { port } => format!(
            "{}  127.0.0.1:{source} → 127.0.0.1:{port}",
            tr::tunnel_remote()
        ),
        Mode::Socks5 => format!("SOCKS5  127.0.0.1:{source}"),
    }
}

fn input(cx: &App, id: &'static str, label: &'static str, value: &Entity<InputState>) -> Div {
    column()
        .gap_1()
        .child(muted(cx).child(label))
        .child(Input::new(value).id(id).aria_label(label))
}

impl Panel {
    fn controls(
        &self,
        profile: Option<&rusterm_session::SavedServer>,
        cx: &Context<Workspace>,
    ) -> Div {
        let session = self.session;
        let note = match self.kind {
            Kind::Local => tr::tunnel_local_note(),
            Kind::Remote => tr::tunnel_remote_note(),
            Kind::Socks => tr::tunnel_socks_note(),
        };
        let mut content = column()
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).border));
        if let Some(rule) = self.review.clone() {
            return content
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(describe(&rule, Phase::Starting)),
                )
                .child(div().child(note))
                .when_some(profile, |d, saved| {
                    let keep = !saved.server.options.tunnels.contains(&rule);
                    let rule = rule.clone();
                    d.child(
                        row()
                            .gap_2()
                            .child(
                                muted(cx)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(saved.server.name.clone()),
                            )
                            .child(
                                Button::new("tunnel-save")
                                    .small()
                                    .disabled(self.saving)
                                    .label(if keep {
                                        tr::tunnel_save()
                                    } else {
                                        tr::tunnel_forget()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_tunnel_preset(session, &rule, keep, cx)
                                    })),
                            ),
                    )
                })
                .child(
                    row()
                        .justify_end()
                        .child(
                            Button::new("tunnel-back")
                                .small()
                                .label(tr::back())
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.back_from_tunnels(w, cx)),
                                ),
                        )
                        .child(
                            Button::new("tunnel-start")
                                .primary()
                                .small()
                                .label(tr::tunnel_start())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start_tunnel(session, &rule, cx)
                                })),
                        ),
                );
        }
        let buttons = [
            (Kind::Local, "tunnel-local", tr::tunnel_local()),
            (Kind::Remote, "tunnel-remote", tr::tunnel_remote()),
            (Kind::Socks, "tunnel-socks", "SOCKS5"),
        ];
        content = content.child(row().gap_1().children(buttons.map(|(kind, id, label)| {
            Button::new(id)
                .small()
                .label(label)
                .aria_selected(kind == self.kind)
                .when(kind == self.kind, |b| b.primary())
                .on_click(cx.listener(move |this, _, w, cx| {
                    let Some(panel) = &mut this.forwarding else {
                        return;
                    };
                    if panel.session != session || panel.review.is_some() {
                        return;
                    }
                    if panel.kind != kind {
                        panel.kind = kind;
                        panel.error = None;
                        panel
                            .target
                            .update(cx, |field, cx| field.set_value("", w, cx));
                        panel.listen.update(cx, |field, cx| {
                            field.set_value("", w, cx);
                            field.focus(w, cx);
                        });
                    }
                    cx.notify();
                }))
        })));
        let listen = if self.kind == Kind::Remote {
            tr::tunnel_listen_there()
        } else {
            tr::tunnel_listen_here()
        };
        content
            .child(
                row()
                    .child(input(cx, "tunnel-listen", listen, &self.listen).flex_1())
                    .when(self.kind == Kind::Local, |r| {
                        r.child(input(cx, "tunnel-host", tr::tunnel_host(), &self.host).flex_1())
                    })
                    .when(self.kind != Kind::Socks, |r| {
                        r.child(
                            input(cx, "tunnel-target", tr::tunnel_target(), &self.target).flex_1(),
                        )
                    }),
            )
            .child(
                row().child(muted(cx).flex_1().min_w_0().child(note)).child(
                    Button::new("tunnel-review")
                        .small()
                        .label(tr::tunnel_review())
                        .primary()
                        .on_click(cx.listener(|this, _, w, cx| this.review_tunnel(w, cx))),
                ),
            )
            .when_some(self.error, |d, e| {
                d.child(
                    muted(cx)
                        .text_color(rgb(colors(cx).error))
                        .child(message(e)),
                )
            })
    }
}

impl Workspace {
    pub(in crate::workspace) fn tunnel_button(
        &self,
        tab: &Tab,
        wide: bool,
        cx: &Context<Self>,
    ) -> Button {
        let active = tab.tunnels.active();
        Button::new("tunnels")
            .xsmall()
            .ghost()
            .accessibility_label(tr::port_forwarding())
            .tooltip(tr::port_forwarding())
            .label(if wide {
                format!("{} ({active})", tr::port_forwarding())
            } else {
                format!("{} {active}", tr::tunnels())
            })
            .when(active > 0, |b| b.primary())
            .on_click(cx.listener(|this, _, w, cx| this.open_tunnels(w, cx)))
    }

    fn tunnel_row(&self, session: SessionId, entry: &Entry, cx: &Context<Self>) -> Div {
        let id = entry.id;
        let state = entry.tunnel.status();
        let finished = matches!(state.phase, Phase::Stopped | Phase::Failed(_));
        let status = match state.phase {
            Phase::Failed(e) => message(e).to_owned(),
            Phase::Stopped => tr::tunnel_stopped().into(),
            _ if entry.stopping => tr::tunnel_stopping().into(),
            Phase::Starting => tr::tunnel_starting().into(),
            Phase::Listening(_) => tr::tunnel_counts(state.active, state.failed),
        };
        row()
            .flex_shrink_0()
            .py_2()
            .px_3()
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(div().child(describe(&entry.rule, state.phase)))
                    .child(
                        muted(cx)
                            .when(matches!(state.phase, Phase::Failed(_)), |d| {
                                d.text_color(rgb(colors(cx).error))
                            })
                            .child(status),
                    ),
            )
            .child(
                Button::new(("tunnel-stop", id))
                    .small()
                    .label(if finished {
                        tr::remove_server()
                    } else {
                        tr::stop()
                    })
                    .disabled(entry.stopping && !finished)
                    .on_click(cx.listener(move |this, _, _, cx| this.stop_tunnel(session, id, cx))),
            )
    }

    fn preset_row(
        &self,
        session: SessionId,
        id: &'static str,
        index: usize,
        rule: &Rule,
        cx: &Context<Self>,
    ) -> Div {
        let rule = rule.clone();
        row()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(describe(&rule, Phase::Starting)),
            )
            .child(
                Button::new((id, index))
                    .small()
                    .label(tr::tunnel_review())
                    .on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.review_preset(session, &rule, w, cx)
                        }),
                    ),
            )
    }

    pub(in crate::workspace) fn tunnel_page(
        &self,
        panel: &Panel,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let tab = self.current().filter(|tab| tab.session.id == panel.session);
        let account = tab
            .and_then(|t| t.profile.as_ref())
            .map(|p| format!("{}@{}", p.user, p.endpoint()))
            .unwrap_or_default();
        let mut body = column()
            .w(px(700.))
            .max_w_full()
            .gap_3()
            .px_4()
            .pt_3()
            .flex_1()
            .child(
                row()
                    .flex_shrink_0()
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(17.))
                                    .child(tr::port_forwarding()),
                            )
                            .child(muted(cx).truncate().child(account)),
                    )
                    .child(
                        Button::new("close-tunnels")
                            .small()
                            .label(tr::close())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.forwarding = None;
                                this.focus.focus(w, cx);
                                cx.notify();
                            })),
                    ),
            );
        if let Some(tab) = tab.filter(|t| t.state.ready()) {
            let profile = self.tunnel_profile(tab);
            let saved = profile
                .map(|s| s.server.options.tunnels.as_slice())
                .unwrap_or_default();
            let show = panel.review.is_none() && tab.tunnels.entries.len() < LIMIT;
            let workspace_only = tab.tunnels.presets.iter().filter(|r| !saved.contains(r));
            body = body.child(
                column()
                    .id("tunnel-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .gap_2()
                    .pb_3()
                    .when_some(panel.save_error.clone(), |d, e| {
                        d.child(muted(cx).text_color(rgb(colors(cx).error)).child(e))
                    })
                    .when(show && !saved.is_empty(), |d| {
                        d.child(muted(cx).child(tr::tunnel_presets())).children(
                            saved.iter().enumerate().map(|(i, rule)| {
                                self.preset_row(panel.session, "profile-tunnel", i, rule, cx)
                            }),
                        )
                    })
                    .when(show && workspace_only.clone().next().is_some(), |d| {
                        d.child(muted(cx).child(tr::workspace_tunnels())).children(
                            workspace_only.enumerate().map(|(i, rule)| {
                                self.preset_row(panel.session, "tunnel-preset", i, rule, cx)
                            }),
                        )
                    })
                    .when_else(
                        tab.tunnels.entries.len() < LIMIT,
                        |d| d.child(panel.controls(profile, cx)),
                        |d| d.child(muted(cx).child(tr::tunnel_limit())),
                    )
                    .children(
                        tab.tunnels
                            .entries
                            .iter()
                            .map(|e| self.tunnel_row(panel.session, e, cx)),
                    ),
            );
        } else {
            body = body.child(muted(cx).child(tr::session_closed()));
        }
        column()
            .track_focus(&self.focus)
            .items_center()
            .flex_1()
            .child(body)
    }
}

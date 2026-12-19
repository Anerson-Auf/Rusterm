use super::*;
mod launch;
pub(super) use launch::Launch;
use rusterm_session::{Gateway, Hop, SessionId};

#[derive(Default, Clone)]
pub(in crate::workspace) struct Route {
    pub path: Vec<Hop>,
    pub(super) selected: Option<SessionId>,
}

impl Route {
    pub fn saved(path: Vec<Hop>) -> Self {
        Self {
            path,
            selected: None,
        }
    }

    pub(super) fn choose(&self, tabs: &[Tab]) -> Option<Gateway> {
        tabs.iter()
            .filter(|t| t.state.ready() && self.selected.is_none_or(|id| t.session.id == id))
            .filter_map(|t| t.session.gateway())
            .find(|g| g.path() == self.path)
    }
}

#[cfg(test)]
mod tests;

impl Workspace {
    pub(in crate::workspace) fn through_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current().filter(|t| t.state.ready()) else {
            return;
        };
        let Some(gateway) = tab.session.gateway() else {
            return;
        };
        let via = Route {
            path: gateway.path().to_vec(),
            selected: Some(tab.session.id),
        };
        self.load_profile(
            &Profile {
                host: String::new(),
                port: 22,
                user: String::new(),
                key: None,
            },
            w,
            cx,
        );
        self.form.via = via;
        self.form.host.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    pub(super) fn jump_path(&self, cx: &Context<Self>) -> Option<Div> {
        if self.form.launch.is_some() {
            return self.route_progress(cx);
        }
        let via = &self.form.via;
        if via.path.is_empty() {
            return None;
        }
        Some(
            column()
                .gap_1()
                .child(
                    row()
                        .justify_between()
                        .child(muted(cx).child(tr::jump_via()))
                        .child(
                            Button::new("jump-direct")
                                .ghost()
                                .small()
                                .label(tr::jump_direct())
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.form.via = Route::default();
                                    this.form.error = None;
                                    this.form
                                        .secret
                                        .update(cx, |field, cx| field.set_value("", w, cx));
                                    this.retry = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div().child(
                        via.path
                            .iter()
                            .map(Hop::label)
                            .collect::<Vec<_>>()
                            .join(" → "),
                    ),
                )
                .when(via.choose(&self.tabs).is_none(), |d| {
                    d.when(via.selected.is_none(), |d| {
                        d.child(
                            Button::new("open-route")
                                .small()
                                .primary()
                                .disabled(self.storage_error.is_some())
                                .label(tr::jump_open())
                                .on_click(cx.listener(|this, _, w, cx| this.open_route(w, cx))),
                        )
                    })
                    .child(
                        muted(cx)
                            .text_color(rgb(colors(cx).error))
                            .child(tr::jump_missing()),
                    )
                }),
        )
    }
}

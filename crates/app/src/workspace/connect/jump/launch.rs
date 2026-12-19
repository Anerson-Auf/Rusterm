use super::*;

pub(in crate::workspace::connect) struct Launch {
    destination: Profile,
    server: Option<i64>,
    retry: Option<usize>,
    file_only: bool,
    path: Vec<Hop>,
    index: usize,
    watch: Option<Subscription>,
}

impl Launch {
    pub(in crate::workspace::connect) fn matches(&self, form: &Form, profile: &Profile) -> bool {
        !form.file_only
            && form.via.path == self.path[..self.index]
            && Hop::from(profile) == self.path[self.index]
    }

    fn destination(
        self,
        this: &mut Workspace,
        parent: Option<SessionId>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        this.load_profile(&self.destination, w, cx);
        this.restore_server(self.server, &self.destination);
        this.form.via = Route {
            path: self.path,
            selected: parent,
        };
        this.form.file_only = self.file_only;
        this.retry = self.retry;
    }

    fn next(
        self,
        this: &mut Workspace,
        parent: Option<SessionId>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        if let Some(hop) = self.path.get(self.index) {
            let prefix = &self.path[..self.index];
            let mut candidates =
                this.profiles.saved.iter().filter(|s| {
                    s.server.options.via == prefix && Hop::from(&s.server.profile) == *hop
                });
            let profile = match (candidates.next(), candidates.next()) {
                (Some(only), None) => only.server.profile.clone(),
                _ => Profile {
                    host: hop.host.clone(),
                    port: hop.port,
                    user: hop.user.clone(),
                    key: None,
                },
            };
            this.load_profile(&profile, w, cx);
            this.form.file_only = false;
            this.form.via = Route {
                path: prefix.to_vec(),
                selected: parent,
            };
            this.form.launch = Some(self);
        } else {
            self.destination(this, parent, w, cx);
        }
        // Passwords and private key passphrases belong to one login only.
        if this.form.interactive || this.form.agent.is_some() {
            this.connect(w, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace::connect) fn wait_for_hop(
        mut self,
        this: &mut Workspace,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(attempt) = this.current().map(|t| t.session.id) else {
            return;
        };
        self.watch = Some(cx.observe_in(&cx.entity(), w, move |this, _, w, cx| {
            let Some(tab) = this.current().filter(|t| t.session.id == attempt) else {
                return;
            };
            if tab.state.closed() {
                this.form.launch = None;
                return;
            }
            if !tab.state.ready() {
                return;
            }
            let Some(gateway) = tab.session.gateway() else {
                return;
            };
            let Some(mut launch) = this.form.launch.take() else {
                return;
            };
            launch.watch = None;
            launch.index += 1;
            if !this.shutting_down && gateway.path() == &launch.path[..launch.index] {
                launch.next(this, Some(attempt), w, cx);
            }
        }));
        this.form.launch = Some(self);
    }
}

impl Workspace {
    pub(super) fn open_route(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.shutting_down
            || self.storage_error.is_some()
            || self.active.is_some()
            || self.form.launch.is_some()
            || self.form.via.selected.is_some()
            || self.form.via.path.is_empty()
        {
            return;
        }
        let destination = match self.form.profile(cx) {
            Ok(profile) => profile,
            Err(error) => {
                self.form.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let path = self.form.via.path.clone();
        let prefix = self
            .tabs
            .iter()
            .filter(|t| t.state.ready())
            .filter_map(|t| Some((t.session.gateway()?, t.session.id)))
            .filter(|(gateway, _)| path.starts_with(gateway.path()))
            .max_by_key(|(gateway, _)| gateway.path().len());
        let index = prefix
            .as_ref()
            .map_or(0, |(gateway, _)| gateway.path().len());
        let parent = prefix.map(|(_, id)| id);
        let launch = Launch {
            server: self.server_for(&destination).map(|s| s.id),
            destination,
            path,
            index,
            file_only: self.form.file_only,
            retry: self.retry.take(),
            watch: None,
        };
        launch.next(self, parent, w, cx);
    }

    pub(super) fn route_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let launch = self.form.launch.as_ref()?;
        Some(
            column()
                .gap_1()
                .child(
                    row()
                        .justify_between()
                        .child(muted(cx).child(tr::jump_step(launch.index + 1, launch.path.len())))
                        .child(
                            Button::new("cancel-route")
                                .ghost()
                                .small()
                                .label(tr::cancel())
                                .on_click(cx.listener(|this, _, w, cx| {
                                    if let Some(launch) = this.form.launch.take() {
                                        launch.destination(this, None, w, cx);
                                    }
                                })),
                        ),
                )
                .child(
                    div().child(
                        launch
                            .path
                            .iter()
                            .map(Hop::label)
                            .chain([Hop::from(&launch.destination).label()])
                            .collect::<Vec<_>>()
                            .join(" → "),
                    ),
                ),
        )
    }
}

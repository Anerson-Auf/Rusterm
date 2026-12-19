use super::*;
use crate::launch::Request;

#[cfg(test)]
mod tests;

pub(in crate::workspace) struct Pending {
    request: Request,
    _dismissed: tokio::sync::oneshot::Sender<()>,
}

impl Request {
    fn caption(&self) -> String {
        match self {
            Self::Saved(name) => name.clone(),
            Self::Address(p) => {
                let host = p.endpoint();
                if p.user.is_empty() {
                    host
                } else {
                    format!("{}@{host}", p.user)
                }
            }
        }
    }
}

impl Workspace {
    pub(crate) fn launch(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        match request {
            Request::Saved(name) => {
                let mut matches = self.profiles.saved.iter().filter(|s| s.server.name == name);
                match (matches.next().map(|s| s.id), matches.next().is_some()) {
                    (None, _) => self.window_notice = Some(tr::launch_missing()),
                    (Some(_), true) => self.window_notice = Some(tr::launch_duplicate()),
                    (Some(id), false) => {
                        self.form.file_only = false;
                        self.form.via = JumpRoute::default();
                        self.choose_server(id, w, cx);
                    }
                }
            }
            Request::Address(profile) => {
                self.form.file_only = false;
                self.load_profile(&profile, w, cx);
                if profile.user.is_empty() {
                    self.form.user.update(cx, |field, cx| field.focus(w, cx));
                }
            }
        }
        cx.notify();
    }

    #[cfg(any(windows, test))]
    pub(crate) fn listen_for_launches(
        &self,
        mut rx: tokio::sync::mpsc::Receiver<Request>,
        cx: &mut Context<Self>,
    ) {
        let windows = self.windows.clone();
        cx.spawn(async move |_, cx| {
            while let Some(request) = rx.recv().await {
                let (done, wait) = tokio::sync::oneshot::channel();
                cx.update(|app| {
                    let peers = windows.all();
                    let active = app.active_window();
                    let target = peers
                        .iter()
                        .find(|p| Some(p.window) == active)
                        .or_else(|| peers.last());
                    if let Some(target) = target {
                        target.update(app, |this, _, cx| {
                            this.pending_launch = Some(Pending {
                                request,
                                _dismissed: done,
                            });
                            cx.notify();
                        });
                    }
                });
                let _ = wait.await;
            }
        })
        .detach();
    }

    fn launch_available(&self, w: &Window) -> bool {
        #[cfg(windows)]
        if self.form.vault_busy {
            return false;
        }
        self.commands_allowed()
            && self.commands.is_none()
            && !self.form.library.busy()
            && self.form.library.showing_form(w)
    }

    pub(in crate::workspace) fn launch_banner(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let launch = self
            .pending_launch
            .as_ref()
            .filter(|_| self.launch_available(w))?;
        let label = launch.request.caption();
        Some(
            row()
                .py_1()
                .px_3()
                .child(muted(cx).child(tr::launch_requested()))
                .child(
                    div()
                        .id("launch-address")
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .child(div().whitespace_nowrap().child(label)),
                )
                .child(
                    Button::new("launch-review")
                        .small()
                        .label(tr::launch_review())
                        .on_click(cx.listener(|this, _, w, cx| {
                            if this.launch_available(w)
                                && let Some(next) = this.pending_launch.take()
                            {
                                this.launch(next.request, w, cx);
                            }
                        })),
                )
                .child(
                    icon("launch-dismiss", IconName::Close, tr::close()).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.pending_launch = None;
                            cx.notify();
                        },
                    )),
                ),
        )
    }
}

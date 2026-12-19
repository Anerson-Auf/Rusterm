use super::*;
use rusterm_session::{
    SessionId,
    modem::{Direction, Job, Protocol, Request, Status},
};
use std::path::PathBuf;

pub(super) struct Dialog {
    id: SessionId,
    target: String,
    remote: Entity<InputState>,
    file: Option<PathBuf>,
    direction: Direction,
    protocol: Protocol,
    pending: bool,
    invalid: bool,
    job: Option<Job>,
    state: Option<Status>,
}

impl Dialog {
    fn running(&self) -> bool {
        matches!(self.state, Some(Status::Starting | Status::Running { .. }))
    }

    pub(super) fn page(&self, cx: &Context<Workspace>) -> Div {
        let idle = self.state.is_none() && !self.pending;
        let message = match self.state {
            Some(Status::Starting) => tr::modem_starting().into(),
            Some(Status::Running { done, total }) => {
                format!("{} / {}", files::pretty(done), files::pretty(total))
            }
            Some(Status::Finished) => tr::transfer_done().into(),
            Some(Status::Cancelled) => tr::transfer_cancelled().into(),
            Some(Status::Failed) => tr::modem_failed().into(),
            None if self.invalid => tr::modem_invalid().into(),
            None => String::new(),
        };
        column()
            .p_3()
            .gap_3()
            .flex_1()
            .max_w(px(720.))
            .child(div().text_size(px(18.)).child(self.target.clone()))
            .child(muted(cx).child(match self.protocol {
                Protocol::Zmodem => tr::modem_info(),
                Protocol::Trzsz => tr::trzsz_info(),
            }))
            .child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("modem-upload")
                            .small()
                            .label(tr::upload_file())
                            .when(self.direction == Direction::Upload, |b| b.primary())
                            .disabled(!idle)
                            .on_click(
                                cx.listener(|v, _, _, cx| v.switch_modem(Direction::Upload, cx)),
                            ),
                    )
                    .child(
                        Button::new("modem-download")
                            .small()
                            .label(tr::modem_download())
                            .when(self.direction == Direction::Download, |b| b.primary())
                            .disabled(!idle)
                            .on_click(
                                cx.listener(|v, _, _, cx| v.switch_modem(Direction::Download, cx)),
                            ),
                    ),
            )
            .child(muted(cx).child(tr::modem_remote()))
            .child(
                Input::new(&self.remote)
                    .id("modem-path")
                    .aria_label(tr::modem_remote())
                    .disabled(!idle),
            )
            .child(
                row()
                    .child(
                        Button::new("modem-file")
                            .small()
                            .label(tr::modem_local())
                            .disabled(!idle)
                            .on_click(cx.listener(|v, _, _, cx| v.choose_modem_file(cx))),
                    )
                    .when_some(self.file.as_ref(), |d, path| {
                        d.child(div().flex_1().min_w_0().child(path.display().to_string()))
                    }),
            )
            .child(muted(cx).child(message))
            .child(
                row()
                    .justify_end()
                    .child(
                        Button::new("modem-back")
                            .label(if self.running() {
                                tr::stop()
                            } else {
                                tr::close()
                            })
                            .disabled(self.pending)
                            .on_click(cx.listener(|v, _, w, cx| v.exit_modem(w, cx))),
                    )
                    .when(self.state.is_none(), |d| {
                        d.child(
                            Button::new("modem-send")
                                .primary()
                                .label(tr::transfer())
                                .disabled(!idle || self.file.is_none())
                                .on_click(cx.listener(|v, _, _, cx| v.start_modem(cx))),
                        )
                    }),
            )
    }
}

impl Workspace {
    pub(super) fn open_modem(
        &mut self,
        protocol: Protocol,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self
            .current()
            .filter(|t| t.shell_ready() && t.profile.is_some())
        else {
            return;
        };
        let remote = field(w, cx, tr::modem_remote());
        self.modem = Some(Dialog {
            id: t.session.id,
            target: t.label(),
            remote: remote.clone(),
            file: None,
            direction: Direction::Upload,
            protocol,
            pending: false,
            invalid: false,
            job: None,
            state: None,
        });
        remote.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn switch_modem(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if let Some(d) = self
            .modem
            .as_mut()
            .filter(|d| !d.pending && d.state.is_none() && d.direction != direction)
        {
            d.direction = direction;
            d.file = None;
            d.invalid = false;
            cx.notify();
        }
    }

    fn choose_modem_file(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self
            .modem
            .as_mut()
            .filter(|d| !d.pending && d.state.is_none())
        else {
            return;
        };
        d.pending = true;
        d.invalid = false;
        let selection: std::pin::Pin<Box<dyn Future<Output = Option<PathBuf>>>> = match d.direction
        {
            Direction::Upload => Box::pin(connect::pick_path(false, cx)),
            Direction::Download => {
                let dir = dirs::download_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default();
                let result = cx.prompt_for_new_path(&dir, Some("download.bin"));
                Box::pin(async move { result.await.ok()?.ok()? })
            }
        };
        cx.notify();
        cx.spawn(async move |view, cx| {
            let path = selection.await;
            let _ = view.update(cx, |v, cx| {
                if let Some(d) = v.modem.as_mut().filter(|d| d.pending) {
                    d.pending = false;
                    if let Some(path) = path {
                        d.file = Some(path);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_modem(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self
            .modem
            .as_mut()
            .filter(|d| !d.pending && d.state.is_none())
        else {
            return;
        };
        let Some(path) = d.file.clone() else { return };
        let id = d.id;
        let Some(req) = Request::new(d.protocol, d.direction, path, &d.remote.read(cx).value())
        else {
            d.invalid = true;
            cx.notify();
            return;
        };
        let Some(job) = self
            .tabs
            .iter()
            .find(|t| t.session.id == id && t.shell_ready())
            .and_then(|t| t.session.transfer_file(req))
        else {
            d.state = Some(Status::Failed);
            cx.notify();
            return;
        };
        let mut status = job.status.clone();
        d.state = Some(Status::Starting);
        d.job = Some(job);
        cx.notify();
        cx.spawn(async move |view, cx| {
            loop {
                let next = if status.changed().await.is_ok() {
                    *status.borrow_and_update()
                } else {
                    Status::Failed
                };
                let keep = view.update(cx, |v, cx| {
                    let Some(d) = v.modem.as_mut().filter(|d| d.id == id && d.running()) else {
                        return false;
                    };
                    d.state = Some(next);
                    cx.notify();
                    d.running()
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn exit_modem(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = &self.modem {
            if d.pending {
                return;
            }
            if d.running() {
                if let Some(job) = &d.job {
                    job.cancel();
                }
                return;
            }
        }
        self.modem = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

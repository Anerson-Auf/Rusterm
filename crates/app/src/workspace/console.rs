use super::*;
use rusterm_session::serial::{self, Config, FLOW, FRAMES};
use std::sync::Arc;

pub(super) struct Console {
    port: Entity<InputState>,
    speed: Entity<InputState>,
    frame: usize,
    flow: usize,
    retry: Option<usize>,
    ports: Arc<[String]>,
    notice: Option<&'static str>,
    pending: Option<Task<()>>,
    previous: Option<FocusHandle>,
}

impl Workspace {
    pub(super) fn serial_dialog(
        &mut self,
        options: Option<Config>,
        retry: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commands_allowed() {
            return;
        }
        let cfg = options.unwrap_or_else(|| Config {
            device: String::new(),
            baud: 115200,
            frame: 0,
            flow: 0,
        });
        let example = if cfg!(windows) {
            "COM3"
        } else {
            "/dev/ttyUSB0"
        };
        let port = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(example)
                .default_value(cfg.device)
        });
        let speed = cx.new(|cx| InputState::new(w, cx).default_value(cfg.baud.to_string()));
        self.console = Some(Console {
            port: port.clone(),
            speed,
            frame: cfg.frame,
            flow: cfg.flow,
            retry,
            ports: Arc::default(),
            notice: None,
            pending: None,
            previous: w.focused(cx),
        });
        port.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn discover(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.console.as_mut().filter(|s| s.pending.is_none()) else {
            return;
        };
        form.notice = None;
        form.pending = Some(cx.spawn(async move |view, cx| {
            let ports = cx
                .background_executor()
                .spawn(async move { serial::ports() })
                .await;
            let _ = view.update(cx, |v, cx| {
                let Some(form) = &mut v.console else { return };
                form.pending = None;
                match ports {
                    Ok(ports) => {
                        form.notice = ports.is_empty().then(tr::serial_none);
                        form.ports = ports.into();
                    }
                    Err(_) => {
                        form.ports = Arc::default();
                        form.notice = Some(tr::serial_error());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn close_console(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.console.take().and_then(|c| c.previous) {
            previous.focus(w, cx);
        }
        cx.notify();
    }

    fn start_console(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.console else {
            return;
        };
        let name = form.port.read(cx).value().trim().to_owned();
        let config = Config {
            device: if cfg!(windows) {
                name.to_ascii_uppercase()
            } else {
                name
            },
            baud: form
                .speed
                .read(cx)
                .value()
                .trim()
                .parse()
                .unwrap_or_default(),
            frame: form.frame,
            flow: form.flow,
        };
        if !config.valid() {
            form.notice = Some(tr::serial_invalid());
            cx.notify();
            return;
        }
        self.retry = form.retry;
        self.console = None;
        self.start(Target::Serial(config), w, cx);
    }
}

impl Console {
    pub(super) fn page(&self, cx: &Context<Workspace>) -> Div {
        let ports = self.ports.clone();
        let view = cx.entity();
        column()
            .flex_1()
            .gap_3()
            .p_3()
            .max_w(px(680.))
            .child(div().text_size(px(18.)).child(tr::serial_title()))
            .child(muted(cx).child(tr::serial_info()))
            .child(
                row()
                    .items_end()
                    .child(
                        column().flex_1().child(muted(cx).child(tr::port())).child(
                            Input::new(&self.port)
                                .id("serial-port")
                                .aria_label(tr::port()),
                        ),
                    )
                    .child(
                        column()
                            .w(px(118.))
                            .child(muted(cx).child(tr::serial_baud()))
                            .child(
                                Input::new(&self.speed)
                                    .id("serial-speed")
                                    .aria_label(tr::serial_baud()),
                            ),
                    )
                    .child(
                        Button::new("serial-list")
                            .label(tr::refresh())
                            .disabled(self.pending.is_some())
                            .on_click(cx.listener(|v, _, _, cx| v.discover(cx))),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(muted(cx).child(tr::serial_frame()))
                    .child(
                        Button::new("serial-mode")
                            .small()
                            .label(FRAMES[self.frame])
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(c) = &mut v.console {
                                    c.frame = (c.frame + 1) % FRAMES.len();
                                    cx.notify();
                                }
                            })),
                    )
                    .child(muted(cx).child(tr::serial_flow()))
                    .child(
                        Button::new("serial-flow")
                            .small()
                            .label(FLOW[self.flow])
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(c) = &mut v.console {
                                    c.flow = (c.flow + 1) % FLOW.len();
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .when_some(self.notice, |d, m| d.child(muted(cx).child(m)))
            .child(
                uniform_list("serial-ports", ports.len(), move |range, _, cx| {
                    view.update(cx, |_, cx| {
                        range
                            .map(|i| {
                                let name = ports[i].clone();
                                div().h(px(32.)).child(
                                    Button::new(("serial-device", i))
                                        .small()
                                        .label(name.clone())
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            if let Some(c) = &v.console {
                                                c.port.update(cx, |s, cx| {
                                                    s.set_value(name.clone(), w, cx)
                                                });
                                            }
                                        })),
                                )
                            })
                            .collect()
                    })
                })
                .flex_1()
                .min_h_0(),
            )
            .child(
                row()
                    .justify_end()
                    .child(
                        Button::new("serial-back")
                            .label(tr::cancel())
                            .on_click(cx.listener(|v, _, w, cx| v.close_console(w, cx))),
                    )
                    .child(
                        Button::new("serial-connect")
                            .primary()
                            .label(tr::connect())
                            .on_click(cx.listener(|v, _, w, cx| v.start_console(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;

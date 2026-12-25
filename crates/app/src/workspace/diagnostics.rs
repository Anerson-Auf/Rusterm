use super::*;
use gpui_kit::base::TestSupportExt as _;
use rusterm_session::Progress;
use rusterm_session::monitor::Monitor;

mod linux;

#[cfg(test)]
mod tests;

#[derive(Default)]
struct Timings {
    micros: Vec<u64>,
    next: usize,
}

impl Timings {
    const WINDOW: usize = 120;
    fn record(&mut self, elapsed: Duration) {
        let t = elapsed.as_micros() as u64;
        if self.micros.is_empty() {
            self.micros.reserve_exact(Self::WINDOW);
        }
        if self.micros.len() < Self::WINDOW {
            self.micros.push(t);
        } else {
            self.micros[self.next] = t;
        }
        self.next = (self.next + 1) % Self::WINDOW;
    }
    fn p95(&self) -> Option<u64> {
        let mut sample = self.micros.clone();
        let rank = (sample.len() * 95).div_ceil(100).checked_sub(1)?;
        Some(*sample.select_nth_unstable(rank).1)
    }
}

#[derive(Default)]
pub(super) struct Metrics {
    output: u64,
    parser: Timings,
    paint: Timings,
}

impl Metrics {
    pub(super) fn parsed(&mut self, bytes: u64, elapsed: Duration) {
        self.output = self.output.saturating_add(bytes);
        self.parser.record(elapsed);
    }
    pub(super) fn painted(&mut self, elapsed: Duration) {
        self.paint.record(elapsed);
    }
}

pub(super) struct Panel {
    previous: Option<FocusHandle>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    _refresh: Task<()>,
    _visibility: Subscription,
    monitor: Option<Monitor>,
    show_devices: bool,
}

impl Panel {
    fn select(&mut self, id: usize) {
        if self.selected != Some(id) {
            self.monitor = None;
            self.show_devices = false;
            self.selected = Some(id);
        }
    }
}

impl Workspace {
    pub(super) fn open_diagnostics(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() {
            return;
        }
        self.language.open = false;
        let scroll = UniformListScrollHandle::new();
        let selected = self.active.or_else(|| self.tabs.first().map(|t| t.id));
        if let Some(i) = self.tabs.iter().position(|t| Some(t.id) == selected) {
            scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        let refresh = cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let visibility = cx.observe_window_visibility(w, |this, visibility, _, cx| {
            if !visibility.is_visible()
                && let Some(panel) = &mut this.diagnostics
                && panel.monitor.take().is_some()
            {
                cx.notify();
            }
        });
        self.diagnostics = Some(Panel {
            previous: w.focused(cx),
            selected,
            scroll,
            _refresh: refresh,
            _visibility: visibility,
            monitor: None,
            show_devices: false,
        });
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn close_diagnostics(&mut self, activate: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.diagnostics.take() else {
            return;
        };
        if let Some(id) = panel
            .selected
            .filter(|id| activate && self.tabs.iter().any(|t| t.id == *id))
        {
            self.switch(Some(id), w, cx);
        } else if let Some(handle) = panel.previous {
            handle.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn diagnostic_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.diagnostics else {
            return;
        };
        let index = self
            .tabs
            .iter()
            .position(|t| Some(t.id) == panel.selected)
            .unwrap_or_default();
        let step = match event.keystroke.key.as_str() {
            "escape" => {
                self.close_diagnostics(false, w, cx);
                None
            }
            "enter" => {
                self.close_diagnostics(true, w, cx);
                None
            }
            "up" => Some(-1),
            "down" => Some(1),
            "pageup" => Some(-6),
            "pagedown" => Some(6),
            "home" => Some(isize::MIN),
            "end" => Some(isize::MAX),
            _ => None,
        };
        if let Some(step) = step
            && let Some(panel) = &mut self.diagnostics
            && !self.tabs.is_empty()
        {
            let index = index.saturating_add_signed(step).min(self.tabs.len() - 1);
            panel.select(self.tabs[index].id);
            panel.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(super) fn diagnostic_page(&self, panel: &Panel, cx: &Context<Self>) -> Div {
        let selected = self.tabs.iter().find(|t| Some(t.id) == panel.selected);
        let ready = self.tabs.iter().filter(|t| t.state.ready()).count();
        let theme = colors(cx);
        let mut page = column()
            .flex_1()
            .min_h_0()
            .p_3()
            .gap_2()
            .track_focus(&self.focus)
            .child(
                row()
                    .flex_shrink_0()
                    .child(div().min_w_0().truncate().child(tr::diagnostics()))
                    .child(
                        muted(cx)
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(tr::diag_count(ready, self.tabs.len())),
                    )
                    .child(
                        icon("close-diagnostics", IconName::Close, tr::close()).on_click(
                            cx.listener(|this, _, w, cx| this.close_diagnostics(false, w, cx)),
                        ),
                    ),
            );
        if self.tabs.is_empty() {
            return page.child(muted(cx).p_3().child(tr::diag_empty()));
        }
        let view = cx.entity();
        let list = uniform_list("diagnostic-tabs", self.tabs.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                let selected = this.diagnostics.as_ref().and_then(|p| p.selected);
                range
                    .filter_map(|index| {
                        let tab = this.tabs.get(index)?;
                        let id = tab.id;
                        let name = tr::diag_tab(index + 1);
                        let status = tab.state.label();
                        let protocol = if tab.file_only {
                            "SFTP"
                        } else if tab.profile.is_some() {
                            "SSH"
                        } else {
                            "PTY"
                        };
                        Some(
                            column()
                                .id(("diagnostic-tab", id))
                                .h(px(50.))
                                .justify_center()
                                .rounded_md()
                                .role(Role::Button)
                                .aria_selected(Some(id) == selected)
                                .aria_label(format!("{name} {protocol} {status}"))
                                .px_2()
                                .cursor_pointer()
                                .when(Some(id) == selected, |d| d.bg(rgb(theme.selection)))
                                .hover(|d| d.bg(rgb(theme.hover)))
                                .child(
                                    row()
                                        .child(div().flex_1().min_w_0().truncate().child(name))
                                        .child(muted(cx).child(protocol)),
                                )
                                .child(muted(cx).truncate().child(status))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(panel) = &mut this.diagnostics {
                                        panel.select(id);
                                        cx.notify();
                                    }
                                }))
                                .test_support(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&panel.scroll)
        .flex_1()
        .min_h_0();
        let body = row()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .gap_3()
            .child(column().w(relative(0.33)).max_w(px(280.)).child(list))
            .when_some(selected, |area, tab| area.child(details(tab, panel, cx)));
        page = page.child(body);
        page.child(
            row()
                .flex_shrink_0()
                .child(
                    muted(cx)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(tr::diag_help()),
                )
                .child(
                    Button::new("activate-diagnostic-tab")
                        .small()
                        .primary()
                        .disabled(selected.is_none())
                        .label(tr::switch_tab())
                        .on_click(
                            cx.listener(|this, _, w, cx| this.close_diagnostics(true, w, cx)),
                        ),
                ),
        )
    }
}

fn details(tab: &Tab, panel: &Panel, cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let theme = colors(cx);
    let input = tab.session.input_stats();
    let grid = tab.screen.size();
    let metrics = &tab.metrics;
    let micros = |time: Option<u64>| {
        time.map(tr::diag_micros)
            .unwrap_or_else(|| tr::diag_no_sample().into())
    };
    let transfer = match tab.files.progress {
        Some(Progress::Waiting) => tr::waiting_for_slot().to_owned(),
        Some(Progress::Paused { done, total }) => {
            tr::paused_at(files::pretty(done), files::pretty(total))
        }
        Some(Progress::Running { done, total, .. }) => {
            format!("{} / {}", files::pretty(done), files::pretty(total))
        }
        None if tab.files.transferring() => tr::transfer().into(),
        None => tr::diag_idle().into(),
    };
    let item = |id: &'static str, label: &'static str, value: String| {
        row()
            .id(id)
            .role(Role::Status)
            .aria_label(format!("{label} {value}"))
            .h(px(32.))
            .flex_shrink_0()
            .child(muted(cx).min_w_0().flex_1().truncate().child(label))
            .child(div().min_w_0().truncate().child(value))
            .test_support()
    };
    column()
        .id("diagnostic-details")
        .p_3()
        .flex_1()
        .min_w_0()
        .rounded_md()
        .bg(rgb(theme.palette.panel))
        .overflow_y_scroll()
        .when(tab.profile.is_some() && tab.shell_ready(), |d| {
            d.child(linux::section(tab, panel, cx))
        })
        .when(tab.profile.is_some(), |d| {
            let latency = tab
                .session
                .latency()
                .filter(|_| tab.state.ready())
                .map(status::latency_text)
                .unwrap_or_else(|| tr::diag_no_sample().into());
            d.child(item("diagnostic-rtt", tr::diag_network(), latency))
                .child(item("diagnostic-transfer", "SFTP", transfer))
                .child(item(
                    "diagnostic-tunnels",
                    tr::tunnels(),
                    tab.tunnels.active().to_string(),
                ))
        })
        .child(item(
            "diagnostic-pending",
            tr::diag_pending(),
            tr::bytes(input.pending_bytes as u64),
        ))
        .child(item(
            "diagnostic-peak",
            tr::diag_peak(),
            tr::bytes(input.peak_bytes as u64),
        ))
        .child(item(
            "diagnostic-dropped",
            tr::diag_dropped(),
            tr::bytes(input.discarded_bytes as u64),
        ))
        .child(item(
            "diagnostic-wait",
            tr::diag_latency(),
            micros(input.wait_p95_us),
        ))
        .child(item(
            "diagnostic-output",
            tr::diag_output(),
            files::pretty(metrics.output),
        ))
        .child(item(
            "diagnostic-parse",
            tr::diag_parser(),
            micros(metrics.parser.p95()),
        ))
        .child(item(
            "diagnostic-paint",
            tr::diag_paint(),
            micros(metrics.paint.p95()),
        ))
        .child(item(
            "diagnostic-grid",
            tr::diag_grid(),
            format!("{} × {}", grid.cols, grid.rows),
        ))
        .when_some(tab.state_message(&tab.state), |d, message| {
            d.child(div().pt_2().text_color(rgb(theme.error)).child(message))
        })
}

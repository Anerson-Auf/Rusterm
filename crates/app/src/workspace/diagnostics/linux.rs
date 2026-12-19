use super::*;
use rusterm_session::monitor::{Detail, Reading, Usage};

fn metric(
    id: &'static str,
    label: &'static str,
    value: String,
    percent: Option<u8>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = colors(cx);
    let high = percent.is_some_and(|p| p >= 90);
    let color = if high {
        theme.error
    } else {
        theme.palette.accent
    };
    let text = if high {
        format!("{value}  {}", tr::monitor_high())
    } else {
        value
    };
    column()
        .id(id)
        .role(Role::Status)
        .aria_label(format!("{label} {text}"))
        .flex_shrink_0()
        .py_1()
        .gap_1()
        .child(
            row()
                .child(muted(cx).min_w_0().flex_1().truncate().child(label))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(high, |v| v.text_color(rgb(color)))
                        .child(text),
                ),
        )
        .when_some(percent, |d, p| {
            d.child(
                div()
                    .h(px(3.))
                    .w_full()
                    .rounded_sm()
                    .bg(rgb(theme.border))
                    .child(
                        div()
                            .h_full()
                            .rounded_sm()
                            .bg(rgb(color))
                            .w(relative(f32::from(p) / 100.)),
                    ),
            )
        })
        .test_support()
}

fn history(
    id: &'static str,
    label: &'static str,
    samples: &[rusterm_session::monitor::Load],
    value: fn(&rusterm_session::monitor::Load) -> Option<u8>,
    cx: &App,
) -> impl IntoElement + use<> {
    use rusterm_session::monitor::SAMPLES;
    let peak = samples
        .iter()
        .filter_map(&value)
        .max()
        .map(|n| tr::monitor_peak(n as usize))
        .unwrap_or_else(|| tr::diag_no_sample().into());
    let theme = colors(cx);
    column()
        .id(id)
        .flex_1()
        .min_w_0()
        .gap_1()
        .role(Role::Status)
        .aria_label(format!("{label}  {peak}"))
        .child(muted(cx).truncate().child(format!("{label}  {peak}")))
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(1.))
                .h(px(32.))
                .w_full()
                .children((0..SAMPLES).map(|i| {
                    let percent = i
                        .checked_sub(SAMPLES - samples.len())
                        .and_then(|n| value(&samples[n]));
                    let color = match percent {
                        Some(90..) => theme.error,
                        Some(_) => theme.palette.accent,
                        None => theme.border,
                    };
                    div()
                        .flex_1()
                        .h(px((f32::from(percent.unwrap_or_default()) * 0.32).max(1.)))
                        .bg(rgb(color))
                })),
        )
        .test_support()
}

pub(super) fn section(
    tab: &Tab,
    panel: &Panel,
    cx: &Context<Workspace>,
) -> impl IntoElement + use<> {
    let session = tab.session.id;
    let selected = tab.id;
    let reading = panel
        .monitor
        .as_ref()
        .filter(|m| m.session == session)
        .map(Monitor::reading);
    let running = matches!(reading, Some(Reading::Live(_) | Reading::Waiting));
    let button = Button::new("linux-monitor")
        .small()
        .aria_selected(running)
        .label(if running {
            tr::monitor_stop()
        } else {
            tr::monitor_linux()
        })
        .on_click(cx.listener(move |this, _, w, cx| {
            let Some(panel) = &mut this.diagnostics else {
                return;
            };
            if panel.selected != Some(selected) {
                return;
            }
            panel.monitor = None;
            panel.show_devices = false;
            if !running
                && w.is_visible()
                && let Some(tab) = this
                    .tabs
                    .iter()
                    .find(|t| t.id == selected && t.session.id == session && t.shell_ready())
            {
                panel.monitor = tab.session.monitor_linux();
            }
            cx.notify();
        }));
    let processes = panel.monitor.as_ref().is_some_and(|m| m.include_processes);
    let processes_button = Button::new("monitor-processes")
        .small()
        .label(tr::monitor_processes())
        .aria_selected(processes)
        .when(processes, |b| b.primary())
        .on_click(cx.listener(move |this, _, w, cx| {
            let Some(panel) = &mut this.diagnostics else {
                return;
            };
            if panel.selected != Some(selected) || !w.is_visible() {
                return;
            }
            if let Some(tab) = this
                .tabs
                .iter()
                .find(|t| t.id == selected && t.session.id == session && t.shell_ready())
            {
                panel.monitor = None;
                panel.monitor = tab.session.monitor_linux_with_processes(!processes);
                cx.notify();
            }
        }));
    let show_devices = panel.show_devices;
    let panel = column()
        .flex_shrink_0()
        .gap_1()
        .pb_2()
        .border_b_1()
        .border_color(rgb(colors(cx).border))
        .child(
            row()
                .flex_wrap()
                .gap_1()
                .child(button)
                .when(running, |row| row.child(processes_button)),
        );
    let stats = match reading {
        None => return panel.child(muted(cx).child(tr::monitor_note())),
        Some(Reading::Unavailable) => {
            return panel.child(muted(cx).child(tr::monitor_unavailable()));
        }
        Some(Reading::Waiting) => return panel.child(muted(cx).child(tr::monitor_pending())),
        Some(Reading::Live(stats)) => stats,
    };
    let capacity = |u: Usage| {
        format!(
            "{} / {}  {}%",
            files::pretty(u.used),
            files::pretty(u.total),
            u.percent()
        )
    };
    let rate = |n: Option<u64>| {
        n.map(|n| tr::per_second(&files::pretty(n)))
            .unwrap_or_else(|| tr::diag_no_sample().into())
    };
    panel
        .when_some(stats.uptime, |d, seconds| {
            d.child(metric(
                "monitor-uptime",
                tr::monitor_uptime(),
                format!(
                    "{} {:02}:{:02}:{:02}",
                    tr::monitor_days(seconds / 86400),
                    seconds / 3600 % 24,
                    seconds / 60 % 60,
                    seconds % 60
                ),
                None,
                cx,
            ))
        })
        .child(metric(
            "monitor-cpu",
            "CPU",
            stats
                .cpu
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| tr::diag_no_sample().into()),
            stats.cpu,
            cx,
        ))
        .child(metric(
            "monitor-ram",
            tr::monitor_ram(),
            capacity(stats.memory),
            Some(stats.memory.percent()),
            cx,
        ))
        .child(
            row()
                .gap_3()
                .flex_shrink_0()
                .child(history(
                    "monitor-cpu-history",
                    "CPU",
                    &stats.history,
                    |s| s.cpu,
                    cx,
                ))
                .child(history(
                    "monitor-ram-history",
                    tr::monitor_ram(),
                    &stats.history,
                    |s| Some(s.memory),
                    cx,
                )),
        )
        .child(metric(
            "monitor-disk",
            tr::monitor_disk(),
            capacity(stats.root),
            Some(stats.root.percent()),
            cx,
        ))
        .child(metric(
            "monitor-rx",
            tr::monitor_rx(),
            rate(stats.network.map(|p| p.0)),
            None,
            cx,
        ))
        .child(metric(
            "monitor-tx",
            tr::monitor_tx(),
            rate(stats.network.map(|p| p.1)),
            None,
            cx,
        ))
        .when(processes, |d| {
            let items = stats.processes.clone();
            let count = items.len();
            if count == 0 {
                return d.child(muted(cx).child(tr::monitor_ps_empty()));
            }
            d.child(muted(cx).child(tr::monitor_ps_fields())).child(
                uniform_list("monitor-process-list", count, move |range, _, cx| {
                    items[range]
                        .iter()
                        .map(|p| {
                            let name = format!("{}  {}", p.pid, p.name);
                            let usage = format!("{}%  {}", p.cpu, files::pretty(p.rss));
                            row()
                                .id(("monitor-process", p.pid as usize))
                                .h(px(26.))
                                .role(Role::Status)
                                .aria_label(format!("{name}  {usage}"))
                                .child(muted(cx).flex_1().min_w_0().truncate().child(name))
                                .child(div().truncate().child(usage))
                                .test_support()
                        })
                        .collect()
                })
                .h(px(26. * count.min(5) as f32))
                .flex_shrink_0(),
            )
        })
        .when(!stats.details.is_empty(), |d| {
            d.child(
                Button::new("monitor-devices")
                    .small()
                    .label(tr::monitor_devices())
                    .aria_selected(show_devices)
                    .when(show_devices, |b| b.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(panel) = &mut this.diagnostics
                            && panel.monitor.as_ref().is_some_and(|m| m.session == session)
                        {
                            panel.show_devices = !panel.show_devices;
                            cx.notify();
                        }
                    })),
            )
        })
        .when(show_devices && !stats.details.is_empty(), |d| {
            let items = stats.details.clone();
            let count = items.len();
            d.child(
                uniform_list("monitor-devices-list", count, move |range, _, cx| {
                    items[range]
                        .iter()
                        .map(|entry| {
                            let (name, value) = match entry {
                                Detail::Mount(name, u) => (name, capacity(*u)),
                                Detail::Interface(name, pair) => (
                                    name,
                                    format!(
                                        "↓ {}  ↑ {}",
                                        rate(pair.map(|p| p.0)),
                                        rate(pair.map(|p| p.1))
                                    ),
                                ),
                            };
                            row()
                                .id(SharedString::from(format!("monitor-device-{name}")))
                                .role(Role::Status)
                                .aria_label(format!("{name}  {value}"))
                                .h(px(26.))
                                .child(muted(cx).min_w_0().flex_1().truncate().child(name.clone()))
                                .child(div().truncate().child(value))
                                .test_support()
                        })
                        .collect()
                })
                .h(px(26. * count.min(5) as f32))
                .flex_shrink_0(),
            )
        })
}

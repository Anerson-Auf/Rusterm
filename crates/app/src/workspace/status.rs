use super::*;
use gpui_kit::base::TestSupportExt as _;

pub(super) fn latency_text(value: Duration) -> String {
    if value < Duration::from_millis(1) {
        tr::rtt("<1")
    } else {
        tr::rtt(&value.as_millis().to_string())
    }
}

impl Workspace {
    pub(super) fn watch_latency(&self, tab: &Tab, cx: &mut Context<Self>) {
        if tab.profile.is_none() || tab.options.keepalive == 0 {
            return;
        }
        let attempt = tab.session.id;
        let route = tab.route.clone();
        let mut latency = tab.session.watch_latency();
        cx.spawn(async move |_, cx| {
            while latency.changed().await.is_ok() {
                let (view, _) = route.owner();
                if view
                    .update(cx, |this, cx| {
                        if this
                            .current()
                            .is_some_and(|tab| tab.session.id == attempt && tab.state.ready())
                        {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn session_status(&self, tab: &Tab, wide: bool, cx: &Context<Self>) -> Div {
        let grid = tab.screen.size();
        let protocol = if tab.file_only {
            "SFTP"
        } else if tab.options.tmux.is_some() {
            "SSH / tmux"
        } else if tab.profile.is_some() {
            "SSH"
        } else {
            "PTY"
        };
        let label = tab.state.label();
        let ready = self.tabs.iter().filter(|t| t.state.ready()).count();
        let count = tr::online_count(ready, self.tabs.len());
        let grid_label = format!("{} × {}", grid.cols, grid.rows);
        let theme = colors(cx);
        let measured = tab
            .session
            .latency()
            .filter(|_| tab.state.ready())
            .map(latency_text);
        row()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                Icon::new(if tab.state.ready() {
                    IconName::CircleCheck
                } else {
                    IconName::CircleAlert
                })
                .small(),
            )
            .child(
                div()
                    .id("status-connection")
                    .role(Role::Status)
                    .aria_label(format!("{label} {protocol}, {count}"))
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if tab.state.ready() {
                        theme.palette.accent
                    } else {
                        theme.muted
                    }))
                    .child(label)
                    .test_support(),
            )
            .child(protocol)
            .when(!tab.file_only, |row| {
                row.child("UTF-8").child(
                    div()
                        .id("status-grid")
                        .aria_label(grid_label.clone())
                        .flex_shrink_0()
                        .child(grid_label)
                        .test_support(),
                )
            })
            .when_some(measured, |row, text| {
                row.child(
                    div()
                        .id("status-rtt")
                        .aria_label(text.clone())
                        .flex_shrink_0()
                        .text_color(rgb(theme.palette.text))
                        .child(text)
                        .test_support(),
                )
            })
            .when(
                tab.profile.is_some()
                    && tab.shell_ready()
                    && self.commands.is_none()
                    && self.commands_allowed(),
                |row| row.child(self.tunnel_button(tab, wide, cx)),
            )
            .when(wide, |row| {
                row.child(
                    div()
                        .id("status-count")
                        .aria_label(count.clone())
                        .child(count)
                        .test_support(),
                )
                .child(div().flex_1().min_w_0().truncate().child(tab.label()))
            })
    }
}

use super::*;

impl Workspace {
    pub(in crate::workspace) fn separate_sftp(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current().filter(|t| t.shell_ready()) else {
            return;
        };
        let Some(profile) = tab.profile.clone() else {
            return;
        };
        let via = tab.options.via.clone();
        let server = tab.server_id;
        self.load_profile(&profile, w, cx);
        self.form.via = JumpRoute::saved(via);
        self.restore_server(server, &profile);
        self.form.file_only = true;
        cx.notify();
    }

    pub(super) fn connection_modes(&self, cx: &Context<Self>) -> Div {
        row().gap_1().children(
            [
                (
                    "login-shell",
                    false,
                    tr::ssh_connection(),
                    IconName::SquareTerminal,
                ),
                ("login-sftp", true, tr::sftp_only(), IconName::FolderOpen),
            ]
            .map(|(id, files, label, icon)| {
                let active = self.form.file_only == files;
                Button::new(id)
                    .small()
                    .icon(icon)
                    .label(label)
                    .aria_selected(active)
                    .when(active, |b| b.primary())
                    .when(!active, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        #[cfg(windows)]
                        if files {
                            this.form.remember = false;
                        }
                        this.form.file_only = files;
                        this.form.error = None;
                        cx.notify();
                    }))
            }),
        )
    }
}

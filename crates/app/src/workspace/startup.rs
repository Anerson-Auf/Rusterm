mod portable;
use super::*;
use rusterm_session::layout::{self, Layout};

#[derive(Clone, Copy)]
enum Notice {
    Confirm(bool),
    Saving,
    Saved,
    Cleared,
    Restored,
    Invalid,
    Failed,
}

#[derive(Default)]
pub(super) struct Startup {
    pub present: bool,
    notice: Option<Notice>,
}

impl Startup {
    pub fn busy(&self) -> bool {
        matches!(self.notice, Some(Notice::Saving))
    }
}

impl Workspace {
    pub(super) fn capture_layout(&self) -> Option<Layout> {
        if self.tabs.is_empty()
            || self.tabs.len() > 100
            || self.tabs.iter().any(|t| t.session.serial.is_some())
        {
            return None;
        }
        Some(Layout {
            tabs: self
                .tabs
                .iter()
                .map(|tab| match &tab.profile {
                    None => layout::Tab::Local,
                    Some(profile) => {
                        let (view, width) = tab.restore_files.unwrap_or_else(|| {
                            (
                                tab.files.layout,
                                tab.files
                                    .restored_split
                                    .unwrap_or_else(|| self.file_layout.split()),
                            )
                        });
                        layout::Tab::ssh(
                            profile,
                            tab.server_id,
                            view,
                            width,
                            tab.options.via.clone(),
                            tab.file_only,
                        )
                    }
                })
                .collect(),
            active: self.tabs.iter().position(|tab| self.active == Some(tab.id)),
            pinned: self.strip.pinned,
            groups: self.panes.snapshot(&self.tabs)?,
        })
    }

    pub(super) fn restore_startup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(result) = self.profiles.startup.take() else {
            return;
        };
        self.startup.present = true;
        let Ok(layout) = result else {
            self.startup.notice = Some(Notice::Invalid);
            return;
        };
        self.restore_layout(layout, w, cx);
    }

    pub(super) fn restore_layout(&mut self, layout: Layout, w: &mut Window, cx: &mut Context<Self>) {
        for saved in layout.tabs {
            let id = self.next_id;
            self.next_id += 1;
            let mut tab = Tab::new(id, None, Session::dormant(), SessionState::Restored, w, cx);
            if let layout::Tab::Ssh {
                host,
                port,
                user,
                server,
                via,
                files,
                width,
                file_only,
            } = saved
            {
                let mut profile = Profile {
                    host,
                    port,
                    user,
                    key: None,
                };
                if let Some(entry) = self.profiles.saved.iter().find(|entry| {
                    let p = &entry.server.profile;
                    Some(entry.id) == server
                        && entry.server.options.via == via
                        && p.host == profile.host
                        && p.port == profile.port
                        && p.user == profile.user
                }) {
                    profile.key = entry.server.profile.key.clone();
                    tab.server_id = Some(entry.id);
                    tab.options = entry.server.options.clone();
                }
                tab.options.via = via;
                tab.profile = Some(profile);
                tab.file_only = file_only;
                tab.restore_files = Some((
                    if file_only {
                        files::Layout::Files
                    } else {
                        files
                    },
                    width,
                ));
            }
            self.tabs.push(tab);
        }
        self.panes = panes::Groups::restore(layout.groups);
        self.strip.pinned = layout.pinned;
        self.startup.notice = Some(Notice::Restored);
        self.switch(layout.active, w, cx);
    }

    pub(super) fn request_layout(&mut self, save: bool, cx: &mut Context<Self>) {
        if !self.startup.busy() {
            self.startup.notice = Some(Notice::Confirm(save));
            cx.notify();
        }
    }

    fn confirm_layout(&mut self, cx: &mut Context<Self>) {
        let Some(Notice::Confirm(save)) = self.startup.notice else {
            return;
        };
        let payload = if save {
            let Some(layout) = self.capture_layout() else {
                self.startup.notice = Some(Notice::Invalid);
                cx.notify();
                return;
            };
            Some(layout)
        } else {
            None
        };
        self.startup.notice = Some(if self.store.startup(payload) {
            Notice::Saving
        } else {
            Notice::Failed
        });
        cx.notify();
    }

    pub(super) fn finish_layout(&mut self, result: anyhow::Result<bool>, cx: &mut Context<Self>) {
        self.startup.notice = Some(match result {
            Ok(present) => {
                self.startup.present = present;
                if present {
                    Notice::Saved
                } else {
                    Notice::Cleared
                }
            }
            Err(_) => Notice::Failed,
        });
        cx.notify();
    }

    pub(super) fn layout_notice(&self, cx: &Context<Self>) -> Option<Div> {
        let notice = self.startup.notice?;
        let label = match notice {
            Notice::Confirm(true) => tr::startup_confirm(),
            Notice::Confirm(false) => tr::startup_remove(),
            Notice::Saving => tr::saving(),
            Notice::Saved => tr::layout_saved(),
            Notice::Cleared => tr::layout_forgotten(),
            Notice::Restored => tr::layout_restored(),
            Notice::Invalid => tr::bad_layout(),
            Notice::Failed => tr::layout_error(),
        };
        let theme = colors(cx);
        let color = if matches!(notice, Notice::Invalid | Notice::Failed) {
            theme.error
        } else {
            theme.palette.text
        };
        Some(
            row()
                .flex_shrink_0()
                .bg(rgb(theme.palette.panel))
                .px_3()
                .py_1()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(rgb(color))
                        .child(label),
                )
                .when(!self.startup.busy(), |row| {
                    row.child(
                        icon("dismiss-layout", IconName::Close, tr::close()).on_click(cx.listener(
                            |this, _, _, cx| {
                                if !this.startup.busy() {
                                    this.startup.notice = None;
                                    cx.notify();
                                }
                            },
                        )),
                    )
                })
                .when(matches!(notice, Notice::Confirm(_)), |row| {
                    row.child(
                        Button::new("confirm-layout")
                            .small()
                            .primary()
                            .label(if matches!(notice, Notice::Confirm(true)) {
                                tr::save()
                            } else {
                                tr::clear_layout()
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_layout(cx))),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests;

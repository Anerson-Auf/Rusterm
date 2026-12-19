use super::*;
#[cfg(test)]
mod tests;
use crate::workspace::terminal::Report;

#[derive(Default)]
pub(super) struct TerminalFolder {
    pub path: Option<String>,
    pub follow: bool,
    queued: bool,
}

impl Browser {
    pub(in crate::workspace) fn has_terminal_path(&self) -> bool {
        self.terminal.path.is_some()
    }

    pub(in crate::workspace) fn following(&self) -> bool {
        self.terminal.follow
    }

    pub(super) fn pause_follow(&mut self) {
        self.terminal.follow = false;
        self.terminal.queued = false;
    }

    fn can_follow(&self) -> bool {
        !self.editing() && !self.busy() && self.selected_remote.is_empty()
    }
}

impl Tab {
    pub(in crate::workspace) fn report_directory(&mut self, report: Report, active: bool) {
        let files = &mut self.files;
        files.terminal.path = report.path;
        if report.pause || !active || !self.state.ready() || files.layout == Layout::Terminal {
            files.pause_follow();
        } else if files.following() {
            if files.reading {
                files.terminal.queued = true;
            } else if files.can_follow() {
                self.visit_report(true);
            } else {
                files.pause_follow();
            }
        }
    }

    pub(in crate::workspace) fn finish_follow(&mut self) {
        if std::mem::take(&mut self.files.terminal.queued) && self.files.following() {
            if self.files.can_follow() {
                self.visit_report(true);
            } else {
                self.files.pause_follow();
            }
        }
    }

    fn visit_report(&mut self, follow: bool) {
        let Some(path) = self.files.terminal.path.clone() else {
            return;
        };
        if self
            .files
            .list
            .as_ref()
            .is_none_or(|current| current.path != path)
        {
            self.request(path, FileAction::List);
            if self.files.pending.is_none() {
                return;
            }
        }
        self.files.terminal.follow = follow;
    }
}

impl Workspace {
    pub(in crate::workspace) fn terminal_folder(
        &mut self,
        toggle: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .current_mut()
            .filter(|t| t.shell_ready() && t.profile.is_some())
        else {
            return;
        };
        if toggle && tab.files.following() {
            tab.files.pause_follow();
        } else {
            if !tab.files.has_terminal_path() || !tab.files.can_follow() {
                return;
            }
            tab.visit_report(toggle);
            if tab.files.layout == Layout::Terminal {
                self.set_layout(Layout::Together, w, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn follow_button(&self, tab: &Tab, cx: &Context<Self>) -> Option<Button> {
        if !tab.shell_ready() || !tab.files.has_terminal_path() {
            return None;
        }
        let active = tab.files.following();
        let label = if active {
            tr::stop_follow()
        } else {
            tr::follow_terminal()
        };
        let id = tab.session.id;
        Some(
            icon("follow-terminal", IconName::SquareTerminal, label)
                .aria_selected(active)
                .when(active, |b| {
                    b.bg(rgb(colors(cx).selection))
                        .text_color(rgb(colors(cx).palette.accent))
                })
                .disabled(!active && !tab.files.can_follow())
                .on_click(cx.listener(move |this, _, w, cx| {
                    if this.current().is_some_and(|t| t.session.id == id) {
                        this.terminal_folder(true, w, cx);
                    }
                })),
        )
    }
}

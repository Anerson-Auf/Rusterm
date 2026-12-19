use super::*;
use gpui_kit::component::input::TextareaState;
use rusterm_session::{
    SessionId,
    broadcast::{Command, MAX_TARGETS},
};

#[cfg(test)]
mod tests;
mod view;

struct Recipient {
    id: SessionId,
    tab: usize,
    destination: SharedString,
    route: String,
    selected: bool,
}

impl Recipient {
    fn from_tab(t: &Tab) -> Option<Self> {
        let p = t.profile.as_ref().filter(|_| t.shell_ready())?;
        let destination = format!("#{}   {}@{}", t.id, p.user, p.endpoint());
        let route = t
            .options
            .via
            .iter()
            .map(|h| h.label())
            .collect::<Vec<_>>()
            .join(" → ");
        if destination.chars().chain(route.chars()).any(|c| {
            c.is_control()
                || matches!(c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' |
                    '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        }) {
            return None;
        }
        Some(Self {
            id: t.session.id,
            tab: t.id,
            destination: destination.into(),
            route,
            selected: false,
        })
    }

    fn label(&self) -> SharedString {
        if self.route.is_empty() {
            self.destination.clone()
        } else {
            format!("{}   {} {}", self.destination, tr::jump_via(), self.route).into()
        }
    }

    fn session<'a>(&self, tabs: &'a [Tab]) -> Option<&'a Session> {
        tabs.iter()
            .find(|t| {
                t.session.id == self.id
                    && t.id == self.tab
                    && t.shell_ready()
                    && t.profile.is_some()
            })
            .map(|t| &t.session)
    }
}

enum Step {
    Choose,
    Review {
        line: Command,
        display: Entity<TextareaState>,
        recipients: Vec<usize>,
    },
    Queued,
}

pub(super) struct Composer {
    tabs: Vec<Recipient>,
    previous: Option<FocusHandle>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    cursor: usize,
    text: Entity<TextareaState>,
    step: Step,
    message: Option<&'static str>,
}

impl Composer {
    fn count(&self) -> usize {
        self.tabs.iter().filter(|t| t.selected).count()
    }
    fn toggle(&mut self, i: usize) {
        if !matches!(self.step, Step::Choose) || i >= self.tabs.len() {
            return;
        }
        self.cursor = i;
        if !self.tabs[i].selected && self.count() >= MAX_TARGETS {
            self.message = Some(tr::broadcast_select());
        } else {
            self.tabs[i].selected = !self.tabs[i].selected;
            self.message = None;
        }
    }
}

impl Workspace {
    pub(super) fn open_broadcast(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() || self.commands.is_some() {
            return;
        }
        let tabs: Vec<_> = self.tabs.iter().filter_map(Recipient::from_tab).collect();
        if tabs.is_empty() {
            return;
        }
        let previous = w.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        self.broadcast = Some(Composer {
            tabs,
            previous,
            focus,
            scroll: Default::default(),
            cursor: 0,
            text: cx.new(|cx| TextareaState::new(w, cx)),
            step: Step::Choose,
            message: None,
        });
        cx.notify();
    }

    fn close_broadcast(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.broadcast.take()
            && let Some(previous) = form.previous
        {
            previous.focus(w, cx);
        }
        cx.notify();
    }

    fn return_to_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.broadcast
            && matches!(form.step, Step::Review { .. })
        {
            form.step = Step::Choose;
            form.message = None;
            form.focus.focus(w, cx);
            form.scroll
                .scroll_to_item(form.cursor, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn review_broadcast(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .broadcast
            .as_mut()
            .filter(|f| matches!(f.step, Step::Choose))
        else {
            return;
        };
        let recipients = form
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let line = Command::parse(&form.text.read(cx).value());
        form.message = if !(1..=MAX_TARGETS).contains(&recipients.len()) {
            Some(tr::broadcast_select())
        } else if recipients
            .iter()
            .any(|&i| form.tabs[i].session(&self.tabs).is_none())
        {
            Some(tr::broadcast_changed())
        } else {
            match line {
                Ok(line) => {
                    let display = cx
                        .new(|cx| TextareaState::new(w, cx).default_value(line.line().to_owned()));
                    form.step = Step::Review {
                        line,
                        display,
                        recipients,
                    };
                    form.focus.focus(w, cx);
                    None
                }
                Err(message) => Some(message),
            }
        };
        cx.notify();
    }

    fn send_broadcast(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.broadcast else {
            return;
        };
        let Step::Review {
            line, recipients, ..
        } = &form.step
        else {
            return;
        };
        if form.message.is_some() {
            return;
        }
        let result = recipients
            .iter()
            .map(|&i| form.tabs[i].session(&self.tabs))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(tr::broadcast_changed)
            .and_then(|sessions| line.enqueue(&sessions));
        match result {
            Ok(()) => {
                form.step = Step::Queued;
                form.text = cx.new(|cx| TextareaState::new(w, cx));
                form.focus.focus(w, cx);
            }
            Err(reason) => form.message = Some(reason),
        }
        cx.notify();
    }

    pub(super) fn broadcast_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.broadcast else {
            return;
        };
        if event.keystroke.key == "escape" {
            if matches!(form.step, Step::Review { .. }) {
                self.return_to_draft(w, cx);
            } else {
                self.close_broadcast(w, cx);
            }
        } else if matches!(form.step, Step::Choose) && form.focus.is_focused(w) {
            let next = match event.keystroke.key.as_str() {
                "up" => form.cursor.saturating_sub(1),
                "down" => (form.cursor + 1).min(form.tabs.len() - 1),
                "pageup" => form.cursor.saturating_sub(6),
                "pagedown" => (form.cursor + 6).min(form.tabs.len() - 1),
                "home" => 0,
                "end" => form.tabs.len() - 1,
                "space" => {
                    form.toggle(form.cursor);
                    form.cursor
                }
                "enter" => {
                    form.text.update(cx, |field, cx| field.focus(w, cx));
                    form.cursor
                }
                _ => return,
            };
            form.cursor = next;
            form.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }
}

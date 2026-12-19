use super::*;
use rusterm_session::{
    SessionId,
    forwarding::{Error, Mode, Phase, Rule, Tunnel},
};

#[cfg(test)]
mod tests;
mod view;

const LIMIT: usize = 8;

struct Entry {
    id: usize,
    rule: Rule,
    tunnel: Tunnel,
    stopping: bool,
}

#[derive(Default)]
pub(super) struct List {
    entries: Vec<Entry>,
    serial: usize,
}

impl List {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn active(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| {
                matches!(
                    e.tunnel.status().phase,
                    Phase::Starting | Phase::Listening(_)
                )
            })
            .count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Local,
    Remote,
    Socks,
}

pub(super) struct Panel {
    session: SessionId,
    kind: Kind,
    listen: Entity<InputState>,
    host: Entity<InputState>,
    target: Entity<InputState>,
    review: Option<Rule>,
    error: Option<Error>,
}

impl Panel {
    fn rule(&self, cx: &App) -> Result<Rule, Error> {
        let port = |field: &Entity<InputState>| {
            field
                .read(cx)
                .value()
                .trim()
                .parse::<u16>()
                .map_err(|_| Error::Invalid)
        };
        let mode = match self.kind {
            Kind::Local => Mode::Local {
                host: self.host.read(cx).value().trim().to_owned(),
                port: port(&self.target)?,
            },
            Kind::Remote => Mode::Remote {
                port: port(&self.target)?,
            },
            Kind::Socks => Mode::Socks5,
        };
        let listen = if self.kind != Kind::Remote && self.listen.read(cx).value().trim().is_empty()
        {
            0
        } else {
            port(&self.listen)?
        };
        let rule = Rule { listen, mode };
        rule.valid().then_some(rule).ok_or(Error::Invalid)
    }
}

impl Workspace {
    pub(super) fn open_tunnels(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() || self.commands.is_some() {
            return;
        }
        let Some(tab) = self
            .current()
            .filter(|t| t.state.ready() && t.profile.is_some())
        else {
            return;
        };
        let session = tab.session.id;
        self.find = None;
        self.language.open = false;
        let number = |w: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .validate(|v, _| v.len() <= 5 && v.bytes().all(|b| b.is_ascii_digit()))
            })
        };
        let listen = number(w, cx);
        listen.update(cx, |field, cx| field.focus(w, cx));
        self.forwarding = Some(Panel {
            session,
            kind: Kind::Local,
            listen,
            target: number(w, cx),
            host: cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value("127.0.0.1")
                    .validate(|v, _| v.len() <= 254)
            }),
            review: None,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn back_from_tunnels(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.forwarding
            && panel.review.take().is_some()
        {
            panel.listen.update(cx, |input, cx| input.focus(w, cx));
        } else {
            self.forwarding = None;
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    fn review_tunnel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.forwarding else {
            return;
        };
        if panel.review.is_some() {
            return;
        }
        match panel.rule(cx) {
            Ok(rule) => {
                panel.error = None;
                panel.review = Some(rule);
                self.focus.focus(w, cx);
            }
            Err(error) => panel.error = Some(error),
        }
        cx.notify();
    }

    fn start_tunnel(&mut self, expected: SessionId, rule: &Rule, cx: &mut Context<Self>) {
        let Some(panel) = self
            .forwarding
            .as_mut()
            .filter(|p| p.session == expected && p.review.as_ref() == Some(rule))
        else {
            return;
        };
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|t| t.session.id == expected && self.active == Some(t.id) && t.state.ready())
        else {
            return;
        };
        if tab.tunnels.entries.len() >= LIMIT {
            return;
        }
        panel.review = None;
        let tunnel = match tab.session.forward(rule.clone()) {
            Ok(tunnel) => tunnel,
            Err(error) => {
                panel.error = Some(error);
                cx.notify();
                return;
            }
        };
        let mut updates = tunnel.subscribe();
        tab.tunnels.serial += 1;
        tab.tunnels.entries.insert(
            0,
            Entry {
                id: tab.tunnels.serial,
                rule: rule.clone(),
                tunnel,
                stopping: false,
            },
        );
        cx.notify();

        let route = tab.route.clone();
        cx.spawn(async move |_, cx| {
            let mut last = Phase::Starting;
            while updates.changed().await.is_ok() {
                let phase = updates.borrow_and_update().phase;
                let (view, _) = route.owner();
                if view
                    .update(cx, |this, cx| {
                        if (last != phase || this.forwarding.is_some())
                            && this.current().is_some_and(|t| t.session.id == expected)
                        {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                last = phase;
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
        })
        .detach();
    }

    fn stop_tunnel(&mut self, session: SessionId, id: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|t| t.session.id == session) else {
            return;
        };
        let entries = &mut tab.tunnels.entries;
        let Some(index) = entries.iter().position(|e| e.id == id) else {
            return;
        };
        let entry = &mut entries[index];
        match entry.tunnel.status().phase {
            Phase::Stopped | Phase::Failed(_) => {
                entries.remove(index);
            }
            _ => {
                entry.tunnel.stop();
                entry.stopping = true;
            }
        }
        cx.notify();
    }
}

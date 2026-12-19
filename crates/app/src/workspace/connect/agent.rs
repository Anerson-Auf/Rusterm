use super::*;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
};
use rusterm_session::{AgentKey, AgentProvider};
use uuid::Uuid;

#[derive(Clone)]
struct Key(AgentKey);

impl SearchableListItem for Key {
    type Value = String;

    fn title(&self) -> SharedString {
        format!("{} {}", self.0.algorithm, self.0.fingerprint).into()
    }

    fn value(&self) -> &String {
        &self.0.fingerprint
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id(SharedString::from(self.0.fingerprint.clone()))
            .text_size(px(11.))
            .child(self.title())
            .test_support()
    }
}

type Keys = SearchableVec<Key>;

enum State {
    Saved(String),
    Loading(Uuid),
    Unavailable,
    Empty,
    Ready {
        list: Entity<SelectState<Keys>>,
        missing: bool,
    },
}

pub(super) struct Picker {
    provider: AgentProvider,
    state: State,
}

impl Picker {
    pub(super) fn restore(profile: &Profile) -> Option<Self> {
        match &profile.key {
            Some(LoginKey::Agent { agent, fingerprint }) => Some(Self {
                provider: *agent,
                state: State::Saved(fingerprint.clone()),
            }),
            _ => None,
        }
    }

    pub(super) fn fingerprint<'a>(&'a self, cx: &'a App) -> Option<&'a String> {
        match &self.state {
            State::Saved(value) => Some(value),
            State::Ready { list, .. } => list.read(cx).selected_value(),
            _ => None,
        }
    }

    pub(super) fn key(&self, cx: &App) -> Option<LoginKey> {
        Some(LoginKey::Agent {
            agent: self.provider,
            fingerprint: self.fingerprint(cx)?.clone(),
        })
    }

    pub(super) fn render(&self, cx: &Context<Workspace>) -> Div {
        let provider = self.provider;
        let message = match self.state {
            State::Saved(_) => tr::agent_saved(),
            State::Loading(_) => tr::agent_loading(),
            State::Unavailable => tr::agent_unavailable(),
            State::Empty => tr::agent_empty(),
            State::Ready { missing: true, .. } if self.fingerprint(cx).is_none() => {
                tr::agent_missing()
            }
            State::Ready { .. } => tr::agent_choose(),
        };
        column()
            .gap_1()
            .child(
                row().child(muted(cx).flex_1().child(message)).child(
                    icon("refresh-agent", IconName::RefreshCw, tr::refresh())
                        .disabled(matches!(self.state, State::Loading(_)))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.scan_agent(provider, w, cx)),
                        ),
                ),
            )
            .when_some(self.list(), |panel, list| {
                panel.child(
                    Select::new(list)
                        .id("agent-keys")
                        .accessibility_label(tr::agent_choose())
                        .placeholder(tr::agent_choose())
                        .search_placeholder(tr::agent_search())
                        .menu_max_h(px(190.))
                        .w_full(),
                )
            })
            .when_some(self.fingerprint(cx), |panel, fingerprint| {
                panel.child(div().text_size(px(11.)).child(fingerprint.clone()))
            })
    }

    fn list(&self) -> Option<&Entity<SelectState<Keys>>> {
        match &self.state {
            State::Ready { list, .. } => Some(list),
            _ => None,
        }
    }
}

impl Workspace {
    pub(super) fn login_methods(&self, cx: &Context<Self>) -> Div {
        let current = self.form.agent.as_ref().map(|p| p.provider);
        let methods = [
            ("login-manual", None),
            ("login-openssh", Some(AgentProvider::OpenSsh)),
            #[cfg(windows)]
            ("login-pageant", Some(AgentProvider::Pageant)),
        ];
        let interactive = self.form.interactive;
        row()
            .gap_1()
            .flex_wrap()
            .children(methods.map(|(id, provider)| {
                let selected = !interactive && current == provider;
                Button::new(id)
                    .small()
                    .label(provider.map_or_else(tr::manual_login, AgentProvider::label))
                    .aria_selected(selected)
                    .when(selected, |button| button.primary())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if selected {
                            return;
                        }
                        this.form.error = None;
                        this.form.interactive = false;
                        if let Some(provider) = provider {
                            this.scan_agent(provider, w, cx);
                        } else {
                            this.form.agent = None;
                            this.form.secret.update(cx, |state, cx| state.focus(w, cx));
                            cx.notify();
                        }
                    }))
            }))
            .child(
                Button::new("login-interactive")
                    .small()
                    .label(tr::prompts())
                    .aria_selected(interactive)
                    .accessibility_label(tr::interactive_login())
                    .tooltip(tr::interactive_login())
                    .when(interactive, |b| b.primary())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.form.agent = None;
                        this.form.error = None;
                        this.form.interactive = true;
                        this.clear_manual_fields(w, cx);
                        this.focus.focus(w, cx);
                        cx.notify();
                    })),
            )
    }

    fn clear_manual_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.form.remember = false;
            self.form.vault_notice = false;
        }
        self.form.secret.update(cx, |field, cx| {
            field.set_masked(true, w, cx);
            field.set_value("", w, cx);
        });
        self.form
            .certificate
            .update(cx, |field, cx| field.set_value("", w, cx));
        self.form
            .key
            .update(cx, |field, cx| field.set_value("", w, cx));
    }

    pub(crate) fn default_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.scan_agent(AgentProvider::OpenSsh, w, cx);
    }

    pub(in crate::workspace) fn selected_agent(&self) -> Option<AgentProvider> {
        self.form.agent.as_ref().map(|picker| picker.provider)
    }

    pub(in crate::workspace) fn scan_agent(
        &mut self,
        provider: AgentProvider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.interactive = false;
        let previous = self
            .form
            .agent
            .as_ref()
            .filter(|picker| picker.provider == provider)
            .and_then(|picker| picker.fingerprint(cx))
            .cloned();
        self.clear_manual_fields(w, cx);
        let request = Uuid::new_v4();
        self.form.agent = Some(Picker {
            provider,
            state: State::Loading(request),
        });
        cx.notify();
        let task = self.runtime.spawn(provider.keys());
        cx.spawn_in(w, async move |view, cx| {
            let keys = task.await.ok().and_then(Result::ok);
            let _ = view.update_in(cx, |this, w, cx| {
                this.agent_loaded(request, previous, keys, w, cx);
            });
        })
        .detach();
    }

    fn agent_loaded(
        &mut self,
        request: Uuid,
        previous: Option<String>,
        keys: Option<Vec<AgentKey>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.form.agent else {
            return;
        };
        if !matches!(picker.state, State::Loading(id) if id == request) {
            return;
        }
        picker.state = match keys {
            None => State::Unavailable,
            Some(keys) if keys.is_empty() => State::Empty,
            Some(keys) => {
                let restore = previous.is_some();
                let items = Keys::new(keys.into_iter().map(Key).collect::<Vec<_>>());
                let list = cx.new(|cx| {
                    let mut state = SelectState::new(items, None, w, cx).searchable(true);
                    if let Some(fingerprint) = previous {
                        state.set_selected_value(&fingerprint, w, cx);
                    }
                    state
                });
                cx.subscribe(&list, |this, _, _: &SelectEvent<Keys>, cx| {
                    this.form.error = None;
                    cx.notify();
                })
                .detach();
                State::Ready {
                    missing: restore && list.read(cx).selected_value().is_none(),
                    list,
                }
            }
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

use rusterm_i18n as tr;
pub(crate) mod appearance;
use appearance::colors;
mod connect;
mod equipment;
mod files;
pub(crate) mod language;
mod store;
mod terminal;
#[cfg(test)]
mod tests;
mod updater;
use crate::updates;
use gpui_kit::{
    component::{
        Disableable, Icon, IconName, Sizable,
        button::*,
        input::{Input, InputState},
    },
    prelude::*,
    *,
};
use rusterm_session::{Event, FileAction, Profile, Profiles, Session, Target};
use rusterm_session::{SessionManager, SessionState};
use rusterm_terminal::Screen;
use std::time::Duration;
use tokio::runtime::Handle;

fn icon(id: impl Into<ElementId>, name: IconName, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(name)
        .tooltip(label)
        .accessibility_label(label)
}

fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
fn muted(cx: &App) -> Div {
    div().text_color(rgb(colors(cx).muted)).text_size(px(12.))
}
fn field(
    window: &mut Window,
    cx: &mut Context<Workspace>,
    hint: &'static str,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(hint))
}

struct Tab {
    id: usize,
    profile: Option<Profile>,
    session: Session,
    screen: Screen,
    state: SessionState,
    had_shell: bool,
    saving: bool,
    error: Option<String>,
    trust: Option<(String, tokio::sync::oneshot::Sender<()>)>,
    files: files::Browser,
}

impl Tab {
    fn label(&self) -> String {
        self.profile
            .as_ref()
            .map(Profile::label)
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "PowerShell".into()
                } else {
                    tr::local_shell().into()
                }
            })
    }
    fn send(&mut self, data: Vec<u8>) {
        if self.state.ready() && !data.is_empty() && self.session.write(data).is_err() {
            self.error = Some(tr::input_stopped().into());
        }
    }
}

pub struct Workspace {
    runtime: Handle,
    manager: SessionManager,
    retry: Option<usize>,
    shutting_down: bool,
    store: store::Store,
    equipment: equipment::Equipment,
    language: language::Picker,
    editor: Option<appearance::Editor>,
    form: connect::Form,
    profiles: Profiles,
    storage_error: Option<String>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    next_id: usize,
    focus: FocusHandle,
    origin: Point<Pixels>,
    update: updater::Update,
    installed: bool,
}

impl Workspace {
    pub fn with_profiles(
        runtime: Handle,
        profiles: anyhow::Result<Profiles>,
        language: language::Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (profiles, storage_error) = match profiles {
            Ok(p) => (p, None),
            Err(error) => (Profiles::default(), Some(error.to_string())),
        };
        let this = Self {
            manager: SessionManager::new(runtime.clone()),
            store: store::Store::new(&runtime, profiles.clone(), cx),
            retry: None,
            shutting_down: false,
            equipment: equipment::Equipment::new(window, cx),
            language,
            editor: None,
            runtime,
            profiles,
            storage_error,
            form: connect::Form::new(window, cx),
            tabs: vec![],
            active: None,
            next_id: 0,
            focus: cx.focus_handle(),
            origin: point(px(0.), px(0.)),
            update: Default::default(),
            installed: updates::directory().is_ok(),
        };
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| {
                if this.shutting_down {
                    return false;
                }
                if !this.has_sessions() {
                    return true;
                }
                let answer = window.prompt(
                    PromptLevel::Warning,
                    tr::close_app(),
                    Some(tr::close_app_detail()),
                    &[tr::cancel(), tr::close()],
                    cx,
                );
                cx.spawn(async move |view, cx| {
                    if matches!(answer.await, Ok(1)) {
                        if let Ok(task) = view.update(cx, |this, cx| {
                            this.shutting_down = true;
                            this.equipment.stop();
                            let shutdown = this.manager.shutdown();
                            cx.notify();
                            this.runtime.spawn(async move {
                                let _ =
                                    tokio::time::timeout(Duration::from_secs(8), shutdown).await;
                            })
                        }) {
                            let _ = task.await;
                            cx.update(|cx| cx.quit());
                        }
                    }
                })
                .detach();
                false
            })
            .unwrap_or(true)
        });
        this.form
            .host
            .update(cx, |input, cx| input.focus(window, cx));
        cx.on_next_frame(window, Self::start_updates);
        this
    }

    fn has_sessions(&self) -> bool {
        self.manager.active() > 0
            || self.equipment.running()
            || self.tabs.iter().any(|t| !t.state.closed())
    }
    fn current(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }
    fn current_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| Some(t.id) == self.active)
    }

    fn switch(&mut self, id: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.retry = None;
        self.equipment.visible = false;
        self.language.open = false;
        self.active = id;
        if id.is_none() {
            self.form
                .host
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn start(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.shutting_down {
            return;
        }
        let profile = match &target {
            Target::Local => None,
            Target::Ssh { profile, .. } => Some(profile.clone()),
        };
        let reuse = self.retry.take().and_then(|id| {
            self.tabs
                .iter_mut()
                .find(|t| t.id == id && t.state.closed() && t.profile == profile)
        });
        let size = reuse.as_ref().map(|t| t.screen.size()).unwrap_or_default();
        let (session, events) = self.manager.start(target, size);
        let attempt = session.id;
        let id;
        if let Some(tab) = reuse {
            id = tab.id;
            tab.session = session;
            tab.state = SessionState::Connecting;
            tab.trust = None;
            tab.saving = false;
            tab.error = None;
            tab.files = files::Browser::new(window, cx);
        } else {
            id = self.next_id;
            self.next_id += 1;
            self.tabs.push(Tab {
                id,
                profile,
                session,
                screen: {
                    let mut screen = Screen::default();
                    screen.set_colors(appearance::terminal(colors(cx).palette));
                    screen
                },
                state: SessionState::Connecting,
                had_shell: false,
                saving: false,
                error: None,
                trust: None,
                files: files::Browser::new(window, cx),
            });
        }
        self.switch(Some(id), window, cx);
        cx.spawn(async move |view, cx| {
            while let Ok(first) = events.recv().await {
                let output = matches!(first, Event::Output(_));
                let exists = view.update(cx, |this, cx| {
                    let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == attempt) else {
                        return false;
                    };
                    let mut redraw = this.active == Some(id);
                    let mut reload_local = false;
                    for event in std::iter::once(first)
                        .chain(std::iter::from_fn(|| events.try_recv().ok()).take(31))
                    {
                        redraw |= matches!(event, Event::State(_) | Event::Verify(..));
                        match event {
                            Event::Verify(key, answer) => {
                                tab.state = SessionState::VerifyingHost;
                                tab.trust = Some((key, answer));
                            }
                            Event::State(state) => {
                                if state.ready() {
                                    if tab.had_shell {
                                        tab.screen.new_shell();
                                    }
                                    tab.had_shell = true;
                                    if this.storage_error.is_none() {
                                        this.store.save(tab, None);
                                    }
                                } else if state.closed() {
                                    tab.trust = None;
                                    tab.error = state.message().map(String::from);
                                    tab.files.layout = files::Layout::Terminal;
                                    tab.files.cancel();
                                }
                                tab.state = state;
                            }
                            Event::Output(bytes) => {
                                let response = tab.screen.feed(&bytes);
                                tab.send(response);
                            }
                            Event::Files(list) => reload_local |= tab.finish_file(list),
                            Event::FileError(error) => {
                                reload_local |= tab.files.was_downloading();
                                tab.files.failed(error);
                            }
                            Event::Progress(n, total) => tab.files.progress = Some((n, total)),
                            Event::FilePage(page) => tab.files.page(page),
                        }
                    }
                    if reload_local {
                        this.refresh_downloads(attempt, cx);
                    }
                    if redraw {
                        cx.notify();
                    }
                    true
                });
                if !matches!(exists, Ok(true)) {
                    break;
                }
                if output {
                    cx.background_executor()
                        .timer(Duration::from_millis(8))
                        .await;
                }
            }
            let _ = view.update(cx, |this, cx| {
                if let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == attempt && !t.state.closed())
                {
                    tab.state = SessionState::Failed(rusterm_session::SessionError {
                        kind: rusterm_session::Failure::Worker,
                        detail: "Event stream closed".into(),
                    });
                    tab.error = tab.state.message().map(String::from);
                    tab.trust = None;
                    tab.files.layout = files::Layout::Terminal;
                    tab.files.cancel();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn cancel(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id && t.had_shell) {
            tab.state = SessionState::Disconnecting;
            tab.trust = None;
            tab.session.disconnect();
            cx.notify();
        } else {
            self.remove(id, w, cx);
        }
    }

    fn close(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == id && t.state.ready()) {
            let answer = window.prompt(
                PromptLevel::Warning,
                tr::end_session(),
                self.tabs
                    .iter()
                    .find(|t| t.id == id && t.files.transferring())
                    .map(|_| tr::end_transfer()),
                &[tr::cancel(), tr::end()],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if matches!(answer.await, Ok(1)) {
                    let _ = view.update_in(cx, |this, w, cx| this.remove(id, w, cx));
                }
            })
            .detach();
        } else {
            self.remove(id, window, cx);
        }
    }

    fn remove(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(i);
        if self.active == Some(id) {
            let next = self.tabs.get(i).or_else(|| self.tabs.last()).map(|t| t.id);
            self.switch(next, w, cx);
        }
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = row().id("tabs").flex_1().min_w_0().overflow_x_scroll();
        for tab in &self.tabs {
            let id = tab.id;
            let active = self.active == Some(id);
            let name = tab.label();
            let short = if name.chars().count() > 23 {
                format!("{}…", name.chars().take(22).collect::<String>())
            } else {
                name.clone()
            };
            tabs = tabs.child(
                row()
                    .gap_0()
                    .flex_shrink_0()
                    .rounded_md()
                    .when(active, |r| r.bg(rgb(colors(cx).selection)))
                    .child(
                        Button::new(("tab", id))
                            .ghost()
                            .small()
                            .label(short)
                            .tooltip(name)
                            .aria_selected(active)
                            .icon(if tab.state.closed() {
                                IconName::CircleX
                            } else if tab.state.ready() {
                                IconName::SquareTerminal
                            } else {
                                IconName::Loader
                            })
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.switch(Some(id), w, cx)),
                            ),
                    )
                    .child(
                        icon(("close", id), IconName::Close, tr::close_tab())
                            .on_click(cx.listener(move |this, _, w, cx| this.close(id, w, cx))),
                    ),
            );
        }
        row()
            .h(px(40.))
            .flex_shrink_0()
            .bg(rgb(colors(cx).palette.panel))
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .px_3()
            .child(tabs)
            .child(self.language_button(cx))
            .child(
                icon("colors", IconName::Palette, tr::palette())
                    .on_click(cx.listener(|this, _, w, cx| this.open_colors(w, cx))),
            )
            .child(
                Button::new("equipment")
                    .ghost()
                    .small()
                    .label(tr::equipment())
                    .aria_selected(self.equipment.visible)
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.switch(None, w, cx);
                        this.equipment.visible = true;
                        this.focus.focus(w, cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("local")
                    .ghost()
                    .small()
                    .label(tr::local())
                    .on_click(cx.listener(|this, _, w, cx| this.start(Target::Local, w, cx))),
            )
            .child(
                Button::new("new")
                    .primary()
                    .small()
                    .icon(IconName::Plus)
                    .label("SSH")
                    .tooltip(tr::new_connection())
                    .on_click(cx.listener(|this, _, w, cx| this.switch(None, w, cx))),
            )
    }

    fn shortcuts(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        let k = &event.keystroke;
        if self.language.open && k.key == "escape" {
            self.language.open = false;
            cx.notify();
        } else if k.modifiers.control && k.modifiers.shift && k.key == "t" {
            self.switch(None, w, cx);
        } else if k.modifiers.control
            && k.modifiers.shift
            && k.key == "w"
            && let Some(id) = self.active
        {
            self.close(id, w, cx);
        } else if k.modifiers.control && k.key == "tab" && !self.tabs.is_empty() {
            let n = self.tabs.len();
            let i = self
                .tabs
                .iter()
                .position(|t| Some(t.id) == self.active)
                .map_or(0, |i| {
                    if k.modifiers.shift {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    }
                });
            self.switch(Some(self.tabs[i].id), w, cx);
        } else if k.key == "escape"
            && let Some(tab) = self.current()
            && !tab.state.closed()
            && !tab.state.ready()
        {
            self.cancel(tab.id, w, cx);
        } else if k.key == "escape"
            && self
                .current()
                .is_some_and(|t| t.files.layout == files::Layout::Files && !t.files.editing())
        {
            self.set_layout(files::Layout::Together, w, cx);
        } else if k.key == "escape" && self.equipment.visible {
            self.switch(None, w, cx);
        } else if k.key == "escape" && self.active.is_none() && !self.tabs.is_empty() {
            self.switch(self.tabs.last().map(|t| t.id), w, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.editor.is_some() {
            self.appearance_page(cx).into_any_element()
        } else {
            match self.current() {
                None if self.equipment.visible => self.equipment_page(cx).into_any_element(),
                None => self.connect_page(window, cx).into_any_element(),
                Some(tab) if tab.trust.is_some() => self.verify_page(tab, cx).into_any_element(),
                Some(tab) if !tab.state.ready() && !tab.state.closed() => column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .track_focus(&self.focus)
                    .child(div().max_w_full().truncate().child(format!(
                        "{}, {}",
                        tab.state.label(),
                        tab.label()
                    )))
                    .child(
                        Button::new("cancel")
                            .label(tr::cancel())
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(id) = this.active {
                                    this.cancel(id, w, cx);
                                }
                            })),
                    )
                    .into_any_element(),
                Some(tab) => self.terminal_page(tab, window, cx).into_any_element(),
            }
        };
        column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(colors(cx).palette.background))
            .text_color(rgb(colors(cx).palette.text))
            .text_size(px(14.))
            .capture_key_down(cx.listener(Self::shortcuts))
            .child(
                gpui_kit::component::TitleBar::new().child(
                    row()
                        .px_2()
                        .text_size(px(12.))
                        .child(
                            Icon::new(IconName::SquareTerminal)
                                .text_color(rgb(colors(cx).palette.accent)),
                        )
                        .child("Rusterm"),
                ),
            )
            .when(self.editor.is_none(), |d| d.child(self.header(cx)))
            .when(self.editor.is_none() && self.language.open, |d| {
                d.child(self.language_options(cx))
            })
            .child(content)
            .when(self.editor.is_none(), |d| d.child(self.footer(cx)))
    }
}

use rusterm_i18n as tr;
pub(crate) mod appearance;
use appearance::colors;
mod broadcast;
mod challenge;
mod commands;
mod connect;
mod diagnostics;
mod equipment;
mod host_key;
mod files;
pub(crate) mod language;
mod panes;
mod paste;
pub(crate) mod settings;
mod shortcuts;
use shortcuts::{Binding, Hint, binding};
mod snippets;
mod startup;
mod status;
mod store;
mod tabs;
mod terminal;
#[cfg(test)]
mod tests;
mod tunnels;
mod updater;
mod windows;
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
    server_id: Option<i64>,
    options: rusterm_session::ServerOptions,
    save_password: Option<rusterm_session::PasswordSave>,
    session: Session,
    route: windows::Route,
    screen: terminal::Worker,
    terminal: terminal::FrameCache,
    metrics: diagnostics::Metrics,
    state: SessionState,
    had_shell: bool,
    saving: bool,
    error: Option<String>,
    trust: Option<(String, tokio::sync::oneshot::Sender<()>)>,
    challenge: Option<challenge::Form>,
    tunnels: tunnels::List,
    files: files::Browser,
    file_only: bool,
    restore_files: Option<(files::Layout, f32)>,
}

impl Tab {
    fn new(
        id: usize,
        profile: Option<Profile>,
        session: Session,
        state: SessionState,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let mut screen = Screen::default();
        screen.set_colors(appearance::terminal(colors(cx).palette));
        Self {
            id,
            profile,
            session,
            route: windows::Route::new(cx, id),
            state,
            server_id: None,
            options: Default::default(),
            save_password: None,
            terminal: terminal::FrameCache::default(),
            metrics: Default::default(),
            screen: terminal::Worker::new(screen),
            had_shell: false,
            saving: false,
            error: None,
            trust: None,
            challenge: None,
            tunnels: Default::default(),
            files: files::Browser::new(window, cx),
            file_only: false,
            restore_files: None,
        }
    }

    fn shell_ready(&self) -> bool {
        !self.file_only && self.state.ready()
    }
    fn label(&self) -> String {
        if self.file_only && let Some(p) = &self.profile {
            return format!("SFTP  {}", p.label());
        }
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
        if self.shell_ready() && !data.is_empty() && self.session.write(data).is_err() {
            self.error = Some(tr::input_stopped().into());
        }
    }
}

pub struct Workspace {
    runtime: Handle,
    manager: std::rc::Rc<SessionManager>,
    windows: windows::Windows,
    window_notice: Option<&'static str>,
    retry: Option<usize>,
    paste: Option<paste::Preview>,
    find: Option<terminal::find::Bar>,
    shutting_down: bool,
    store: store::Store,
    equipment: equipment::Equipment,
    language: language::Picker,
    editor: Option<appearance::Editor>,
    commands: Option<commands::Palette>,
    forwarding: Option<tunnels::Panel>,
    host_review: Option<host_key::Review>,
    snippets: Option<snippets::Library>,
    broadcast: Option<broadcast::Composer>,
    text_editor: Option<files::editor::Editor>,
    settings: Option<settings::Review>,
    diagnostics: Option<diagnostics::Panel>,
    shortcuts: Option<shortcuts::Editor>,
    startup: startup::Startup,
    form: connect::Form,
    profiles: Profiles,
    storage_error: Option<String>,
    tabs: Vec<Tab>,
    strip: tabs::Strip,
    active: Option<usize>,
    next_id: usize,
    focus: FocusHandle,
    panes: panes::Groups,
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
        let (mut profiles, storage_error) = match profiles {
            Ok(p) => (p, None),
            Err(error) => (Profiles::default(), Some(error.to_string())),
        };
        let windows = windows::Windows::first();
        let seed = windows::Seed {
            manager: std::rc::Rc::new(SessionManager::new(runtime.clone())),
            store: store::Store::new(profiles.writer.take(), windows.clone(), cx),
            windows,
            runtime,
            profiles,
            language,
            storage_error,
            startup_present: false,
        };
        Self::build(seed, window, cx)
    }

    fn build(seed: windows::Seed, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let windows::Seed {
            windows,
            runtime,
            manager,
            store,
            profiles,
            language,
            storage_error,
            startup_present,
        } = seed;
        windows.register(window, cx);
        let mut this = Self {
            manager,
            store,
            windows,
            window_notice: profiles
                .settings
                .as_ref()
                .is_some_and(|s| s.is_err())
                .then(tr::bad_settings),
            retry: None,
            paste: None,
            find: None,
            shutting_down: false,
            equipment: equipment::Equipment::new(window, cx),
            language,
            editor: None,
            commands: None,
            forwarding: None,
            host_review: None,
            snippets: None,
            broadcast: None,
            text_editor: None,
            shortcuts: None,
            settings: None,
            diagnostics: None,
            startup: Default::default(),
            runtime,
            form: connect::Form::new(&profiles, window, cx),
            profiles,
            storage_error,
            tabs: vec![],
            strip: tabs::Strip::new(),
            active: None,
            next_id: 0,
            focus: cx.focus_handle(),
            panes: panes::Groups::default(),
            update: Default::default(),
            installed: updates::directory().is_ok(),
        };
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| {
                if this.shutting_down || this.windows.opening() {
                    return false;
                }
                if this.text_editor.is_some() {
                    this.close_text(false, window, cx);
                    return false;
                }
                if !this.has_sessions() {
                    this.windows.retire(cx);
                    return true;
                }
                let answer = window.prompt(
                    PromptLevel::Warning,
                    if this.windows.alone() {
                        tr::close_app()
                    } else {
                        tr::close_window()
                    },
                    Some(if this.windows.alone() {
                        tr::close_app_detail()
                    } else {
                        tr::close_window_detail()
                    }),
                    &[tr::cancel(), tr::close()],
                    cx,
                );
                cx.spawn_in(window, async move |view, cx| {
                    if matches!(answer.await, Ok(1)) {
                        let _ = view.update_in(cx, |this, w, cx| {
                            if !this.shutting_down
                                && !this.windows.opening()
                                && this.text_editor.is_none()
                            {
                                this.close_window(w, cx);
                            }
                        });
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
        this.startup.present = startup_present;
        if this.windows.number == 1 {
            this.restore_startup(window, cx);
            cx.on_next_frame(window, Self::start_updates);
        }
        this
    }

    fn has_sessions(&self) -> bool {
        self.text_editor.is_some()
            || (self.windows.alone() && self.manager.active() > 0)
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
        if let Some(tab) = self.current_mut() {
            tab.files.close_location();
        }
        self.retry = None;
        self.forwarding = None;
        self.paste = None;
        self.find = None;
        self.equipment.visible = false;
        self.language.open = false;
        self.switch_pane(id);
        self.active = id;
        if let Some(form) = self.current_mut().and_then(|t| t.challenge.as_mut()) {
            form.focus = true;
        }
        self.reveal_active_tab();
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
        self.start_login(target, None, None, window, cx);
    }

    fn start_login(
        &mut self,
        target: Target,
        save_password: Option<rusterm_session::PasswordSave>,
        gateway: Option<rusterm_session::Gateway>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shutting_down {
            return;
        }
        let profile = match &target {
            Target::Local => None,
            Target::Saved(login) => Some(login.profile().clone()),
            Target::Ssh { profile, .. } => Some(profile.clone()),
        };
        let file_only = profile.is_some() && std::mem::take(&mut self.form.file_only);
        let (server_id, mut options) = profile
            .as_ref()
            .and_then(|p| self.server_for(p))
            .map(|s| (Some(s.id), s.server.options.clone()))
            .unwrap_or_default();
        options.via = gateway
            .as_ref()
            .map(|g| g.path().to_vec())
            .unwrap_or_default();
        let reuse = self.retry.take().and_then(|id| {
            self.tabs.iter_mut().find(|t| {
                t.id == id
                    && t.state.closed()
                    && t.file_only == file_only
                    && t.profile == profile
                    && t.options.via == options.via
            })
        });
        let size = reuse.as_ref().map(|t| t.screen.size()).unwrap_or_default();
        let (session, events) = self.manager.start_routed(
            target,
            size,
            options.keepalive,
            gateway,
            if file_only {
                rusterm_session::RemoteProgram::Sftp
            } else {
                rusterm_session::RemoteProgram::Shell(options.tmux.clone())
            },
        );
        let attempt = session.id;
        let id;
        if let Some(tab) = reuse {
            id = tab.id;
            tab.server_id = server_id;
            tab.options = options;
            tab.save_password = save_password;
            tab.session = session;
            tab.metrics = Default::default();
            tab.tunnels = Default::default();
            tab.state = SessionState::Connecting;
            tab.trust = None;
            tab.challenge = None;
            tab.saving = false;
            tab.error = None;
            tab.files = files::Browser::new(window, cx);
        } else {
            id = self.next_id;
            self.next_id += 1;
            let mut tab = Tab::new(id, profile, session, SessionState::Connecting, window, cx);
            tab.file_only = file_only;
            tab.server_id = server_id;
            tab.options = options;
            tab.save_password = save_password;
            self.tabs.push(tab);
        }
        self.switch(Some(id), window, cx);
        let tab = self.current().unwrap();
        self.watch_latency(tab, cx);
        let route = tab.route.clone();
        cx.spawn(async move |_, cx| {
            let mut pending = None;
            loop {
                let event = match pending.take() {
                    Some(event) => event,
                    None => match events.recv().await {
                        Ok(event) => event,
                        Err(_) => break,
                    },
                };
                let mut parse = None;
                let (view, id) = route.owner();
                let exists = view.update(cx, |this, cx| {
                    let visible = this.pane_visible(id);
                    let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == attempt) else {
                        return false;
                    };
                    let redraw = this.active == Some(id)
                        || matches!(
                            event,
                            Event::State(_) | Event::Verify(..) | Event::Challenge(_)
                        );
                    let mut reload_local = false;
                    match event {
                        Event::Challenge(request) => {
                            if matches!(tab.state, SessionState::Authenticating) {
                                tab.challenge = Some(challenge::Form::new(request));
                            }
                        }
                        Event::Verify(key, answer) => {
                            tab.state = SessionState::VerifyingHost;
                            tab.trust = Some((key, answer));
                        }
                        Event::State(state) => {
                            if !state.ready() {
                                tab.tunnels.clear();
                            }
                            if !state.ready()
                                && this.paste.as_ref().is_some_and(|p| p.session == attempt)
                            {
                                this.paste = None;
                            }
                            if state.ready() && !tab.file_only {
                                if tab.had_shell {
                                    tab.screen.with(Screen::new_shell);
                                }
                                tab.had_shell = true;
                                // Recent entries represent direct logins only.
                                if this.storage_error.is_none() && tab.options.via.is_empty() {
                                    this.store.save(tab, None);
                                }
                            } else if state.closed() {
                                tab.save_password = None;
                                tab.trust = None;
                                tab.challenge = None;
                                tab.error = state.message().map(String::from);
                                tab.files.layout = files::Layout::Terminal;
                                tab.files.cancel();
                            }
                            tab.state = state;
                            if tab.state.ready() {
                                if let Some((layout, width)) = tab.restore_files.take() {
                                    tab.files.split = width;
                                    this.apply_file_layout(attempt, layout, cx);
                                } else if tab.file_only {
                                    this.apply_file_layout(attempt, files::Layout::Files, cx);
                                }
                            }
                        }
                        Event::Output(bytes) => {
                            let screen = tab.screen.clone();
                            let packets = terminal::output_batch(
                                bytes,
                                || events.try_recv().ok(),
                                &mut pending,
                            );
                            parse = Some(cx.background_executor().spawn(async move {
                                let count = packets.iter().map(|p| p.len() as u64).sum::<u64>();
                                let start = std::time::Instant::now();
                                let reply = screen.parse(packets, visible);
                                (reply, count, start.elapsed())
                            }));
                            return true;
                        }
                        Event::FilePage(page) => tab.files.page(page),
                        Event::Files(list) => {
                            reload_local |= tab.finish_file(list);
                            tab.refresh_remote_filter(cx);
                        }
                        Event::TransferCancelled => {
                            reload_local |= tab.files.was_downloading();
                            tab.files.cancelled();
                        }
                        Event::TransferOutcome(outcome) => tab.files.record_outcome(outcome),
                        Event::FileError(error) => {
                            reload_local |= tab.files.was_downloading();
                            tab.files.failed(error);
                        }
                        Event::Progress(progress) => tab.files.progress = Some(progress),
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
                if let Some(task) = parse {
                    let (reply, count, duration) = task.await;
                    let (view, id) = route.owner();
                    let exists = view.update(cx, |this, cx| {
                        let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == attempt)
                        else {
                            return false;
                        };
                        tab.metrics.parsed(count, duration);
                        tab.send(reply);
                        if this.pane_visible(id) {
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(exists, Ok(true)) {
                        break;
                    }
                    if pending.is_none() || matches!(pending, Some(Event::Output(_))) {
                        cx.background_executor()
                            .timer(Duration::from_millis(8))
                            .await;
                    }
                }
            }
            let (view, _) = route.owner();
            let _ = view.update(cx, |this, cx| {
                if let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|t| t.session.id == attempt && !t.state.closed())
                {
                    tab.state = SessionState::Failed(rusterm_session::SessionError {
                        kind: rusterm_session::Failure::Worker,
                        host_keys: None,
                        detail: "Event stream closed".into(),
                    });
                    tab.save_password = None;
                    tab.tunnels.clear();
                    tab.error = tab.state.message().map(String::from);
                    tab.trust = None;
                    tab.challenge = None;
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
            tab.challenge = None;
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
        self.after_remove(i, id, w, cx);
    }

    fn after_remove(&mut self, i: usize, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.strip.remove(i);
        let sibling = self.panes.detach(id);
        if self.active == Some(id) {
            let next = sibling
                .or_else(|| self.tabs.get(i).or_else(|| self.tabs.last()).map(|t| t.id));
            self.switch(next, w, cx);
        } else {
            self.reveal_active_tab();
        }
        cx.notify();
    }

    fn header(&mut self, w: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = self.tab_strip(w, cx);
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
                icon("colors", IconName::Palette, tr::appearance())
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
                    .tooltip(format!("{} ({})", tr::new_server(), Binding::New.hint(cx)))
                    .on_click(cx.listener(|this, _, w, cx| this.switch(None, w, cx))),
            )
    }

    fn shortcuts(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        if self.text_editor.is_some() {
            self.text_keys(event, w, cx);
            return;
        }
        if self.broadcast.is_some() {
            self.broadcast_keys(event, w, cx);
            return;
        }
        if self.snippets.is_some() {
            self.snippet_keys(event, w, cx);
            return;
        }
        if self.host_review.is_some() {
            if event.keystroke.key == "escape" {
                self.cancel_host_review(w, cx);
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.forwarding.is_some() {
            if event.keystroke.key == "escape" {
                self.back_from_tunnels(w, cx);
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.diagnostics.is_some() {
            self.diagnostic_key(event, w, cx);
            return;
        }
        if self.settings.is_some() {
            if event.keystroke.key == "escape" {
                self.exit_settings(w, cx);
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.shortcuts.is_some() {
            self.shortcut_key(event, w, cx);
            return;
        }
        let k = &event.keystroke;
        if self.commands.is_some() {
            self.command_keys(event, w, cx);
            return;
        }
        if self.current().is_some_and(|tab| tab.challenge.is_some())
            && k.key != "escape"
            && !(k.modifiers.control && k.key == "tab")
        {
            return;
        }
        let action = binding(k, cx);
        if action == Some(Binding::Settings) && self.commands_allowed() {
            self.open_shortcuts(w, cx);
        } else if action == Some(Binding::Commands) && self.commands_allowed() {
            self.open_commands(w, cx);
        } else if self.language.open && k.key == "escape" {
            self.language.open = false;
            cx.notify();
        } else if k.key == "escape" && self.paste.is_some() {
            self.finish_paste(false, w, cx);
        } else if k.key == "escape" && (self.finish_drop(false, w, cx) || self.cancel_change(w, cx))
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        } else if action == Some(Binding::New) {
            self.switch(None, w, cx);
        } else if action == Some(Binding::Close)
            && let Some(id) = self.active
        {
            self.close(id, w, cx);
        } else if k.key == "escape" && self.cancel_split() {
            cx.notify();
        } else if action == Some(Binding::Zoom)
            && self.paste.is_none()
            && self.find.is_none()
            && self.toggle_zoom(cx)
        {
            self.focus.focus(w, cx);
        } else if self.tab_shortcut(action, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        } else if k.modifiers.control && k.key == "tab" && self.choosing_pane() {
            self.pick_adjacent(k.modifiers.shift, w, cx);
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
            && self.current().is_some_and(|t| {
                !t.file_only && t.files.layout == files::Layout::Files && !t.files.editing()
            })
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
        self.filter_commands(cx);
        let content = if let Some(editor) = &self.text_editor {
            self.text_page(editor, cx).into_any_element()
        } else if let Some(form) = &self.broadcast {
            self.broadcast_page(form, cx).into_any_element()
        } else if let Some(library) = &self.snippets {
            self.snippet_page(library, cx).into_any_element()
        } else if let Some(review) = &self.host_review {
            self.host_key_page(review, cx).into_any_element()
        } else if let Some(panel) = &self.forwarding {
            self.tunnel_page(panel, cx).into_any_element()
        } else if let Some(panel) = &self.diagnostics {
            self.diagnostic_page(panel, cx).into_any_element()
        } else if let Some(review) = &self.settings {
            self.settings_page(review, cx).into_any_element()
        } else if let Some(editor) = &self.shortcuts {
            self.shortcut_page(editor, cx).into_any_element()
        } else if let Some(menu) = &self.commands {
            self.command_page(menu, cx).into_any_element()
        } else if self.editor.is_some() {
            self.appearance_page(cx).into_any_element()
        } else if let Some(paste) = &self.paste {
            div()
                .track_focus(&self.focus)
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(paste.render(cx))
                .into_any_element()
        } else {
            self.prepare_challenge(window, cx);
            match self.current() {
                Some(tab) if tab.challenge.is_some() => {
                    self.challenge_page(tab, cx).into_any_element()
                }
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
                        .child(if self.windows.alone() {
                            "Rusterm".to_string()
                        } else {
                            format!("Rusterm {}", self.windows.number)
                        })
                        .when(self.commands.is_none() && self.commands_allowed(), |r| {
                            r.child(
                                icon("commands", IconName::Search, tr::command_palette())
                                    .label(Binding::Commands.hint(cx))
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.open_commands(w, cx)),
                                    ),
                            )
                        })
                        .when_some(self.equipment.background_progress(), |r, text| {
                            r.child(muted(cx).min_w_0().truncate().child(text))
                        }),
                ),
            )
            .when(self.in_workspace() && self.commands.is_none(), |d| {
                d.child(self.header(window, cx))
            })
            .when(self.editor.is_none() && self.language.open, |d| {
                d.child(self.language_options(cx))
            })
            .when(self.in_workspace() && self.commands.is_none(), |root| {
                root.children(self.layout_notice(cx))
            })
            .when_some(self.window_notice, |root, notice| {
                root.child(
                    row()
                        .px_3()
                        .child(muted(cx).min_w_0().flex_1().child(notice))
                        .child(
                            icon("dismiss-window", IconName::Close, tr::close()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.window_notice = None;
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(content)
            .when(self.editor.is_none(), |d| d.child(self.footer(window, cx)))
    }
}

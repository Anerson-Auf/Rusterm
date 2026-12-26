use rusterm_i18n as tr;
pub(crate) mod appearance;
use appearance::colors;
mod broadcast;
mod console;
mod challenge;
mod commands;
mod connect;
mod diagnostics;
mod equipment;
mod file_layout;
mod files;
mod host_key;
pub(crate) use file_layout::FileLayout;
pub(crate) mod language;
mod modem;
mod navigation;
mod panes;
mod paste;
mod recording;
pub(crate) mod settings;
mod shortcuts;
use shortcuts::{Binding, Hint, binding};
mod snippets;
mod startup;
mod status;
mod store;
mod tabs;
mod steps;
mod terminal;
pub(crate) use terminal::init as init_terminal;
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
    origin: Point<Pixels>,
    id: usize,
    profile: Option<Profile>,
    server_id: Option<i64>,
    retry_login: Option<rusterm_session::ForgetPassword>,
    options: rusterm_session::ServerOptions,
    save_password: Option<rusterm_session::PasswordSave>,
    session: Session,
    route: windows::Route,
    screen: terminal::Worker,
    terminal: terminal::FrameCache,
    watch: Option<steps::watch::Watch>,
    steps: Option<steps::Run>,
    metrics: diagnostics::Metrics,
    state: SessionState,
    had_shell: bool,
    capture: Option<recording::Capture>,
    saving: bool,
    error: Option<String>,
    trust: Option<(String, tokio::sync::oneshot::Sender<()>)>,
    challenge: Option<challenge::Form>,
    tunnels: tunnels::List,
    files: files::Browser,
    file_only: bool,
    saved_folders: rusterm_session::layout::Folders,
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
            origin: point(px(0.), px(0.)),
            server_id: None,
            retry_login: None,
            options: Default::default(),
            save_password: None,
            terminal: terminal::FrameCache::default(),
            watch: None,
            steps: None,
            metrics: Default::default(),
            screen: terminal::Worker::new(screen),
            had_shell: false,
            capture: None,
            saving: false,
            error: None,
            trust: None,
            challenge: None,
            tunnels: Default::default(),
            files: files::Browser::new(window, cx),
            file_only: false,
            saved_folders: Default::default(),
            restore_files: None,
        }
    }

    fn shell_ready(&self) -> bool {
        !self.file_only && self.state.ready()
    }

    fn state_message(&self, state: &SessionState) -> Option<String> {
        if matches!(state, SessionState::Disconnected(rusterm_session::DisconnectReason::TransportLost))
            && let Some(detail) = self.session.loss_detail()
        {
            if self.file_only {
                return Some(detail.into());
            }
            let hint = if self.options.tmux.is_some() {
                tr::lost_tmux()
            } else {
                tr::lost_shell()
            };
            return Some(format!("{detail} {hint}"));
        }
        state.message().map(String::from)
    }

    fn label(&self) -> String {
        if let Some(serial) = &self.session.serial {
            return serial.label();
        }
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
    pub(crate) file_layout: FileLayout,
    runtime: Handle,
    manager: std::rc::Rc<SessionManager>,
    windows: windows::Windows,
    window_notice: Option<&'static str>,
    pending_launch: Option<connect::Pending>,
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
    modem: Option<modem::Dialog>,
    host_review: Option<host_key::Review>,
    snippets: Option<snippets::Library>,
    broadcast: Option<broadcast::Composer>,
    text_editor: Option<files::editor::Editor>,
    log_viewer: Option<files::logs::Viewer>,
    settings: Option<settings::Review>,
    console: Option<console::Console>,
    diagnostics: Option<diagnostics::Panel>,
    overview: Option<files::Overview>,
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
    pair: Option<[usize; 2]>,
    pane_ratio: f32,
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
        let mut manager = SessionManager::new(runtime.clone());
        if let Some(root) = profiles
            .writer
            .as_ref()
            .and_then(|w| w.transfer_directory())
        {
            manager = manager.with_transfer_journal(root);
        }
        let seed = windows::Seed {
            manager: std::rc::Rc::new(manager),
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
            pending_launch: None,
            window_notice: profiles
                .settings
                .as_ref()
                .is_some_and(|s| s.is_err())
                .then(tr::bad_settings),
            file_layout: FileLayout::default(),
            retry: None,
            paste: None,
            find: None,
            shutting_down: false,
            equipment: equipment::Equipment::new(window, cx),
            language,
            editor: None,
            commands: None,
            forwarding: None,
            modem: None,
            host_review: None,
            snippets: None,
            broadcast: None,
            text_editor: None,
            log_viewer: None,
            shortcuts: None,
            settings: None,
            console: None,
            diagnostics: None,
            overview: None,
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
            pair: None,
            pane_ratio: 0.5,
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
        self.commands = None;
        self.form.leave_connection_form();
        self.retry = None;
        self.forwarding = None;
        self.paste = None;
        self.find = None;
        self.equipment.visible = false;
        self.language.open = false;
        self.switch_pane(id);
        self.pair = self
            .pair
            .filter(|pair| id.is_some_and(|id| pair.contains(&id)));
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
            Target::Local | Target::Serial(_) => None,
            Target::Saved(login) => Some(login.profile().clone()),
            Target::Ssh { profile, .. } | Target::RememberKey { profile, .. } => {
                Some(profile.clone())
            }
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
        let serial = matches!(target, Target::Serial(_));
        let retry_login = match &target {
            Target::Saved(login) => login.server_reference(),
            _ => save_password.as_ref().and_then(|save| save.server_reference()),
        };
        let reuse = self.retry.take().and_then(|id| {
            self.tabs.iter_mut().find(|t| {
                t.id == id
                    && t.state.closed()
                    && t.session.serial.is_some() == serial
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
            tab.retry_login = retry_login;
            tab.options = options;
            tab.save_password = save_password;
            tab.capture = None;
            tab.session = session;
            tab.metrics = Default::default();
            tab.tunnels.clear();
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
            tab.retry_login = retry_login;
            tab.options = options;
            tab.save_password = save_password;
            self.tabs.push(tab);
        }
        self.switch(Some(id), window, cx);
        let tab = self.current().unwrap();
        self.watch_latency(tab, cx);
        let route = tab.route.clone();
        let mut folders = tab
            .profile
            .as_ref()
            .filter(|_| !tab.file_only)
            .map(|p| terminal::Folders::new(&p.host));
        cx.spawn(async move |_, cx| {
            let mut pending = None;
            let mut deadline = None;
            loop {
                let flush = match deadline {
                    Some(at) => {
                        terminal::Worker::update_due(
                            at,
                            &events,
                            &mut pending,
                            cx.background_executor(),
                        )
                        .await
                    }
                    None => false,
                };
                if !flush && pending.is_none() {
                    pending = events.recv().await.ok();
                }
                let mut parse = None;
                let (view, id) = route.owner();
                let exists = view.update(cx, |this, cx| {
                    let visible = this.pane_visible(id);
                    let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == attempt) else {
                        return false;
                    };
                    if flush {
                        let screen = tab.screen.clone();
                        parse = Some(cx.background_executor().spawn(async move {
                            let start = std::time::Instant::now();
                            let reply = screen.finish_update(visible);
                            (reply, 0, start.elapsed(), None, None)
                        }));
                        return true;
                    }
                    let Some(event) = pending.take() else {
                        return false;
                    };
                    let redraw = this.active == Some(id)
                        || (this.overview.is_some()
                            && !matches!(event, Event::Output(_) | Event::FilePage(_)))
                        || this.pair.is_some_and(|p| p.contains(&id))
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
                                tab.watch = None;
                                tab.steps = None;
                                tab.tunnels.clear();
                                this.pair = this.pair.filter(|p| !p.contains(&id));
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
                                if let Some(capture) = &mut tab.capture {
                                    capture.stop();
                                }
                                tab.save_password = None;
                                tab.trust = None;
                                tab.challenge = None;
                                tab.error = tab.state_message(&state);
                                tab.files.layout = files::Layout::Terminal;
                                tab.files.set_interrupted(vec![]);
                                tab.files.disconnect();
                            }
                            tab.state = state;
                            if tab.state.ready() {
                                if let Some((layout, width)) = tab.restore_files.take() {
                                    tab.files.restored_split = Some(width);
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
                            if tab.watch.as_mut().is_some_and(|watch| watch.output(&packets)) {
                                cx.notify();
                            }
                            if let Some(run) = &mut tab.steps {
                                run.output(&packets);
                            }
                            let mut tracker = folders.take();
                            if let Some(capture) = &mut tab.capture {
                                capture.output(&packets);
                            }
                            parse = Some(cx.background_executor().spawn(async move {
                                let count = packets.iter().map(|p| p.len() as u64).sum::<u64>();
                                let start = std::time::Instant::now();
                                if let Some(tracker) = &mut tracker {
                                    for packet in &packets {
                                        tracker.feed(packet);
                                    }
                                }
                                let reply = screen.parse(packets, visible);
                                let deadline = screen.with(|s| s.update_deadline());
                                (reply, count, start.elapsed(), deadline, tracker)
                            }));
                            return true;
                        }
                        Event::DirectoryChanged(path) => tab.relay_arrived(path),
                        Event::FilePage(page) => tab.files.page(page),
                        Event::Files(list) => {
                            tab.receive_listing(list);
                            tab.refresh_remote_filter(cx);
                            tab.finish_follow();
                        }
                        Event::TransferOutcome(outcome) => {
                            reload_local |= tab.finish_copy(outcome, this.active == Some(id));
                        }
                        Event::TransferCancelled => {
                            reload_local |= tab.files.was_downloading();
                            tab.stop_copy(None);
                        }
                        Event::Interrupted(rows) => tab.files.set_interrupted(rows),
                        Event::FileError(error) => {
                            reload_local |= tab.files.was_downloading();
                            tab.stop_copy(Some(error));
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
                    let (reply, count, duration, next_deadline, tracker) = task.await;
                    let report = tracker.and_then(|mut tracker| {
                        let report = tracker.report.take();
                        folders = Some(tracker);
                        report
                    });
                    deadline = next_deadline;
                    let (view, id) = route.owner();
                    let exists = view.update(cx, |this, cx| {
                        let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == attempt)
                        else {
                            return false;
                        };
                        tab.metrics.parsed(count, duration);
                        if let Some(report) = report {
                            tab.report_directory(
                                report,
                                this.active == Some(id) && this.text_editor.is_none(),
                            );
                        }
                        if !flush || !matches!(&pending, Some(Event::State(s)) if s.closed()) {
                            tab.send(reply);
                        }
                        if this.pane_visible(id) {
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(exists, Ok(true)) {
                        break;
                    }
                    if !flush && (pending.is_none() || matches!(pending, Some(Event::Output(_)))) {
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
                    this.pair = this.pair.filter(|p| !p.contains(&id));
                    tab.state = SessionState::Failed(rusterm_session::SessionError {
                        kind: rusterm_session::Failure::Worker,
                        host_keys: None,
                        detail: "Event stream closed".into(),
                    });
                    tab.save_password = None;
                    tab.watch = None;
                    tab.steps = None;
                    tab.tunnels.clear();
                    tab.error = tab.state.message().map(String::from);
                    if let Some(capture) = &mut tab.capture {
                        capture.stop();
                    }
                    tab.trust = None;
                    tab.challenge = None;
                    tab.files.layout = files::Layout::Terminal;
                    tab.files.disconnect();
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
        let partner = self
            .pair
            .filter(|p| p.contains(&id))
            .and_then(|p| p.into_iter().find(|&other| other != id));
        if partner.is_some() {
            self.pair = None;
        }
        self.strip.remove(i);
        let sibling = self.panes.detach(id);
        if self.active == Some(id) {
            let next = partner
                .or(sibling)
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
            .gap_1()
            .pl_0()
            .pr_2()
            .child(tabs)
            .child(
                Button::new("new-local")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .when(
                        self.tabs.is_empty() || w.viewport_size().width >= px(1000.),
                        |b| {
                            b.label(if cfg!(windows) {
                                "PowerShell"
                            } else {
                                tr::local_shell()
                            })
                        },
                    )
                    .accessibility_label(tr::local_shell())
                    .tooltip(format!(
                        "{} ({})",
                        tr::local_shell(),
                        Binding::Local.hint(cx)
                    ))
                    .on_click(cx.listener(|this, _, w, cx| this.start(Target::Local, w, cx))),
            )
            .child(
                Button::new("new")
                    .ghost()
                    .small()
                    .label("SSH")
                    .accessibility_label(tr::new_server())
                    .tooltip(format!("{} ({})", tr::new_server(), Binding::New.hint(cx)))
                    .on_click(cx.listener(|this, _, w, cx| this.switch(None, w, cx))),
            )
            .when_some(
                self.current()
                    .filter(|t| t.profile.is_some() && t.shell_ready()),
                |r, t| r.child(self.file_modes(t, w, cx)),
            )
    }

    fn shortcuts(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        if self.console.is_some() {
            if event.keystroke.key == "escape" {
                self.close_console(w, cx);
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.log_viewer.is_some() {
            self.log_key(event, w, cx);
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
        if self.modem.is_some() {
            if event.keystroke.key == "escape" {
                self.exit_modem(w, cx);
                cx.stop_propagation();
                w.prevent_default();
            }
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
        if self.overview.is_some() {
            self.overview_key(event, w, cx);
            return;
        }
        if self.diagnostics.is_some() {
            self.diagnostic_key(event, w, cx);
            return;
        }
        if self.settings.is_some() {
            if event.keystroke.key == "escape" {
                self.exit_settings(w, cx);
            } else if self.settings.as_ref().is_some_and(|r| r.dav.is_some()) {
                return;
            } else {
                self.library_key(event, cx);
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
        if self.paste.is_some() {
            let confirm = k.key == "enter"
                && k.modifiers.control
                && !k.modifiers.shift
                && !k.modifiers.alt
                && !k.modifiers.platform;
            if confirm || k.key == "escape" {
                if !event.is_held {
                    self.finish_paste(confirm, w, cx);
                }
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if !(k.key == "tab" && k.modifiers.control) {
                return;
            }
        }
        if self.commands.is_some() {
            self.command_keys(event, w, cx);
            return;
        }
        if self.active.is_none()
            && !self.equipment.visible
            && !self.language.open
            && self.tmux_key(event, w, cx)
        {
            return;
        }
        if self.current().is_some_and(|tab| tab.challenge.is_some())
            && k.key != "escape"
            && !(k.modifiers.control && k.key == "tab")
        {
            return;
        }
        if self.bookmark_key(k, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        let action = binding(k, cx);
        if action == Some(Binding::Settings) && self.commands_allowed() {
            self.open_shortcuts(w, cx);
        } else if action == Some(Binding::Commands) && self.commands_allowed() {
            self.open_commands(!k.modifiers.shift, w, cx);
        } else if self.language.open && k.key == "escape" {
            self.language.open = false;
            cx.notify();
        } else if k.key == "escape"
            && (self.finish_relay(false, w, cx)
                || self.finish_drop(false, w, cx)
                || self.cancel_change(w, cx))
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        } else if action == Some(Binding::Local) && self.commands_allowed() {
            self.start(Target::Local, w, cx);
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
        } else if self.paste.is_none()
            && self.find.is_none()
            && self.focus.is_focused(w)
            && k.modifiers.control
            && k.modifiers.shift
            && !k.modifiers.alt
            && k.key == "e"
            && (self.pair.is_some() || self.neighbor().is_some())
            && self
                .current()
                .is_some_and(|t| t.shell_ready() && t.files.layout == files::Layout::Terminal)
        {
            self.toggle_pair(w, cx);
        } else if self.paste.is_none()
            && k.key == "f6"
            && !k.modifiers.control
            && !k.modifiers.alt
            && let Some(partner) = self.beside()
        {
            self.switch(Some(partner), w, cx);
        } else if self.tab_shortcut(action, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        } else if k.modifiers.control && k.key == "tab" && self.choosing_pane() {
            self.pick_adjacent(k.modifiers.shift, w, cx);
        } else if k.modifiers.control && k.key == "tab" && !self.tabs.is_empty() {
            self.cycle(k.modifiers.shift, w, cx);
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
        let show_navigation = self.in_workspace();
        let content = if let Some(log) = &self.log_viewer {
            self.log_view(log, cx).into_any_element()
        } else if let Some(editor) = &self.text_editor {
            self.text_page(editor, cx).into_any_element()
        } else if let Some(form) = &self.broadcast {
            self.broadcast_page(form, cx).into_any_element()
        } else if let Some(library) = &self.snippets {
            self.snippet_page(library, cx).into_any_element()
        } else if let Some(dialog) = &self.modem {
            dialog.page(cx).into_any_element()
        } else if let Some(review) = &self.host_review {
            self.host_key_page(review, cx).into_any_element()
        } else if let Some(form) = &self.console {
            form.page(cx).into_any_element()
        } else if let Some(panel) = &self.forwarding {
            self.tunnel_page(panel, cx).into_any_element()
        } else if let Some(panel) = &self.overview {
            self.overview_page(panel, cx).into_any_element()
        } else if let Some(panel) = &self.diagnostics {
            self.diagnostic_page(panel, cx).into_any_element()
        } else if let Some(review) = &self.settings {
            self.settings_page(review, cx).into_any_element()
        } else if let Some(editor) = &self.shortcuts {
            self.shortcut_page(editor, cx).into_any_element()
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
                None => {
                    self.sync_password_field(window, cx);
                    self.connect_page(window, cx).into_any_element()
                }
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
                Some(tab) => self.terminal_workspace(tab, window, cx),
            }
        };
        column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(colors(cx).palette.background))
            .text_color(rgb(colors(cx).palette.text))
            .text_size(px(14.))
            .capture_key_down(cx.listener(Self::shortcuts))
            .relative()
            .child(self.title(window, cx))
            .children(self.launch_banner(window, cx))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap_0()
                    .when(show_navigation && self.paste.is_none(), |r| {
                        r.child(self.rail(cx))
                    })
                    .child(
                        column()
                            .flex_1()
                            .when(show_navigation, |d| d.child(self.header(window, cx)))
                            .when(show_navigation && self.language.open, |d| {
                                d.child(self.language_options(cx))
                            })
                            .when(show_navigation && self.commands.is_none(), |root| {
                                root.children(self.layout_notice(cx))
                            })
                            .child(content),
                    ),
            )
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
            .when(self.editor.is_none(), |d| d.child(self.footer(window, cx)))
            .when_some(self.commands.as_ref(), |d, menu| {
                d.child(self.command_overlay(menu, cx))
            })
    }
}

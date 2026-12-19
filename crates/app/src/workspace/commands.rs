use super::*;
use gpui_kit::component::input::{MoveDown, MoveEnd, MoveHome, MovePageDown, MovePageUp, MoveUp};
use gpui_kit::{base::TestSupportExt as _, component::input::InputEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Ssh,
    Sftp,
    TerminalFolder,
    Follow(bool),
    Library,
    Recent(usize),
    Serial,
    Local,
    Equipment,
    Trzsz,
    Modem,
    Tunnels,
    Steps,
    Snippets,
    Broadcast,
    Jump,
    Record,
    Appearance,
    Shortcuts,
    Settings,
    Diagnostics,
    SaveLayout,
    ExportWorkspace(bool),
    ReviewFolder { local: bool },
    ImportWorkspace,
    ClearLayout,
    NewWindow,
    Detach,
    MoveWindow(usize),
    Language,
    Find,
    Pin,
    Zoom,
    Layout(files::Layout),
    Tab(usize),
    Server(usize, i64),
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::NewWindow => tr::new_window(),
            Self::Detach => tr::detach_window(),
            Self::MoveWindow(_) => tr::move_window(),
            Self::Ssh => tr::new_server(),
            Self::Sftp => tr::sftp_dedicated(),
            Self::TerminalFolder => tr::terminal_folder(),
            Self::Follow(false) => tr::follow_terminal(),
            Self::Follow(true) => tr::stop_follow(),
            Self::Library => tr::servers(),
            Self::Recent(_) => tr::recent(),
            Self::Serial => tr::serial_title(),
            Self::Local => tr::local_shell(),
            Self::Equipment => tr::equipment(),
            Self::Trzsz => tr::trzsz_title(),
            Self::Modem => tr::modem_title(),
            Self::Tunnels => tr::port_forwarding(),
            Self::Steps => tr::steps_open(),
            Self::Snippets => tr::snippets(),
            Self::Broadcast => tr::broadcast(),
            Self::Jump => tr::jump_start(),
            Self::Record => tr::record_title(),
            Self::Appearance => tr::appearance(),
            Self::Language => tr::switch_language(),
            Self::Shortcuts => tr::shortcuts(),
            Self::Settings => tr::portable_settings(),
            Self::Diagnostics => tr::diagnostics(),
            Self::SaveLayout => tr::save_layout(),
            Self::ExportWorkspace(false) => tr::workspace_export(),
            Self::ExportWorkspace(true) => tr::workspace_export_paths(),
            Self::ReviewFolder { local: true } => tr::workspace_local(),
            Self::ReviewFolder { local: false } => tr::workspace_remote(),
            Self::ImportWorkspace => tr::workspace_import(),
            Self::ClearLayout => tr::clear_layout(),
            Self::Find => tr::open_find(),
            Self::Pin => tr::toggle_pin(),
            Self::Zoom => tr::toggle_zoom(),
            Self::Layout(files::Layout::Terminal) => tr::terminal(),
            Self::Layout(files::Layout::Together) => tr::terminal_files(),
            Self::Layout(files::Layout::Files) => tr::files(),
            Self::Tab(_) => tr::switch_tab(),
            Self::Server(..) => tr::server(),
        }
    }

    fn detail(self) -> (&'static str, IconName, Option<Binding>) {
        use IconName::*;
        match self {
            Self::NewWindow => ("new window новое окно", Plus, None),
            Self::Detach => ("detach отделить", PanelRight, None),
            Self::MoveWindow(_) => ("move перенос", PanelRight, None),
            Self::Ssh => ("SSH", Plus, Some(Binding::New)),
            Self::Sftp => ("SFTP dedicated transfer файлы передача", FolderOpen, None),
            Self::TerminalFolder => ("SFTP cwd OSC7 папка терминала", FolderOpen, None),
            Self::Follow(_) => ("SFTP follow cwd следить", SquareTerminal, None),
            Self::ExportWorkspace(_) => ("workspace windows сохранить окна", PanelRight, None),
            Self::ReviewFolder { local: true } => {
                ("workspace local folder папка", FolderOpen, None)
            }
            Self::ReviewFolder { local: false } => {
                ("workspace remote folder папка", FolderOpen, None)
            }
            Self::ImportWorkspace => ("workspace windows открыть окна", FolderOpen, None),
            Self::SaveLayout => ("startup save layout сохранить раскладку", PanelRight, None),
            Self::ClearLayout => ("startup forget layout забыть раскладку", PanelRight, None),
            Self::Library => ("hosts", HardDrive, None),
            Self::Recent(_) => ("", HardDrive, None),
            Self::Shortcuts => ("hotkeys клавиши", Settings2, Some(Binding::Settings)),
            Self::Serial => ("COM UART USB serial", SquareTerminal, None),
            Self::Local => ("PowerShell PTY", SquareTerminal, Some(Binding::Local)),
            Self::Equipment => ("devices", FolderClosed, None),
            Self::Trzsz => ("trz tsz Trzsz transfer", HardDrive, None),
            Self::Modem => ("rz sz ZMODEM transfer", HardDrive, None),
            Self::Tunnels => ("ssh tunnels socks5 туннели", Globe, None),
            Self::Steps => ("steps json commands сценарий команды", SquareTerminal, None),
            Self::Snippets => ("snippets commands шаблоны команды", SquareTerminal, None),
            Self::Broadcast => ("broadcast рассылка", SquareTerminal, None),
            Self::Jump => ("proxyjump bastion промежуточный", Globe, None),
            Self::Record => ("record output запись вывода", SquareTerminal, None),
            Self::Appearance => ("font theme color", Palette, None),
            Self::Diagnostics => (
                "diagnostics performance latency stats метрики задержки",
                SquareTerminal,
                None,
            ),
            Self::Settings => (
                "settings import export настройки импорт экспорт",
                Settings2,
                None,
            ),
            Self::Language => ("english русский", Globe, None),
            Self::Find => ("search", Search, Some(Binding::Find)),
            Self::Pin => ("pin", SquareTerminal, Some(Binding::Pin)),
            Self::Zoom => ("zoom", Maximize, Some(Binding::Zoom)),
            Self::Layout(_) => ("sftp", PanelRight, None),
            Self::Tab(_) | Self::Server(..) => ("", SquareTerminal, None),
        }
    }
}

pub(super) struct Palette {
    quick: bool,
    query: Entity<InputState>,
    previous: Option<FocusHandle>,
    filtered: Option<SharedString>,
    rows: Vec<Action>,
    recent: Vec<Profile>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    _change: Subscription,
}

impl Workspace {
    pub(super) fn in_workspace(&self) -> bool {
        self.editor.is_none()
            && self.console.is_none()
            && self.forwarding.is_none()
            && self.host_review.is_none()
            && self.snippets.is_none()
            && self.broadcast.is_none()
            && self.text_editor.is_none()
            && self.log_viewer.is_none()
            && self.shortcuts.is_none()
            && self.settings.is_none()
            && self.diagnostics.is_none()
            && self.modem.is_none()
            && self.overview.is_none()
    }

    pub(super) fn commands_allowed(&self) -> bool {
        self.in_workspace()
            && self.paste.is_none()
            && !self.shutting_down
            && !self.choosing_pane()
            && self
                .current()
                .is_none_or(|t| t.trust.is_none() && t.challenge.is_none() && !t.files.editing())
    }

    pub(super) fn open_commands(&mut self, quick: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.commands_allowed() || self.commands.is_some() {
            return;
        }
        self.language.open = false;
        let query = field(w, cx, tr::command_hint());
        let change = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_commands(cx);
                cx.notify();
            }
        });
        let previous = w.focused(cx);
        query.update(cx, |input, cx| input.focus(w, cx));
        self.commands = Some(Palette {
            quick,
            query,
            previous,
            filtered: None,
            rows: Vec::new(),
            recent: self.profiles.recent.clone(),
            cursor: 0,
            scroll: UniformListScrollHandle::default(),
            _change: change,
        });
        self.filter_commands(cx);
        cx.notify();
    }

    pub(super) fn refresh_command_language(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &self.commands {
            menu.query.update(cx, |input, cx| {
                input.set_placeholder(tr::command_hint(), w, cx)
            });
            self.refresh_commands(cx);
        }
    }

    pub(super) fn refresh_commands(&mut self, cx: &App) {
        let selected = self
            .commands
            .as_ref()
            .and_then(|p| p.rows.get(p.cursor))
            .copied();
        if let Some(menu) = &mut self.commands {
            menu.filtered = None;
        }
        self.filter_commands(cx);
        if let Some(p) = &mut self.commands
            && let Some(selected) = selected
            && let Some(index) = p.rows.iter().position(|row| match (*row, selected) {
                (Action::Server(_, a), Action::Server(_, b)) => a == b,
                (a, b) => a == b,
            })
        {
            p.cursor = index;
            p.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn filter_commands(&mut self, cx: &App) {
        let Some(palette) = &self.commands else {
            return;
        };
        let text = palette.query.read(cx).value();
        if palette.filtered.as_ref() == Some(&text) {
            return;
        }
        let mut rows = Vec::new();
        if text.len() <= 1024 {
            let query = text.trim().to_lowercase();
            let matches = |value: &str| {
                let text = value.to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            };
            let mut add = |action: Action| {
                if matches(&format!("{} {}", action.label(), action.detail().0)) {
                    rows.push(action);
                }
            };
            for action in [
                Action::Ssh,
                Action::Library,
                Action::Serial,
                Action::Local,
                Action::Equipment,
                Action::Appearance,
                Action::Shortcuts,
                Action::Settings,
                Action::Diagnostics,
                Action::Language,
            ] {
                add(action);
            }
            if self.storage_error.is_none() {
                add(Action::Snippets);
            }
            if self
                .tabs
                .iter()
                .any(|t| t.profile.is_some() && t.shell_ready())
            {
                add(Action::Broadcast);
            }
            if !self.windows.opening() {
                add(Action::NewWindow);
                add(Action::ImportWorkspace);
                if !self.tabs.is_empty() || !self.windows.alone() {
                    add(Action::ExportWorkspace(false));
                    add(Action::ExportWorkspace(true));
                }
                if self.movable() {
                    add(Action::Detach);
                }
            }
            if !self.startup.busy() && self.storage_error.is_none() {
                if !self.tabs.is_empty() {
                    add(Action::SaveLayout);
                }
                if self.startup.present {
                    add(Action::ClearLayout);
                }
            }
            if let Some(tab) = self.current() {
                add(Action::Pin);
                if tab.state.ready()
                    && tab.files.layout != files::Layout::Terminal
                    && !tab.files.busy()
                {
                    if tab.saved_folders.local.is_some() {
                        add(Action::ReviewFolder { local: true });
                    }
                    if tab.saved_folders.remote.is_some() {
                        add(Action::ReviewFolder { local: false });
                    }
                }
                if !tab.file_only
                    && tab.files.layout != files::Layout::Files
                    && (tab.state.ready() || tab.state.closed())
                {
                    if tab.shell_ready() && tab.steps.is_none() {
                        add(Action::Steps);
                    }
                    add(Action::Find);
                    if tab.shell_ready() && tab.capture.is_none() {
                        add(Action::Record);
                    }
                    if self.has_split(tab.id) {
                        add(Action::Zoom);
                    }
                }
                if tab.profile.is_some() && tab.shell_ready() {
                    add(Action::Sftp);
                    if tab.files.has_terminal_path() {
                        add(Action::TerminalFolder);
                        add(Action::Follow(tab.files.following()));
                    }
                    add(Action::Trzsz);
                    add(Action::Modem);
                    add(Action::Tunnels);
                    if tab.session.gateway().is_some() {
                        add(Action::Jump);
                    }
                    for layout in [
                        files::Layout::Terminal,
                        files::Layout::Together,
                        files::Layout::Files,
                    ] {
                        if layout != tab.files.layout {
                            add(Action::Layout(layout));
                        }
                    }
                }
            }
            if self.movable() {
                for peer in self.windows.others() {
                    if matches(&format!(
                        "{} {} window {} окно {}",
                        tr::move_window(),
                        peer.number,
                        peer.number,
                        peer.number
                    )) {
                        rows.push(Action::MoveWindow(peer.number));
                    }
                }
            }
            let actions = rows.len();
            for tab in &self.tabs {
                let label = tab.label();
                let port = tab
                    .profile
                    .as_ref()
                    .map(|p| p.port.to_string())
                    .unwrap_or_default();
                if matches(&format!(
                    "{} {label} {port} {}",
                    tr::switch_tab(),
                    tab.state.label()
                )) {
                    rows.push(Action::Tab(tab.id));
                }
            }
            let servers = self.command_servers(&query, palette.quick);
            rows.extend(servers.iter().map(|&(i, id)| Action::Server(i, id)));
            for (index, p) in palette.recent.iter().enumerate() {
                if matches(&format!("{} {} {}", tr::recent(), p.label(), p.port))
                    && !servers
                        .iter()
                        .any(|&(i, _)| self.profiles.saved[i].server.profile == *p)
                {
                    rows.push(Action::Recent(index));
                }
            }
            if palette.quick {
                rows.rotate_left(actions);
            }
        }
        let palette = self.commands.as_mut().unwrap();
        palette.filtered = Some(text);
        palette.rows = rows;
        palette.cursor = 0;
        palette.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn choose_command(&mut self, choice: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.commands.take() else {
            return;
        };
        if let Some(handle) = menu.previous {
            handle.focus(w, cx);
        }
        cx.notify();
        let Some(choice) = choice.filter(|_| self.commands_allowed()) else {
            return;
        };
        match choice {
            Action::NewWindow => self.new_window(false, w, cx),
            Action::Detach => self.new_window(true, w, cx),
            Action::MoveWindow(number) => {
                if let Some(tab) = self.current() {
                    self.move_session(tab.session.id, number, w, cx);
                }
            }
            Action::Ssh => {
                self.form.file_only = false;
                self.switch(None, w, cx);
            }
            Action::Sftp => self.separate_sftp(w, cx),
            Action::TerminalFolder => self.terminal_folder(false, w, cx),
            Action::Follow(active) => {
                if self
                    .current()
                    .is_some_and(|tab| tab.files.following() == active)
                {
                    self.terminal_folder(true, w, cx);
                }
            }
            Action::Serial => self.serial_dialog(None, None, w, cx),
            Action::Local => self.start(Target::Local, w, cx),
            Action::Record => self.ask_to_record(cx),
            Action::Appearance => self.open_colors(w, cx),
            Action::Shortcuts => self.open_shortcuts(w, cx),
            Action::Settings => self.open_settings(w, cx),
            Action::Diagnostics => self.open_diagnostics(w, cx),
            Action::SaveLayout => self.request_layout(true, cx),
            Action::ExportWorkspace(paths) => self.export_workspace(paths, w, cx),
            Action::ReviewFolder { local } => self.review_folder(local, w, cx),
            Action::ImportWorkspace => self.import_workspace(w, cx),
            Action::ClearLayout => self.request_layout(false, cx),
            Action::Equipment => self.show_equipment(w, cx),
            Action::Library => self.open_library(w, cx),
            Action::Recent(index) => {
                if let Some(profile) = menu.recent.get(index)
                    && self.profiles.recent.contains(profile)
                {
                    self.select_command_recent(index, profile, w, cx);
                }
            }
            Action::Language => self.language.open = true,
            Action::Trzsz => self.open_modem(rusterm_session::modem::Protocol::Trzsz, w, cx),
            Action::Modem => self.open_modem(rusterm_session::modem::Protocol::Zmodem, w, cx),
            Action::Tunnels => self.open_tunnels(w, cx),
            Action::Steps => self.load_steps(cx),
            Action::Snippets => self.open_snippets(w, cx),
            Action::Broadcast => self.open_broadcast(w, cx),
            Action::Jump => self.through_current(w, cx),
            Action::Find => self.open_find(w, cx),
            Action::Pin => {
                if let Some(id) = self.active {
                    self.pin_tab(id, cx);
                }
            }
            Action::Zoom => {
                self.toggle_zoom(cx);
            }
            Action::Layout(layout) => self.set_layout(layout, w, cx),
            Action::Tab(id) => {
                if self.tabs.iter().any(|t| t.id == id) {
                    self.switch(Some(id), w, cx);
                }
            }
            Action::Server(_, id) => self.choose_server(id, w, cx),
        }
    }

    fn move_command(&mut self, step: isize, cx: &mut Context<Self>) {
        self.filter_commands(cx);
        if let Some(menu) = &mut self.commands {
            let last = menu.rows.len().saturating_sub(1);
            menu.cursor = menu.cursor.saturating_add_signed(step).min(last);
            menu.scroll
                .scroll_to_item(menu.cursor, ScrollStrategy::Nearest);
            cx.notify();
            cx.stop_propagation();
        }
    }

    pub(super) fn command_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filter_commands(cx);
        let Some(menu) = &mut self.commands else {
            return;
        };
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => self.choose_command(None, w, cx),
            _ if binding(key, cx) == Some(Binding::Commands) => self.choose_command(None, w, cx),
            "enter" => {
                let Some(action) = menu.rows.get(menu.cursor).copied() else {
                    return;
                };
                self.choose_command(Some(action), w, cx);
            }
            "down" => self.move_command(1, cx),
            "up" => self.move_command(-1, cx),
            "pagedown" => self.move_command(6, cx),
            "pageup" => self.move_command(-6, cx),
            "home" => self.move_command(isize::MIN, cx),
            "end" => self.move_command(isize::MAX, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn command_row(&self, index: usize, action: Action, cx: &Context<Self>) -> AnyElement {
        let theme = colors(cx);
        let selected = self.commands.as_ref().is_some_and(|p| p.cursor == index);
        let (key, label, detail, glyph): (ElementId, _, _, _) = match action {
            Action::MoveWindow(number) => (
                ("command-window", number).into(),
                format!("{} {number}", tr::move_window()),
                String::new(),
                IconName::PanelRight,
            ),
            Action::Tab(id) => {
                let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
                    return div().h(px(42.)).into_any_element();
                };
                (
                    ("command-tab", id).into(),
                    tab.label(),
                    format!("{}, {}", action.label(), tab.state.label()),
                    IconName::SquareTerminal,
                )
            }
            Action::Recent(position) => {
                let Some(profile) = self.commands.as_ref().and_then(|p| p.recent.get(position))
                else {
                    return div().h(px(42.)).into_any_element();
                };
                (
                    ("command-recent", position).into(),
                    profile.label(),
                    format!("{}, {} {}", tr::recent(), tr::port(), profile.port),
                    IconName::HardDrive,
                )
            }
            Action::Server(position, id) => {
                let Some(item) = self.profiles.saved.get(position).filter(|s| s.id == id) else {
                    return div().h(px(42.)).into_any_element();
                };
                let server = &item.server;
                let profile = &server.profile;
                let mut detail = format!("{}, {}", profile.label(), profile.port);
                if !server.folder.is_empty() {
                    detail.push_str(&format!(", {}", server.folder));
                }
                (
                    ("command-server", id as usize).into(),
                    server.name.clone(),
                    detail,
                    if server.favorite {
                        IconName::StarFill
                    } else {
                        IconName::HardDrive
                    },
                )
            }
            _ => {
                let (_, icon, shortcut) = action.detail();
                (
                    action.label().into(),
                    action.label().to_string(),
                    shortcut.map(|action| action.hint(cx)).unwrap_or_default(),
                    icon,
                )
            }
        };
        row()
            .id(key)
            .h(px(42.))
            .px_3()
            .gap_2()
            .rounded_md()
            .role(Role::Button)
            .aria_label(format!("{label} {detail}"))
            .aria_selected(selected)
            .cursor_pointer()
            .when(selected, |d| d.bg(rgb(theme.selection)))
            .hover(|d| d.bg(rgb(theme.hover)))
            .child(Icon::new(glyph).small().text_color(rgb(if selected {
                theme.palette.accent
            } else {
                theme.muted
            })))
            .child(div().min_w_0().flex_1().truncate().child(label))
            .child(
                muted(cx)
                    .min_w_0()
                    .max_w(relative(0.52))
                    .truncate()
                    .child(detail),
            )
            .on_click(cx.listener(move |this, _, w, cx| this.choose_command(Some(action), w, cx)))
            .test_support()
            .into_any_element()
    }

    pub(super) fn command_overlay(
        &self,
        palette: &Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let count = palette.rows.len();
        let theme = colors(cx);
        let panel = column()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_command(1, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_command(-1, cx)))
            .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| this.move_command(6, cx)))
            .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| this.move_command(-6, cx)))
            .capture_action(
                cx.listener(|this, _: &MoveHome, _, cx| this.move_command(isize::MIN, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &MoveEnd, _, cx| this.move_command(isize::MAX, cx)),
            )
            .w_full()
            .max_w(px(660.))
            .max_h(px(494.))
            .flex_1()
            .p_2()
            .gap_2()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.border))
            .rounded_lg()
            .child(
                row()
                    .child(
                        Input::new(&palette.query)
                            .id("command-query")
                            .aria_label(tr::command_hint())
                            .prefix(IconName::Search),
                    )
                    .child(
                        icon("close-commands", IconName::Close, tr::close()).on_click(
                            cx.listener(|this, _, w, cx| this.choose_command(None, w, cx)),
                        ),
                    ),
            )
            .child(
                row()
                    .px_2()
                    .child(muted(cx).flex_1().child(tr::command_keys()))
                    .child(muted(cx).child(count.to_string())),
            );
        let overlay = column()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000066))
            .px_4()
            .pt(px(54.))
            .pb_3()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    cx.stop_propagation();
                    this.choose_command(None, w, cx);
                }),
            )
            .child(if count == 0 {
                panel.child(muted(cx).p_3().child(tr::find_none()))
            } else {
                panel.child(
                    uniform_list("command-list", count, move |range, _, cx| {
                        view.update(cx, |this, cx| {
                            let Some(menu) = &this.commands else {
                                return Vec::new();
                            };
                            range
                                .filter_map(|index| {
                                    menu.rows
                                        .get(index)
                                        .map(|row| this.command_row(index, *row, cx))
                                })
                                .collect()
                        })
                    })
                    .track_scroll(&palette.scroll)
                    .min_h_0()
                    .flex_1(),
                )
            });
        deferred(overlay).with_priority(3)
    }
}

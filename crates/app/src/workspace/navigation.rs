use super::*;
use gpui_kit::{base::TestSupportExt as _, component::input::InputEvent};

pub(super) const RAIL: f32 = 44.;

#[derive(Clone)]
enum Action {
    Tab(usize),
    Profile(Profile),
    Saved(i64),
    Connect,
    Library,
    Local,
    Equipment,
    Appearance,
    Layout(files::Layout),
}

struct Choice {
    text: String,
    detail: String,
    glyph: IconName,
    action: Action,
}

pub(super) struct Search {
    input: Entity<InputState>,
    cursor: usize,
    profiles_only: bool,
    matches: Vec<usize>,
    previous: Option<FocusHandle>,
    _subscription: Subscription,
}

impl Workspace {
    pub(super) fn show_equipment(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.switch(None, w, cx);
        self.equipment.visible = true;
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let Some(search) = &self.search else {
            return vec![];
        };
        let query = search.input.read(cx).value().trim().to_lowercase();
        let mut choices = Vec::new();
        let mut add = |text: String, detail: String, glyph: IconName, action: Action| {
            if matches!(action, Action::Saved(_))
                || text.to_lowercase().contains(&query)
                || detail.to_lowercase().contains(&query)
            {
                choices.push(Choice {
                    text,
                    detail,
                    glyph,
                    action,
                });
            }
        };
        if !search.profiles_only {
            for t in &self.tabs {
                add(
                    t.label(),
                    format!("{}, {}", tr::open_tab(), t.state.label()),
                    IconName::SquareTerminal,
                    Action::Tab(t.id),
                );
            }
        }
        for entry in search
            .matches
            .iter()
            .filter_map(|&i| self.profiles.saved.get(i))
        {
            let s = &entry.server;
            let login = format!("{}:{}", s.profile.label(), s.profile.port);
            let detail = if s.folder.is_empty() {
                login
            } else {
                format!("{} · {login}", s.folder)
            };
            add(
                s.name.clone(),
                detail,
                if s.favorite {
                    IconName::StarFill
                } else {
                    IconName::HardDrive
                },
                Action::Saved(entry.id),
            );
        }
        for p in &self.profiles.recent {
            if search.matches.iter().any(|&i| {
                self.profiles
                    .saved
                    .get(i)
                    .is_some_and(|s| s.server.profile == *p)
            }) {
                continue;
            }
            add(
                p.label(),
                format!("{} {}", tr::port(), p.port),
                IconName::HardDrive,
                Action::Profile(p.clone()),
            );
        }
        for (text, glyph, action) in [
            (tr::new_connection(), IconName::Plus, Action::Connect),
            (tr::servers(), IconName::HardDrive, Action::Library),
            (tr::local_shell(), IconName::SquareTerminal, Action::Local),
            (tr::equipment(), IconName::Network, Action::Equipment),
            (tr::appearance(), IconName::Palette, Action::Appearance),
        ] {
            if !search.profiles_only || matches!(action, Action::Connect) {
                add(text.into(), tr::action().into(), glyph, action);
            }
        }
        if !search.profiles_only
            && self
                .current()
                .is_some_and(|t| t.profile.is_some() && t.state.ready())
        {
            for (text, mode) in [
                (tr::terminal(), files::Layout::Terminal),
                (tr::together(), files::Layout::Together),
                (tr::files(), files::Layout::Files),
            ] {
                add(
                    text.into(),
                    "SFTP".into(),
                    IconName::PanelRight,
                    Action::Layout(mode),
                );
            }
        }
        choices
    }

    pub(super) fn refresh_search(&mut self, cx: &App) {
        let Some(search) = &self.search else { return };
        let matches = self.matching_servers(&search.input.read(cx).value().trim().to_lowercase());
        if let Some(search) = &mut self.search {
            search.cursor = 0;
            search.matches = matches;
        }
    }

    pub(super) fn open_search(
        &mut self,
        profiles_only: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.paste.is_some() || self.editor.is_some() {
            return;
        }
        self.language.open = false;
        let input = field(
            w,
            cx,
            if profiles_only {
                tr::server_search()
            } else {
                tr::find_server()
            },
        );
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh_search(cx);
                cx.notify();
            }
        });
        let previous = w.focused(cx);
        input.update(cx, |field, cx| field.focus(w, cx));
        self.search = Some(Search {
            input,
            cursor: 0,
            profiles_only,
            matches: self.matching_servers(""),
            previous,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn dismiss_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = self.search.take() {
            search
                .previous
                .unwrap_or_else(|| self.focus.clone())
                .focus(w, cx);
            cx.notify();
        }
    }

    fn choose(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_search(w, cx);
        match action {
            Action::Tab(id) => self.switch(Some(id), w, cx),
            Action::Saved(id) => self.choose_server(id, w, cx),
            Action::Profile(p) => self.load_profile(&p, w, cx),
            Action::Connect => self.switch(None, w, cx),
            Action::Library => self.open_library(w, cx),
            Action::Local => self.start(Target::Local, w, cx),
            Action::Equipment => self.show_equipment(w, cx),
            Action::Appearance => self.open_colors(w, cx),
            Action::Layout(mode) => self.set_layout(mode, w, cx),
        }
    }

    pub(super) fn search_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => self.dismiss_search(w, cx),
            "up" | "down" => {
                let count = self.choices(cx).len().max(1);
                let search = self.search.as_mut().unwrap();
                let step = if key.key == "down" { 1 } else { count - 1 };
                search.cursor = (search.cursor + step) % count;
                cx.notify();
            }
            "enter" => {
                let index = self.search.as_ref().unwrap().cursor;
                if let Some(choice) = self.choices(cx).into_iter().nth(index) {
                    self.choose(choice.action, w, cx);
                }
            }
            "tab" => {}
            "k" if key.modifiers.control => self.dismiss_search(w, cx),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn search_overlay(
        &self,
        search: &Search,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let scheme = colors(cx);
        let choices = self.choices(cx);
        let visible = if w.viewport_size().height < px(520.) {
            6
        } else {
            9
        };
        let cursor = search.cursor;
        let start = (cursor + 1).saturating_sub(visible);
        let menu = column()
            .w(px(520.))
            .max_w_full()
            .p_2()
            .gap_1()
            .bg(rgb(scheme.palette.panel))
            .border_1()
            .border_color(rgb(scheme.border))
            .shadow_lg()
            .rounded_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Input::new(&search.input)
                    .id("quick-query")
                    .aria_label(tr::find_server()),
            )
            .when(choices.is_empty(), |d| {
                d.child(muted(cx).p_2().child(tr::no_matches()))
            })
            .children(
                choices
                    .into_iter()
                    .enumerate()
                    .skip(start)
                    .take(visible)
                    .map(|(i, choice)| {
                        let selected = i == cursor;
                        row()
                            .id(("quick-result", i))
                            .role(Role::Button)
                            .aria_label(choice.text.clone())
                            .h(px(32.))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(selected, |d| d.bg(rgb(scheme.selection)))
                            .hover(move |d| d.bg(rgb(scheme.hover)))
                            .child(
                                Icon::new(choice.glyph)
                                    .small()
                                    .text_color(rgb(scheme.palette.accent)),
                            )
                            .child(div().min_w_0().flex_1().truncate().child(choice.text))
                            .child(muted(cx).child(choice.detail))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.choose(choice.action.clone(), w, cx)
                            }))
                            .test_support()
                    }),
            );
        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000066))
                .flex()
                .items_start()
                .justify_center()
                .pt(px(54.))
                .px_3()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        cx.stop_propagation();
                        this.dismiss_search(w, cx);
                    }),
                )
                .child(menu),
        )
        .with_priority(3)
    }

    pub(super) fn cycle(&mut self, previous: bool, w: &mut Window, cx: &mut Context<Self>) {
        let n = self.tabs.len();
        if n == 0 {
            return;
        }
        let index = self
            .tabs
            .iter()
            .position(|t| Some(t.id) == self.active)
            .map_or(0, |i| {
                if previous {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                }
            });
        self.switch(Some(self.tabs[index].id), w, cx);
    }

    pub(super) fn title(&self, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let scheme = colors(cx);
        let width = f32::from(w.viewport_size().width);
        let normal = self.editor.is_none() && self.paste.is_none();
        let brand = row()
            .px_2()
            .child(Icon::new(IconName::SquareTerminal).text_color(rgb(scheme.palette.accent)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Rusterm"))
            .when(width >= 1060., |r| {
                r.child(muted(cx).ml_3().child(tr::infrastructure()))
            });
        gpui_kit::component::TitleBar::new()
            .child(brand)
            .when(normal, |title| {
                title.child(
                    row()
                        .gap_1()
                        .occlude()
                        .when(width >= 840., |r| {
                            r.child(
                                icon("previous-tab", IconName::ArrowLeft, tr::previous_tab())
                                    .disabled(self.tabs.is_empty())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.cycle(true, w, cx)),
                                    ),
                            )
                            .child(
                                icon("next-tab", IconName::ArrowRight, tr::next_tab())
                                    .disabled(self.tabs.is_empty())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.cycle(false, w, cx)),
                                    ),
                            )
                        })
                        .child(
                            row()
                                .id("quick-open")
                                .role(Role::Button)
                                .aria_label(tr::find_server())
                                .cursor_pointer()
                                .w(px((width * 0.31).clamp(150., 470.)))
                                .h(px(26.))
                                .rounded_md()
                                .px_2()
                                .gap_1()
                                .bg(rgb(scheme.palette.background))
                                .border_1()
                                .border_color(rgb(scheme.border))
                                .hover(move |d| d.border_color(rgb(scheme.palette.accent)))
                                .child(
                                    Icon::new(IconName::Search)
                                        .small()
                                        .text_color(rgb(scheme.muted)),
                                )
                                .child(
                                    muted(cx)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(tr::find_server()),
                                )
                                .child(muted(cx).child("Ctrl K"))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.open_search(false, w, cx)),
                                )
                                .test_support(),
                        ),
                )
            })
            .child(
                row()
                    .gap_1()
                    .min_w_0()
                    .pr_2()
                    .occlude()
                    .when_some(self.equipment.background_progress(), |r, text| {
                        r.child(
                            muted(cx)
                                .min_w_0()
                                .max_w(px((width - 650.).clamp(0., 260.)))
                                .truncate()
                                .child(text),
                        )
                    })
                    .when(normal, |r| {
                        r.child(self.language_button(cx)).child(
                            icon("colors", IconName::Palette, tr::appearance())
                                .on_click(cx.listener(|this, _, w, cx| this.open_colors(w, cx))),
                        )
                    }),
            )
    }

    pub(super) fn rail(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let scheme = colors(cx);
        let rail_button =
            |id: &'static str, glyph: IconName, label: &'static str, selected: bool| {
                icon(id, glyph, label)
                    .aria_selected(selected)
                    .when(selected, |b| {
                        b.bg(rgb(scheme.selection))
                            .text_color(rgb(scheme.palette.accent))
                    })
            };
        column()
            .w(px(RAIL))
            .flex_shrink_0()
            .items_center()
            .py_2()
            .gap_3()
            .border_r_1()
            .border_color(rgb(scheme.border))
            .bg(rgb(scheme.palette.panel))
            .child(
                rail_button(
                    "servers",
                    IconName::HardDrive,
                    tr::servers(),
                    self.active.is_none() && !self.equipment.visible,
                )
                .on_click(cx.listener(|this, _, w, cx| this.open_library(w, cx))),
            )
            .child(
                rail_button(
                    "local",
                    IconName::SquareTerminal,
                    tr::local_shell(),
                    self.current().is_some_and(|t| t.profile.is_none()),
                )
                .on_click(cx.listener(|this, _, w, cx| this.start(Target::Local, w, cx))),
            )
            .child(
                rail_button(
                    "remote-files",
                    IconName::FolderOpen,
                    tr::files(),
                    self.current()
                        .is_some_and(|t| t.files.layout != files::Layout::Terminal),
                )
                .on_click(cx.listener(|this, _, w, cx| {
                    let target = this
                        .current()
                        .filter(|t| t.profile.is_some() && t.state.ready())
                        .or_else(|| {
                            this.tabs
                                .iter()
                                .rev()
                                .find(|t| t.profile.is_some() && t.state.ready())
                        })
                        .map(|t| t.id);
                    if let Some(id) = target {
                        this.switch(Some(id), w, cx);
                        this.set_layout(files::Layout::Files, w, cx);
                    } else {
                        this.open_search(true, w, cx);
                    }
                })),
            )
            .child(
                rail_button(
                    "show-transfers",
                    IconName::PanelBottom,
                    tr::transfers(),
                    self.tabs.iter().any(|t| t.files.transferring()),
                )
                .disabled(
                    !self
                        .tabs
                        .iter()
                        .any(|t| t.state.ready() && t.files.has_transfers()),
                )
                .on_click(cx.listener(|this, _, w, cx| this.show_transfers(w, cx))),
            )
            .child(
                rail_button(
                    "equipment",
                    IconName::Network,
                    tr::equipment(),
                    self.equipment.visible,
                )
                .on_click(cx.listener(|this, _, w, cx| this.show_equipment(w, cx))),
            )
    }
}

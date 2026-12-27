use super::*;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::WindowExt;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use rusterm_terminal::{Key, Size as GridSize, Style};
use rusterm_terminal::{Mouse, SelectionUnit};

pub(super) mod find;
#[cfg(test)]
mod tests;

mod folders;
pub(super) use folders::{Folders, Report};
mod metrics;
mod panes;
mod worker;
use metrics::Metrics;
use rusterm_terminal::CursorShape;
pub(super) use worker::{Worker, output_batch};

fn rect(window: &mut Window, origin: Point<Pixels>, width: f32, height: f32, color: u32) {
    window.paint_quad(fill(
        Bounds::new(origin, size(px(width), px(height))),
        rgb(color),
    ));
}

// GPUI stores decoration runs inline. Bound the number of shaped lines per tab
// even when each cell in a large viewport has a different color.
const MAX_LINES: usize = 512 * 1024 / size_of::<ShapedLine>();

#[derive(Default)]
pub(super) struct FrameCache {
    rows: Vec<Vec<Span>>,
    retained: usize,
    #[cfg(test)]
    shaped: usize,
    #[cfg(test)]
    sample: Option<(std::time::Duration, std::time::Duration)>,
    metrics: Metrics,
}

struct Span {
    col: usize,
    width: usize,
    style: Style,
    text: Glyphs,
}

enum Glyphs {
    Blank,
    Cached(Box<ShapedLine>),
    Uncached(SharedString),
}

fn shape(value: SharedString, style: Style, metrics: &Metrics, window: &Window) -> ShapedLine {
    let mut face = font(metrics.family.clone());
    if style.bold {
        face.weight = FontWeight::BOLD;
    }
    if style.italic {
        face.style = FontStyle::Italic;
    }
    let text = TextRun {
        font: face,
        len: value.len(),
        color: rgb(style.fg).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let force = value.is_ascii().then(|| px(metrics.cell));
    window
        .text_system()
        .shape_line(value, px(metrics.size), &[text], force)
}

impl FrameCache {
    fn update(&mut self, screen: &Worker, focused: bool, window: &Window) {
        let height = usize::from(screen.size().rows);
        let reset = self.rows.len() != height;
        if reset {
            self.rows.clear();
            self.rows.resize_with(height, Vec::new);
            self.retained = 0;
        }
        for (index, runs) in screen.snapshot(focused, reset) {
            let row = &mut self.rows[index];
            self.retained -= row
                .iter()
                .filter(|s| matches!(s.text, Glyphs::Cached(_)))
                .count();
            row.truncate(runs.len());
            for (slot, run) in runs.into_iter().enumerate() {
                if let Some(span) = row.get_mut(slot)
                    && let Glyphs::Cached(line) = &span.text
                    && self.retained < MAX_LINES
                    && span.style == run.style
                    && line.text.as_ref() == run.text.as_str()
                {
                    span.col = run.col;
                    span.width = run.width;
                    self.retained += 1;
                    continue;
                }
                let text = if run.text.trim().is_empty() {
                    Glyphs::Blank
                } else if self.retained < MAX_LINES {
                    self.retained += 1;
                    #[cfg(test)]
                    {
                        self.shaped += 1;
                    }
                    Glyphs::Cached(Box::new(shape(
                        run.text.into(),
                        run.style,
                        &self.metrics,
                        window,
                    )))
                } else {
                    Glyphs::Uncached(run.text.into())
                };
                let span = Span {
                    col: run.col,
                    width: run.width,
                    style: run.style,
                    text,
                };
                if let Some(old) = row.get_mut(slot) {
                    *old = span;
                } else {
                    row.push(span);
                }
            }
        }
    }

    fn paint(
        &self,
        background: u32,
        cursor: u32,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cell = self.metrics.cell;
        let line_height = self.metrics.line;
        let stroke = (self.metrics.scale * 1.5).round().max(1.) / self.metrics.scale;
        for (index, row) in self.rows.iter().enumerate() {
            for run in row {
                let start =
                    origin + point(px(run.col as f32 * cell), px(index as f32 * line_height));
                let style = run.style;
                let width = run.width as f32 * cell;
                if style.bg != background {
                    rect(window, start, width, line_height, style.bg);
                }
                if style.underline {
                    rect(
                        window,
                        start + point(px(0.), px(line_height - 2.)),
                        width,
                        1.,
                        style.fg,
                    );
                }
                if style.strike {
                    rect(
                        window,
                        start + point(px(0.), px(line_height * 0.5)),
                        width,
                        1.,
                        style.fg,
                    );
                }

                match style.cursor {
                    Some(CursorShape::Beam) => rect(window, start, stroke, line_height, cursor),
                    Some(CursorShape::Underline) => rect(
                        window,
                        start + point(px(0.), px(line_height - stroke)),
                        width,
                        stroke,
                        cursor,
                    ),
                    _ => {}
                }
                let line = match &run.text {
                    Glyphs::Blank => continue,
                    Glyphs::Cached(line) => &**line,
                    Glyphs::Uncached(value) => &shape(value.clone(), style, &self.metrics, window),
                };
                let _ = line.paint(start, px(line_height), TextAlign::Left, None, window, cx);
            }
        }
    }
}

pub(super) struct Preview {
    screen: Worker,
    frame: FrameCache,
}

impl Default for Preview {
    fn default() -> Self {
        let mut screen = Screen::default();
        screen.resize(GridSize { cols: 48, rows: 2 });
        screen.feed(b"$ cd /srv/app\r\n$ ls -lh ");
        Self {
            screen: Worker::new(screen),
            frame: FrameCache::default(),
        }
    }
}

impl Preview {
    pub(super) fn paint(
        &mut self,
        colors: rusterm_terminal::TerminalColors,
        text: &rusterm_session::appearance::Typography,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.screen.with(|screen| screen.set_colors(colors));
        self.frame.configure(&self.screen, text, bounds.size, w);
        self.frame.update(&self.screen, true, w);
        self.frame
            .paint(colors.background, colors.cursor, bounds.origin, w, cx);
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Copy,
    CopyPassword,
    Paste,
    EditPaste,
    SelectAll,
}

gpui::actions!(terminal, [SendTab, SendBackTab]);

pub(crate) fn init(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("tab", SendTab, Some("Terminal")),
        gpui::KeyBinding::new("shift-tab", SendBackTab, Some("Terminal")),
    ]);
}

impl Workspace {
    fn edit_terminal(&mut self, action: Edit, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        match action {
            Edit::Copy => {
                if let Some(text) = tab.screen.selected() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    w.push_notification(Notification::success(tr::text_copied()), cx);
                }
            }
            Edit::CopyPassword => self.copy_terminal_password(w, cx),
            Edit::Paste | Edit::EditPaste if tab.shell_ready() => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.paste_text(text, matches!(action, Edit::EditPaste), w, cx);
            }
            Edit::Paste | Edit::EditPaste => return,
            Edit::SelectAll => tab.screen.with(Screen::select_all),
        }
        cx.notify();
    }

    fn mouse(
        &mut self,
        id: usize,
        position: Point<Pixels>,
        action: Mouse,
        clicks: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let offset = position - tab.origin;
        let metrics = &tab.terminal.metrics;
        let col = f32::from(offset.x).max(0.) / metrics.cell.max(1.);
        let row = (f32::from(offset.y).max(0.) / metrics.line.max(1.)) as usize;
        let ready = tab.state.ready();
        let data = tab.screen.with(|screen| {
            if !modifiers.shift && ready && screen.reports_mouse() {
                return screen.mouse(action, col as usize, row, modifiers.control, modifiers.alt);
            }
            match action {
                Mouse::Wheel(lines) => screen.scroll(lines),
                Mouse::Press | Mouse::Drag => {
                    let need_block = modifiers.alt;
                    screen.select(
                        col as usize,
                        row,
                        col.fract() >= 0.5,
                        action == Mouse::Press,
                        need_block,
                    );
                    match clicks {
                        2 => screen.expand_selection(SelectionUnit::Word),
                        3.. => screen.expand_selection(SelectionUnit::Line),
                        _ => {}
                    }
                    None
                }
                Mouse::Release => None,
            }
        });
        if let Some(bytes) = data {
            tab.send(bytes);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.choosing_pane() {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        let find_open = self.find.is_some();
        let Some(tab) = self.current_mut() else {
            return;
        };
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.platform {
            return;
        }
        let chord = m.control && m.shift;
        if binding(key, cx) == Some(Binding::Find) {
            self.open_find(w, cx);
        } else if key.key == "escape" && find_open {
            self.close_find(w, cx);
        } else if m.control
            && key.key == "c"
            && (m.shift || (!m.alt && tab.screen.with(|screen| screen.has_selection())))
        {
            if !event.is_held {
                self.edit_terminal(Edit::Copy, w, cx);
            }
        } else if m.control && m.alt && !m.shift && key.key == "v" {
            self.edit_terminal(Edit::EditPaste, w, cx);
        } else if (m.shift && key.key == "insert")
            || (chord && key.key == "v")
            || (cfg!(windows)
                && m.control
                && !m.alt
                && key.key == "v"
                && tab.session.serial.is_none()
                && tab.screen.with(|screen| !screen.alternate_screen()))
        {
            if !event.is_held {
                self.edit_terminal(Edit::Paste, w, cx);
            }
        } else if event.is_held && m.control && key.key == "enter" {
            w.prevent_default();
            cx.stop_propagation();
            return;
        } else if m.shift && matches!(key.key.as_str(), "pageup" | "pagedown") {
            let delta = if key.key == "pageup" { 1 } else { -1 };
            tab.screen.with(|screen| {
                let _ = screen.scroll(delta * i32::from(screen.size().rows));
            });
        } else if let Some(data) = tab.screen.with(|screen| {
            let data = screen.key(Key {
                name: &key.key,
                text: key.key_char.as_deref(),
                ctrl: m.control,
                shift: m.shift,
                alt: m.alt,
            })?;
            screen.bottom();
            Some(data)
        }) {
            tab.send(data);
        } else {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn terminal_surface(
        &self,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let id = tab.id;
        let active = self.active == Some(id);
        let surface = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                view.update(cx, |this, cx| {
                    let focused = this.active == Some(id) && this.focus.is_focused(w);
                    let Some(tab) = this.tabs.iter_mut().find(|t| t.id == id) else {
                        return;
                    };
                    let start = std::time::Instant::now();
                    tab.origin = bounds.origin;
                    let size = tab.terminal.configure(
                        &tab.screen,
                        tab.options
                            .typography
                            .as_ref()
                            .unwrap_or_else(|| appearance::typography(cx)),
                        bounds.size,
                        w,
                    );
                    if tab.state.ready() && tab.screen.with(|screen| screen.resize(size)) {
                        tab.session.resize(size);
                        cx.notify();
                    }
                    #[cfg(test)]
                    let prepare = std::time::Instant::now();
                    tab.terminal.update(&tab.screen, focused, w);
                    #[cfg(test)]
                    let prepared = prepare.elapsed();
                    let colors = tab.screen.colors();
                    let cursor = if focused {
                        colors.cursor
                    } else {
                        colors.foreground
                    };
                    #[cfg(test)]
                    let paint = std::time::Instant::now();
                    tab.terminal
                        .paint(colors.background, cursor, bounds.origin, w, cx);
                    #[cfg(test)]
                    {
                        tab.terminal.sample = Some((prepared, paint.elapsed()));
                    }
                    tab.metrics.painted(start.elapsed());
                });
            },
        )
        .size_full();
        let owner = cx.weak_entity();
        let session = tab.session.id;
        let can_copy = tab.screen.with(|screen| screen.has_selection());
        let can_paste = tab.shell_ready();
        let can_copy_password = self.can_copy_password(tab);
        div()
            .id(("terminal", id))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .bg(rgb(tab.screen.colors().background))
            .p_2()
            .when(active, |d| {
                d.track_focus(&self.focus)
                    .key_context("Terminal")
                    .on_key_down(cx.listener(Self::key))
                    .on_action(cx.listener(Self::send_tab))
                    .on_action(cx.listener(Self::send_back_tab))
            })
            .cursor_text()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, w, cx| {
                    this.focus_pane(id, w, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.focus_pane(id, w, cx);
                    this.mouse(id, e.position, Mouse::Press, e.click_count, e.modifiers, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                    if this.active == Some(id) {
                        this.mouse(id, e.position, Mouse::Release, 0, e.modifiers, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if this.active == Some(id) && e.pressed_button == Some(MouseButton::Left) {
                    this.mouse(id, e.position, Mouse::Drag, 0, e.modifiers, cx);
                }
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let Some(tab) = this.tabs.iter().find(|tab| tab.id == id) else {
                    return;
                };
                let line = tab.terminal.metrics.line.max(1.);
                let delta = f32::from(e.delta.pixel_delta(px(line)).y) / line;
                if delta != 0. {
                    let lines = (delta.abs().ceil() * delta.signum()) as i32;
                    if this.active == Some(id) {
                        this.mouse(id, e.position, Mouse::Wheel(lines), 0, e.modifiers, cx);
                    } else {
                        tab.screen.with(|screen| screen.scroll(lines));
                        cx.notify();
                    }
                }
                cx.stop_propagation();
            }))
            .child(surface)
            .test_support()
            .context_menu(move |menu, _, _| {
                let item = |label, action, enabled: bool| {
                    let owner = owner.clone();
                    PopupMenuItem::new(label)
                        .disabled(!enabled)
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if this.current().is_some_and(|tab| tab.session.id == session) {
                                    this.edit_terminal(action, w, cx);
                                }
                            });
                        })
                };
                let menu = menu.item(item(tr::copy_action(), Edit::Copy, can_copy))
                    .item(item(tr::paste_action(), Edit::Paste, can_paste))
                    .item(item(tr::edit_paste(), Edit::EditPaste, can_paste))
                    .separator()
                    .item(item(tr::select_all(), Edit::SelectAll, true));
                if can_copy_password {
                    menu.separator().item(item(tr::password_copy(), Edit::CopyPassword, true))
                } else {
                    menu
                }
            })
            .occlude(true)
    }
    fn send_tab(
        &mut self,
        _: &SendTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.current_mut() {
            tab.screen.with(|screen| screen.bottom());
            tab.send(vec![9]);
        }
    
        cx.stop_propagation();
        cx.notify();
    }
    
    fn send_back_tab(
        &mut self,
        _: &SendBackTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.current_mut() {
            tab.screen.with(|screen| screen.bottom());
            tab.send(b"\x1b[Z".to_vec());
        }
    
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn terminal_page(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = tab.id;
        let active = self.active == Some(id);
        let mut top = row()
            .flex_shrink_0()
            .h(px(38.))
            .px_3()
            .border_b_1()
            .border_color(rgb(colors(cx).border))
            .child(
                Icon::new(if tab.file_only {
                    IconName::FolderOpen
                } else {
                    IconName::SquareTerminal
                })
                .small()
                .text_color(rgb(colors(cx).palette.accent)),
            )
            .child(div().flex_1().min_w_0().truncate().child(tab.label()))
            .when(tab.state.closed(), |r| {
                r.child(muted(cx).child(tab.state.label()))
            });
        if self.pair.is_some() {
            top = top
                .when(active, |r| {
                    r.bg(rgb(colors(cx).selection))
                        .border_color(rgb(colors(cx).palette.accent))
                })
                .when(!active, |r| {
                    r.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, w, cx| this.switch(Some(id), w, cx)),
                    )
                });
        }
        if active
            && tab.shell_ready()
            && tab.files.layout == files::Layout::Terminal
            && !self.has_split(id)
        {
            top = top.child(self.pane_control(cx));
        } else if !active {
            top = top.child(
                icon(("focus-pane", id), IconName::PanelRight, tr::focus_pane())
                    .on_click(cx.listener(move |this, _, w, cx| this.switch(Some(id), w, cx))),
            );
        }
        if active
            && !tab.file_only
            && self.pair.is_none()
            && tab.files.layout != files::Layout::Files
        {
            top = top.child(self.pane_controls(tab, cx));
        }
        if active && !tab.file_only && tab.files.layout != files::Layout::Files {
            top = top.child(
                icon("terminal-find", IconName::Search, tr::open_find())
                    .tooltip(format!("{} ({})", tr::open_find(), Binding::Find.hint(cx)))
                    .on_click(cx.listener(|this, _, w, cx| this.open_find(w, cx))),
            );
        }
        if tab.state.closed() {
            if let SessionState::Failed(error) = &tab.state {
                if self.can_review_host_key(tab) {
                    top = top.child(
                        Button::new("review-host-key")
                            .small()
                            .label(tr::review_host_key())
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.review_host_key(id, w, cx)),
                            ),
                    );
                }
                let detail = error.detail.clone();
                top = top.child(
                    Button::new("details")
                        .small()
                        .ghost()
                        .label(tr::details())
                        .on_click(move |_, w, cx| {
                            let _answer = w.prompt(
                                PromptLevel::Info,
                                tr::session_error(),
                                Some(&detail),
                                &["OK"],
                                cx,
                            );
                        }),
                );
            }
            let serial = tab.session.serial.clone();
            let profile = tab.profile.clone();
            let server_id = tab.server_id;
            let via = tab.options.via.clone();
            let file_only = tab.file_only;
            let attempt = tab.session.id;
            let reconnect = self.can_reconnect(tab);
            top = top.child(
                Button::new("retry")
                    .small()
                    .label(if matches!(tab.state, SessionState::Restored) {
                        tr::open_tab()
                    } else if reconnect {
                        tr::reconnect_now()
                    } else {
                        tr::reopen()
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(tab) = this.tabs.iter().find(|t| t.id == id && t.session.id == attempt && t.state.closed()) else {
                            return;
                        };
                        let direct = reconnect && this.can_reconnect(tab);
                        if let Some(config) = &serial {
                            this.serial_dialog(Some(config.clone()), Some(id), w, cx);
                        } else if let Some(p) = &profile {
                            this.load_profile(p, w, cx);
                            this.form.file_only = file_only;
                            this.form.via = connect::JumpRoute::saved(via.clone());
                            this.restore_server(server_id, p);
                            this.retry = Some(id);
                            if direct {
                                this.reconnect_saved(w, cx);
                            }
                        } else {
                            this.retry = Some(id);
                            this.start(Target::Local, w, cx);
                        }
                    })),
            );
        }
        let mut body = row()
            .flex_1()
            .min_h_0()
            .gap_0()
            .items_stretch()
            .on_drag_move(cx.listener(Self::resize_files));
        if tab.file_only && tab.state.closed() {
            body = body.child(
                column()
                    .flex_1()
                    .child(top)
                    .child(muted(cx).p_3().child(tr::session_closed())),
            );
        } else if !tab.file_only && tab.files.layout != files::Layout::Files {
            let header = if let Some(pick) = self.pane_prompt(cx) {
                pick
            } else if let Some(find) = self.find.as_ref().filter(|_| active) {
                find.render(cx)
            } else {
                top
            };
            body = body.child(
                column()
                    .flex_1()
                    .child(header)
                    .when_some(self.watch_bar(tab, cx).filter(|_| active), |d, bar| d.child(bar))
                    .when_some(self.steps_bar(tab, cx).filter(|_| active), |d, bar| d.child(bar))
                    .child(self.terminal_group(tab, cx)),
            );
        }
        if tab.files.layout != files::Layout::Terminal {
            body = body.child(self.workspace_files(tab, w, cx));
        }
        column()
            .flex_1()
            .when_some(self.recording_bar(tab, cx), |d, bar| d.child(bar))
            .when_some(tab.error.clone(), |d, e| {
                d.child(
                    row()
                        .px_3()
                        .py_2()
                        .bg(rgb(colors(cx).error_bg))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(colors(cx).error))
                                .text_size(px(13.))
                                .child(e),
                        )
                        .child(
                            icon(("dismiss", id), IconName::Close, tr::dismiss_error()).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.tabs.iter_mut().find(|t| t.id == id) {
                                        t.error = None;
                                    }
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(body)
    }
}

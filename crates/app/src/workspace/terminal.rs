use super::*;
use rusterm_terminal::Mouse;
use rusterm_terminal::{BACKGROUND, Key, Size as GridSize};

const CELL: f32 = 9.;
const LINE: f32 = 19.;

fn rect(window: &mut Window, origin: Point<Pixels>, width: f32, height: f32, color: u32) {
    window.paint_quad(fill(
        Bounds::new(origin, size(px(width), px(height))),
        rgb(color),
    ));
}

fn paint(screen: &Screen, origin: Point<Pixels>, focused: bool, window: &mut Window, cx: &mut App) {
    for run in screen.runs(focused) {
        let start = origin + point(px(run.col as f32 * CELL), px(run.row as f32 * LINE));
        let style = run.style;
        let width = run.width as f32 * CELL;
        if style.bg != BACKGROUND {
            rect(window, start, width, LINE, style.bg);
        }
        if style.underline {
            rect(
                window,
                start + point(px(0.), px(LINE - 2.)),
                width,
                1.,
                style.fg,
            );
        }
        if style.strike {
            rect(window, start + point(px(0.), px(10.)), width, 1., style.fg);
        }
        if run.text.trim().is_empty() {
            continue;
        }
        let mut face = font(if cfg!(windows) {
            "Consolas"
        } else {
            "monospace"
        });
        if style.bold {
            face.weight = FontWeight::BOLD;
        }
        if style.italic {
            face.style = FontStyle::Italic;
        }
        let text = TextRun {
            font: face,
            len: run.text.len(),
            color: rgb(style.fg).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let force = run.text.is_ascii().then(|| px(CELL));
        let line = window
            .text_system()
            .shape_line(run.text.into(), px(16.), &[text], force);
        let _ = line.paint(start, px(LINE), TextAlign::Left, None, window, cx);
    }
}

impl Workspace {
    fn mouse(
        &mut self,
        position: Point<Pixels>,
        action: Mouse,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let offset = position - self.origin;
        let col = f32::from(offset.x).max(0.) / CELL;
        let row = (f32::from(offset.y).max(0.) / LINE) as usize;
        let Some(tab) = self.current_mut() else {
            return;
        };
        if !modifiers.shift && tab.state.ready() && tab.screen.reports_mouse() {
            if let Some(bytes) =
                tab.screen
                    .mouse(action, col as usize, row, modifiers.control, modifiers.alt)
            {
                tab.send(bytes);
            }
            return;
        }
        match action {
            Mouse::Wheel(lines) => {
                if let Some(bytes) = tab.screen.scroll(lines) {
                    tab.send(bytes);
                }
            }
            Mouse::Press | Mouse::Drag => tab.screen.select(
                col as usize,
                row,
                col.fract() >= 0.5,
                action == Mouse::Press,
            ),
            Mouse::Release => return,
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.platform {
            return;
        }
        let chord = m.control && m.shift;
        if chord && key.key == "c" {
            if let Some(text) = tab.screen.selected() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        } else if (chord && key.key == "v") || (m.shift && key.key == "insert") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                if text.len() > 1024 * 1024 {
                    tab.error = Some("Для вставки выбери текст до 1 МиБ".into());
                } else {
                    tab.screen.bottom();
                    tab.send(tab.screen.paste(&text));
                }
            }
        } else if m.shift && matches!(key.key.as_str(), "pageup" | "pagedown") {
            let delta = if key.key == "pageup" { 1 } else { -1 };
            let _ = tab.screen.scroll(delta * i32::from(tab.screen.size().rows));
        } else if let Some(data) = tab.screen.key(Key {
            name: &key.key,
            text: key.key_char.as_deref(),
            ctrl: m.control,
            shift: m.shift,
            alt: m.alt,
        }) {
            tab.screen.bottom();
            tab.send(data);
        } else {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn terminal_page(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let id = tab.id;
        let surface = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                view.update(cx, |this, cx| {
                    this.origin = bounds.origin;
                    let focused = this.focus.is_focused(w);
                    let Some(tab) = this.current_mut().filter(|t| t.id == id) else {
                        return;
                    };
                    let size = GridSize {
                        cols: ((f32::from(bounds.size.width) / CELL) as u16).clamp(2, 1000),
                        rows: ((f32::from(bounds.size.height) / LINE) as u16).clamp(1, 500),
                    };
                    if tab.state.ready() && tab.screen.resize(size) {
                        tab.session.resize(size);
                        cx.notify();
                    }
                    paint(&tab.screen, bounds.origin, focused, w, cx);
                });
            },
        )
        .size_full();
        let terminal = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .bg(rgb(BACKGROUND))
            .p_2()
            .track_focus(&self.focus)
            .key_context("Terminal")
            .cursor_text()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    this.mouse(e.position, Mouse::Press, e.modifiers, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    this.mouse(e.position, Mouse::Release, e.modifiers, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.mouse(e.position, Mouse::Drag, e.modifiers, cx);
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let delta = f32::from(e.delta.pixel_delta(px(LINE)).y) / LINE;
                if delta != 0. {
                    let lines = (delta.abs().ceil() * delta.signum()) as i32;
                    this.mouse(e.position, Mouse::Wheel(lines), e.modifiers, cx);
                }
                cx.stop_propagation();
            }))
            .child(surface);
        let mut top = row()
            .flex_shrink_0()
            .h(px(38.))
            .px_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(if tab.state.ready() { ACCENT } else { MUTED }))
                    .child(if tab.state.closed() {
                        tab.state.label()
                    } else if tab.profile.is_some() {
                        "SSH"
                    } else {
                        "PTY"
                    }),
            )
            .child(div().flex_1().min_w_0().truncate().child(tab.label()))
            .child(muted().child(format!(
                "{} × {}",
                tab.screen.size().cols,
                tab.screen.size().rows
            )));
        if tab.state.closed() {
            if let SessionState::Failed(error) = &tab.state {
                let detail = error.detail.clone();
                top = top.child(
                    Button::new("details")
                        .small()
                        .ghost()
                        .label("Детали")
                        .on_click(move |_, w, cx| {
                            let _answer = w.prompt(
                                PromptLevel::Info,
                                "Ошибка сеанса",
                                Some(&detail),
                                &["OK"],
                                cx,
                            );
                        }),
                );
            }
            let profile = tab.profile.clone();
            top = top.child(
                Button::new("retry")
                    .small()
                    .label("Открыть снова")
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(p) = &profile {
                            this.load_profile(p, w, cx);
                            this.retry = Some(id);
                        } else {
                            this.retry = Some(id);
                            this.start(Target::Local, w, cx);
                        }
                    })),
            );
        } else if tab.profile.is_some() {
            top = top.child(
                Button::new("files")
                    .small()
                    .ghost()
                    .label("SFTP")
                    .icon(if tab.files.visible {
                        IconName::PanelRightClose
                    } else {
                        IconName::PanelRightOpen
                    })
                    .aria_expanded(tab.files.visible)
                    .on_click(cx.listener(|this, _, w, cx| {
                        if let Some(tab) = this.current_mut() {
                            tab.files.visible = !tab.files.visible;
                            if tab.files.visible && tab.files.list.is_none() {
                                tab.request(".".into(), FileAction::List);
                            }
                        }
                        this.focus.focus(w, cx);
                        cx.notify();
                    })),
            );
        }
        let mut body = row()
            .flex_1()
            .min_h_0()
            .gap_0()
            .items_stretch()
            .child(terminal);
        if tab.files.visible {
            body = body.child(self.file_panel(tab, w, cx));
        }
        column()
            .flex_1()
            .child(top)
            .when_some(tab.error.clone(), |d, e| {
                d.child(
                    row()
                        .px_3()
                        .py_2()
                        .bg(rgb(0x39212c))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(ERROR))
                                .text_size(px(13.))
                                .child(e),
                        )
                        .child(icon("dismiss", IconName::Close, "Скрыть ошибку").on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(t) = this.current_mut() {
                                    t.error = None;
                                }
                                cx.notify();
                            }),
                        )),
                )
            })
            .child(body)
    }
}

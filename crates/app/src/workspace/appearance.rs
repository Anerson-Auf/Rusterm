#[cfg(test)]
mod tests;

use super::*;
use gpui_kit::component::{Theme, ThemeMode, input::InputEvent};
use rusterm_session::appearance::Palette;
use rusterm_terminal::TerminalColors;

const PRESETS: [(&str, Palette); 5] = [
    (
        "Графит",
        Palette::from_values([0x111214, 0x1c1e21, 0xe7e8eb, 0xebbd82, 0x111214, 0xe5e5e3]),
    ),
    (
        "Север",
        Palette::from_values([0x101821, 0x192430, 0xe1ecf5, 0x86c8fb, 0x0b121a, 0xd7e9f9]),
    ),
    (
        "Хвоя",
        Palette::from_values([0x111b1b, 0x192624, 0xe2efec, 0x86dbc2, 0x0d1616, 0xd8eee8]),
    ),
    (
        "Слива",
        Palette::from_values([0x19151e, 0x261f2c, 0xeee7f5, 0xd2a1ee, 0x131016, 0xe6dcec]),
    ),
    (
        "День",
        Palette::from_values([0xf1f3f5, 0xffffff, 0x1c2936, 0x245d9c, 0xf9fafc, 0x182b3e]),
    ),
];
const LABELS: [&str; 6] = [
    "Окно",
    "Панели",
    "Текст",
    "Акцент",
    "Фон терминала",
    "Текст терминала",
];

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub palette: Palette,
    pub muted: u32,
    pub border: u32,
    pub hover: u32,
    pub selection: u32,
    pub error: u32,
    pub success: u32,
    pub error_bg: u32,
}
impl Global for Colors {}

fn blend(a: u32, b: u32, weight: u32) -> u32 {
    let channel = |s: u32| (((a >> s) & 255) * (100 - weight) + ((b >> s) & 255) * weight) / 100;
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

fn light(color: u32) -> bool {
    ((color >> 16) & 255) * 299 + ((color >> 8) & 255) * 587 + (color & 255) * 114 > 145000
}

pub(super) fn colors(cx: &App) -> Colors {
    *cx.global::<Colors>()
}

pub(super) fn terminal(p: Palette) -> TerminalColors {
    TerminalColors {
        foreground: p.foreground,
        background: p.terminal,
        cursor: p.accent,
        selection: blend(p.terminal, p.accent, 34),
    }
}

pub(crate) fn default_palette() -> Palette {
    PRESETS[0].1
}

pub(crate) fn apply(p: Palette, cx: &mut App) {
    let bright = light(p.background);
    Theme::change(
        if bright {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        },
        None,
        cx,
    );
    let scheme = Colors {
        palette: p,
        muted: blend(p.panel, p.text, 72),
        border: blend(p.panel, p.text, 19),
        hover: blend(p.panel, p.text, 10),
        selection: blend(p.panel, p.accent, 24),
        success: if bright { 0x287446 } else { 0x98cba4 },
        error: if bright { 0x9c2525 } else { 0xff9c9c },
        error_bg: if bright { 0xffe6e5 } else { 0x39212c },
    };
    cx.set_global(scheme);
    let c = &mut Theme::global_mut(cx).colors;
    c.background = rgb(p.background).into();
    c.title_bar = rgb(p.panel).into();
    c.title_bar_border = c.title_bar;
    c.foreground = rgb(p.text).into();
    c.border = rgb(scheme.border).into();
    c.input = rgb(blend(p.panel, p.text, 25)).into();
    c.muted = rgb(scheme.hover).into();
    c.muted_foreground = rgb(scheme.muted).into();
    c.accent = rgb(scheme.selection).into();
    c.primary = rgb(p.accent).into();
    c.primary_foreground = rgb(if light(p.accent) { 0x121314 } else { 0xffffff }).into();
    c.ring = c.primary;
    c.button_primary = c.primary;
    c.button_primary_foreground = c.primary_foreground;
    c.button_primary_hover = rgb(blend(p.accent, p.text, 14)).into();
    c.button_primary_active = rgb(blend(p.accent, p.background, 18)).into();
    c.button = rgb(blend(p.panel, p.text, 7)).into();
    c.button_hover = rgb(scheme.hover).into();
    c.button_active = rgb(scheme.selection).into();
    c.button_foreground = c.foreground;
    c.button_secondary = c.button;
    c.button_secondary_hover = c.button_hover;
    c.button_secondary_active = c.button_active;
}

pub(super) struct Editor {
    fields: [Entity<InputState>; 6],
    error: Option<String>,
    saving: bool,
    subscriptions: Vec<Subscription>,
}
impl Editor {
    fn value(&self, cx: &App) -> anyhow::Result<Palette> {
        let values = self.fields.each_ref().map(|f| f.read(cx).value());
        Palette::parse(values.each_ref().map(|s| s.as_ref()))
    }
    fn fill(&mut self, p: Palette, w: &mut Window, cx: &mut Context<Workspace>) {
        self.error = None;
        for (f, n) in self.fields.iter().zip(p.values()) {
            f.update(cx, |field, cx| field.set_value(format!("#{n:06X}"), w, cx));
        }
    }
}

impl Workspace {
    pub(super) fn open_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut editor = Editor {
            fields: std::array::from_fn(|_| field(w, cx, "#RRGGBB")),
            error: None,
            saving: false,
            subscriptions: Vec::new(),
        };
        editor.fill(colors(cx).palette, w, cx);
        for input in &editor.fields {
            editor
                .subscriptions
                .push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(edit) = this.editor.as_mut()
                    {
                        edit.error = None;
                        cx.notify();
                    }
                }));
        }
        editor.fields[0].update(cx, |field, cx| field.focus(w, cx));
        self.editor = Some(editor);
        cx.notify();
    }

    fn close_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor = None;
        if self.active.is_some() || self.equipment.visible {
            self.focus.focus(w, cx);
        } else {
            self.form.host.update(cx, |input, cx| input.focus(w, cx));
        }
        cx.notify();
    }

    fn save_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut().filter(|e| !e.saving) else {
            return;
        };
        let p = match editor.value(cx) {
            Ok(p) => p,
            Err(e) => {
                editor.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        editor.saving = true;
        cx.notify();
        let save = cx.background_executor().spawn(async move { p.save() });
        cx.spawn_in(w, async move |view, cx| {
            let result = save.await;
            let _ = view.update_in(cx, |this, w, cx| {
                if let Err(e) = result {
                    if let Some(editor) = this.editor.as_mut() {
                        editor.saving = false;
                        editor.error = Some(format!("Не удалось сохранить палитру. {e}"));
                    }
                    cx.notify();
                    return;
                }
                this.apply_colors(p, w, cx);
            });
        })
        .detach();
    }

    fn apply_colors(&mut self, p: Palette, w: &mut Window, cx: &mut Context<Self>) {
        apply(p, cx);
        for tab in &mut self.tabs {
            tab.screen.set_colors(terminal(p));
        }
        self.close_colors(w, cx);
        cx.refresh_windows();
    }

    pub(super) fn appearance_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = self.editor.as_ref().unwrap();
        let current = colors(cx);
        let value = editor.value(cx);
        let p = value.as_ref().copied().unwrap_or(current.palette);
        let error = editor
            .error
            .clone()
            .or_else(|| value.err().map(|e| e.to_string()));
        let saving = editor.saving;
        let mut form =
            column()
                .w(px(588.))
                .max_w_full()
                .p_3()
                .gap_3()
                .child(
                    row()
                        .child(div().text_size(px(19.)).flex_1().child("Цветовая палитра"))
                        .child(
                            icon("close-colors", IconName::Close, "Закрыть без сохранения")
                                .disabled(saving)
                                .on_click(cx.listener(|this, _, w, cx| this.close_colors(w, cx))),
                        ),
                )
                .child(
                    row()
                        .gap_1()
                        .children(PRESETS.iter().copied().enumerate().map(
                            |(i, (label, preset))| {
                                Button::new(("preset", i))
                                    .small()
                                    .label(label)
                                    .disabled(saving)
                                    .when(p == preset, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        if let Some(editor) = &mut this.editor {
                                            editor.fill(preset, w, cx);
                                            cx.notify();
                                        }
                                    }))
                            },
                        )),
                )
                .child(
                    column()
                        .rounded_md()
                        .p_2()
                        .bg(rgb(p.background))
                        .gap_1()
                        .child(
                            row()
                                .p_2()
                                .rounded_md()
                                .bg(rgb(p.panel))
                                .text_color(rgb(p.text))
                                .child(
                                    Icon::new(IconName::SquareTerminal).text_color(rgb(p.accent)),
                                )
                                .child("ops@node-01"),
                        )
                        .child(
                            row()
                                .p_2()
                                .rounded_md()
                                .bg(rgb(p.terminal))
                                .text_color(rgb(p.foreground))
                                .child(div().font_family("Consolas").child("$ ls -lh /srv/agent"))
                                .child(div().w(px(8.)).h(px(15.)).bg(rgb(p.accent))),
                        ),
                );
        for group in 0..3 {
            form = form.child(row().gap_3().children((group * 2..group * 2 + 2).map(|i| {
                column()
                    .flex_1()
                    .gap_1()
                    .child(muted(cx).child(LABELS[i]))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(20.))
                                    .flex_shrink_0()
                                    .bg(rgb(p.values()[i]))
                                    .border_1()
                                    .border_color(rgb(current.border))
                                    .rounded_md(),
                            )
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&editor.fields[i])
                                        .id(("color", i))
                                        .aria_label(LABELS[i])
                                        .small()
                                        .disabled(saving),
                                ),
                            ),
                    )
            })));
        }
        form = form
            .when_some(error, |d, s| {
                d.child(div().text_color(rgb(current.error)).child(s))
            })
            .child(
                row()
                    .child(muted(cx).flex_1().child("HEX, например #EBBD82"))
                    .child(
                        Button::new("cancel-colors")
                            .ghost()
                            .label("Отмена")
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, w, cx| this.close_colors(w, cx))),
                    )
                    .child(
                        Button::new("save-colors")
                            .primary()
                            .label(if saving {
                                "Сохранение…"
                            } else {
                                "Сохранить"
                            })
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, w, cx| this.save_colors(w, cx))),
                    ),
            );
        div()
            .id("color-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !saving {
                    this.close_colors(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().flex().justify_center().child(form.flex_shrink_0()))
    }
}

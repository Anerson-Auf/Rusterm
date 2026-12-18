#[cfg(test)]
mod tests;
mod typography;
pub(super) use typography::Controls as FontControls;

use super::*;
use gpui_kit::component::{Theme, ThemeMode, input::InputEvent};
use rusterm_session::appearance::{Appearance, Palette, Typography};
use rusterm_terminal::TerminalColors;

type Label = fn() -> &'static str;
const PRESETS: [(Label, Palette); 5] = [
    (
        tr::graphite,
        Palette::from_values([0x111214, 0x1c1e21, 0xe7e8eb, 0xebbd82, 0x111214, 0xe5e5e3]),
    ),
    (
        tr::north,
        Palette::from_values([0x101821, 0x192430, 0xe1ecf5, 0x86c8fb, 0x0b121a, 0xd7e9f9]),
    ),
    (
        tr::pine,
        Palette::from_values([0x111b1b, 0x192624, 0xe2efec, 0x86dbc2, 0x0d1616, 0xd8eee8]),
    ),
    (
        tr::plum,
        Palette::from_values([0x19151e, 0x261f2c, 0xeee7f5, 0xd2a1ee, 0x131016, 0xe6dcec]),
    ),
    (
        tr::day,
        Palette::from_values([0xf1f3f5, 0xffffff, 0x1c2936, 0x245d9c, 0xf9fafc, 0x182b3e]),
    ),
];
const LABELS: [Label; 6] = [
    tr::window,
    tr::panels,
    tr::text,
    tr::accent,
    tr::terminal_bg,
    tr::terminal_fg,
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

struct TerminalFont(Typography);
impl Global for TerminalFont {}

pub(super) fn typography(cx: &App) -> &Typography {
    &cx.global::<TerminalFont>().0
}

pub(crate) fn apply(settings: impl Into<Appearance>, cx: &mut App) {
    let settings = settings.into();
    cx.set_global(TerminalFont(settings.typography));
    let p = settings.palette;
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
    text: typography::Controls,
    show_text: bool,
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
            text: typography::Controls::new(w, cx),
            show_text: false,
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
        let settings = Appearance {
            palette: p,
            typography: editor.text.draft.clone(),
        };
        editor.saving = true;
        cx.notify();
        let save = cx
            .background_executor()
            .spawn(async move { settings.save().map(|()| settings) });
        cx.spawn_in(w, async move |view, cx| {
            let result = save.await;
            let _ = view.update_in(cx, |this, w, cx| match result {
                Ok(settings) => this.apply_colors(settings, w, cx),
                Err(e) => {
                    if let Some(editor) = this.editor.as_mut() {
                        editor.saving = false;
                        editor.error = Some(tr::save_palette(e));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_colors(&mut self, settings: Appearance, w: &mut Window, cx: &mut Context<Self>) {
        let p = settings.palette;
        apply(settings, cx);
        for tab in &mut self.tabs {
            tab.screen.with(|screen| screen.set_colors(terminal(p)));
        }
        for peer in self.windows.others() {
            let _ = peer.view.update(cx, |other, cx| {
                for tab in &mut other.tabs {
                    tab.screen.with(|screen| screen.set_colors(terminal(p)));
                }
                cx.notify();
            });
        }
        self.close_colors(w, cx);
        cx.refresh_windows();
    }

    fn text_preview(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let text = &self.editor.as_ref().unwrap().text.draft;
        let height = (f32::from(text.size) * 1.4 + f32::from(text.gap)).ceil() * 2.;
        div()
            .rounded_md()
            .p_2()
            .bg(rgb(palette.terminal))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        view.update(cx, |this, cx| {
                            let Some(editor) = &mut this.editor else {
                                return;
                            };
                            editor.text.preview.paint(
                                terminal(palette),
                                &editor.text.draft,
                                bounds,
                                w,
                                cx,
                            );
                        });
                    },
                )
                .w_full()
                .h(px(height)),
            )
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
                        .children(
                            [
                                ("edit-colors", tr::palette(), false),
                                ("edit-font", tr::terminal_font(), true),
                            ]
                            .map(|(id, label, show_text)| {
                                Button::new(id)
                                    .label(label)
                                    .disabled(saving)
                                    .aria_selected(editor.show_text == show_text)
                                    .when(editor.show_text == show_text, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        if let Some(editor) = &mut this.editor {
                                            editor.show_text = show_text;
                                            if show_text {
                                                this.focus.focus(w, cx);
                                            } else {
                                                editor.fields[0]
                                                    .update(cx, |input, cx| input.focus(w, cx));
                                            }
                                            cx.notify();
                                        }
                                    }))
                            }),
                        )
                        .child(div().flex_1())
                        .child(
                            icon("close-colors", IconName::Close, tr::discard())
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
                                    .label(label())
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
                        .child(self.text_preview(p, cx)),
                );
        if editor.show_text {
            form = form.child(editor.text.render(saving, cx));
        } else {
            for group in 0..3 {
                form = form.child(row().gap_3().children((group * 2..group * 2 + 2).map(|i| {
                    column()
                        .flex_1()
                        .gap_1()
                        .child(muted(cx).child(LABELS[i]()))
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
                                            .aria_label(LABELS[i]())
                                            .small()
                                            .disabled(saving),
                                    ),
                                ),
                        )
                })));
            }
        }
        form = form
            .when_some(error, |d, s| {
                d.child(div().text_color(rgb(current.error)).child(s))
            })
            .child(
                row()
                    .child(muted(cx).flex_1().child(if editor.show_text {
                        tr::mono_hint()
                    } else {
                        tr::hex_hint()
                    }))
                    .child(
                        Button::new("cancel-colors")
                            .ghost()
                            .label(tr::cancel())
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, w, cx| this.close_colors(w, cx))),
                    )
                    .child(
                        Button::new("save-colors")
                            .primary()
                            .label(if saving { tr::saving() } else { tr::save() })
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, w, cx| this.save_colors(w, cx))),
                    ),
            );
        div()
            .id("color-scroll")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !saving {
                    this.close_colors(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().flex().justify_center().child(form.flex_shrink_0()))
    }
}

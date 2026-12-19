use super::*;
use gpui_kit::base::TestSupportExt as _;

pub(super) const RAIL: f32 = 44.;

impl Workspace {
    pub(super) fn show_equipment(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.switch(None, w, cx);
        self.equipment.visible = true;
        self.focus.focus(w, cx);
        cx.notify();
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
        let normal = self.in_workspace() && self.paste.is_none();
        let brand = row()
            .px_2()
            .child(Icon::new(IconName::SquareTerminal).text_color(rgb(scheme.palette.accent)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.windows.alone() {
                        "Rusterm".to_string()
                    } else {
                        format!("Rusterm {}", self.windows.number)
                    }),
            )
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
                                .aria_label(tr::command_palette())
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
                                        .child(tr::command_hint()),
                                )
                                .child(muted(cx).child("Ctrl K"))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.open_commands(true, w, cx)),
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
                    self.current()
                        .is_some_and(|t| t.profile.is_none() && t.session.serial.is_none()),
                )
                .tooltip(format!(
                    "{} ({})",
                    tr::local_shell(),
                    Binding::Local.hint(cx)
                ))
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
                        this.open_library(w, cx);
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

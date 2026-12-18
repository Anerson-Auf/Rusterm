use super::*;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use rusterm_session::appearance::{Cursor, Typography};

type Families = SearchableVec<String>;

#[derive(Clone, Copy)]
enum Scope {
    Workspace,
    Server,
}

impl Scope {
    fn controls(self, this: &mut Workspace) -> Option<&mut Controls> {
        match self {
            Self::Workspace => {
                let editor = this.editor.as_mut().filter(|e| !e.saving)?;
                editor.error = None;
                Some(&mut editor.text)
            }
            Self::Server => this.server_font(),
        }
    }
}

pub(in crate::workspace) struct Controls {
    scope: Scope,
    pub draft: Typography,
    family: Entity<SelectState<Families>>,
    pub preview: terminal::Preview,
    _change: Subscription,
}

impl Controls {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self::build(typography(cx).clone(), Scope::Workspace, w, cx)
    }

    pub fn for_server(draft: Typography, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self::build(draft, Scope::Server, w, cx)
    }

    fn build(draft: Typography, scope: Scope, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mut names = w.text_system().all_font_names();
        for name in [&draft.family, &Typography::default().family] {
            if let Err(index) = names.binary_search(name) {
                names.insert(index, name.clone());
            }
        }
        let family = cx.new(|cx| {
            let mut list = SelectState::new(Families::new(names), None, w, cx).searchable(true);
            list.set_selected_value(&draft.family, w, cx);
            list
        });
        let change = cx.subscribe(
            &family,
            move |this, _, event: &SelectEvent<Families>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(text) = scope.controls(this)
                {
                    text.draft.family = name.clone();
                    cx.notify();
                }
            },
        );
        Self {
            scope,
            draft,
            family,
            preview: terminal::Preview::default(),
            _change: change,
        }
    }

    pub fn render(&self, saving: bool, cx: &Context<Workspace>) -> Div {
        let scope = self.scope;
        let stepper = |label, size: bool| {
            let (value, range) = if size {
                (self.draft.size, Typography::SIZE)
            } else {
                (self.draft.gap, Typography::GAP)
            };
            let step = |increase| {
                let (id, name, limit) = if increase {
                    ("increase", IconName::Plus, range.end())
                } else {
                    ("decrease", IconName::Minus, range.start())
                };
                let symbol = if increase { "+" } else { "−" };
                Button::new((id, usize::from(size)))
                    .small()
                    .icon(name)
                    .accessibility_label(format!("{label} {symbol}"))
                    .disabled(saving || value == *limit)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(text) = scope.controls(this) {
                            let draft = &mut text.draft;
                            let (value, range) = if size {
                                (&mut draft.size, Typography::SIZE)
                            } else {
                                (&mut draft.gap, Typography::GAP)
                            };
                            let delta = if increase { 1 } else { -1 };
                            *value = value
                                .saturating_add_signed(delta)
                                .clamp(*range.start(), *range.end());
                            cx.notify();
                        }
                    }))
            };
            row()
                .flex_1()
                .gap_1()
                .child(muted(cx).flex_1().child(label))
                .child(step(false))
                .child(div().w(px(25.)).text_center().child(value.to_string()))
                .child(step(true))
        };
        column()
            .gap_3()
            .child(muted(cx).child(tr::terminal_font()))
            .child(
                Select::new(&self.family)
                    .id("terminal-family")
                    .accessibility_label(tr::terminal_font())
                    .search_placeholder(tr::terminal_font())
                    .menu_max_h(px(180.))
                    .disabled(saving)
                    .w_full(),
            )
            .child(
                row()
                    .gap_4()
                    .child(stepper(tr::font_size(), true))
                    .child(stepper(tr::line_gap(), false)),
            )
            .child(
                row()
                    .child(muted(cx).flex_1().child(tr::cursor_shape()))
                    .children(
                        [
                            ("cursor-block", tr::cursor_block(), Cursor::Block),
                            ("cursor-beam", tr::cursor_beam(), Cursor::Beam),
                            ("cursor-line", tr::cursor_underline(), Cursor::Underline),
                        ]
                        .map(|(id, label, cursor)| {
                            Button::new(id)
                                .small()
                                .label(label)
                                .disabled(saving)
                                .aria_selected(self.draft.cursor == cursor)
                                .when(self.draft.cursor == cursor, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(text) = scope.controls(this) {
                                        text.draft.cursor = cursor;
                                        cx.notify();
                                    }
                                }))
                        }),
                    ),
            )
            .child(
                row().child(
                    Button::new("reset-font")
                        .ghost()
                        .small()
                        .label(tr::font_reset())
                        .disabled(saving)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(text) = scope.controls(this) {
                                text.draft = Typography::default();
                                text.family.update(cx, |list, cx| {
                                    list.set_selected_value(&text.draft.family, w, cx);
                                });
                                cx.notify();
                            }
                        })),
                ),
            )
    }
}

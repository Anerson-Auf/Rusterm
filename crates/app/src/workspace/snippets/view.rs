use super::*;
use gpui_kit::{
    base::TestSupportExt as _,
    component::input::{MoveDown, MoveEnd, MoveHome, MovePageDown, MovePageUp, MoveUp, Textarea},
};

impl Workspace {
    fn snippet_row(&self, index: usize, library: &Library, cx: &Context<Self>) -> AnyElement {
        let entry = &library.items[library.rows[index]];
        let version = entry.version;
        let theme = colors(cx);
        let selected = library.cursor == index;
        let draft = &entry.draft;
        let first = draft
            .body
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect::<String>();
        row()
            .id(("snippet", version.id as usize))
            .h(px(54.))
            .px_3()
            .rounded_md()
            .role(Role::Button)
            .aria_label(format!("{} {}", draft.group, draft.name))
            .aria_selected(selected)
            .when(selected, |d| d.bg(rgb(theme.selection)))
            .hover(|d| d.bg(rgb(theme.hover)))
            .cursor_pointer()
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(
                        row()
                            .when(!draft.group.is_empty(), |r| {
                                r.child(
                                    muted(cx)
                                        .max_w(relative(0.4))
                                        .truncate()
                                        .text_color(rgb(theme.palette.accent))
                                        .child(draft.group.clone()),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(draft.name.clone()),
                            ),
                    )
                    .child(muted(cx).truncate().child(first)),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(library) = &mut this.snippets
                    && let Some(i) = library
                        .rows
                        .iter()
                        .position(|&i| library.items[i].version == version)
                {
                    library.cursor = i;
                    library.query.update(cx, |field, cx| field.focus(w, cx));
                    cx.notify();
                }
            }))
            .test_support()
            .into_any_element()
    }

    fn snippet_list(&self, library: &Library, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let count = library.rows.len();
        let connected = self.snippet_destination().is_some();
        let panel = column()
            .flex_1()
            .gap_2()
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_snippet(1, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_snippet(-1, cx)))
            .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| this.move_snippet(6, cx)))
            .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| this.move_snippet(-6, cx)))
            .capture_action(
                cx.listener(|this, _: &MoveHome, _, cx| this.move_snippet(isize::MIN, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &MoveEnd, _, cx| this.move_snippet(isize::MAX, cx)),
            )
            .child(
                row()
                    .child(
                        Input::new(&library.query)
                            .id("snippet-query")
                            .aria_label(tr::snippet_search())
                            .prefix(IconName::Search),
                    )
                    .child(
                        Button::new("new-snippet")
                            .small()
                            .icon(IconName::Plus)
                            .label(tr::snippet_new())
                            .disabled(library.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.edit_snippet(None, w, cx))),
                    ),
            )
            .child(
                row()
                    .child(muted(cx).min_w_0().flex_1().truncate().child(if connected {
                        tr::command_keys()
                    } else {
                        tr::snippet_connect()
                    }))
                    .child(muted(cx).child(count.to_string())),
            );
        let Some(selected) = library.selected() else {
            return panel.when(!library.busy && library.error.is_none(), |p| {
                p.child(muted(cx).p_3().child(if library.items.is_empty() {
                    tr::snippet_empty()
                } else {
                    tr::snippet_none()
                }))
            });
        };
        let version = selected.version;
        panel
            .child(
                uniform_list("snippet-list", count, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(library) = &this.snippets else {
                            return vec![];
                        };
                        range
                            .take_while(|i| *i < library.rows.len())
                            .map(|i| this.snippet_row(i, library, cx))
                            .collect()
                    })
                })
                .min_h_0()
                .flex_1()
                .track_scroll(&library.scroll),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .child(
                        Button::new("delete-snippet")
                            .ghost()
                            .small()
                            .label(tr::delete_item())
                            .disabled(library.busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.delete_snippet(version, w, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("edit-snippet")
                            .small()
                            .label(tr::snippet_edit())
                            .disabled(library.busy)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.edit_snippet(Some(version), w, cx)
                            })),
                    )
                    .child(
                        Button::new("preview-snippet")
                            .small()
                            .primary()
                            .label(tr::snippet_preview())
                            .disabled(library.busy || !connected)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.preview_snippet(version, w, cx)
                            })),
                    ),
            )
    }

    pub(in crate::workspace) fn snippet_page(&self, library: &Library, cx: &Context<Self>) -> Div {
        let theme = colors(cx);
        let browsing = matches!(library.page, Page::Browse);
        let mut panel = column()
            .flex_1()
            .max_h(px(610.))
            .w_full()
            .max_w(px(710.))
            .p_3()
            .gap_2()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.border))
            .rounded_lg()
            .child(
                row()
                    .flex_shrink_0()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr::snippets()),
                    )
                    .child(
                        Button::new("back-snippets")
                            .ghost()
                            .small()
                            .label(if browsing { tr::close() } else { tr::back() })
                            .disabled(library.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.back_snippets(w, cx))),
                    ),
            );
        if let Some(error) = &library.error {
            panel = panel.child(div().text_color(rgb(theme.error)).child(error.clone()));
        }
        let content = match &library.page {
            Page::Browse => self.snippet_list(library, cx),
            Page::Edit {
                name, group, body, ..
            } => column()
                .gap_2()
                .flex_1()
                .child(
                    row()
                        .child(
                            column()
                                .flex_1()
                                .gap_1()
                                .child(muted(cx).child(tr::server_name()))
                                .child(
                                    Input::new(name)
                                        .id("snippet-name")
                                        .aria_label(tr::server_name())
                                        .disabled(library.busy),
                                ),
                        )
                        .child(
                            column()
                                .flex_1()
                                .gap_1()
                                .child(muted(cx).child(tr::snippet_group()))
                                .child(
                                    Input::new(group)
                                        .id("snippet-group")
                                        .aria_label(tr::snippet_group())
                                        .disabled(library.busy),
                                ),
                        ),
                )
                .child(muted(cx).child(tr::snippet_body()))
                .child(
                    Textarea::new(body)
                        .accessibility_id("snippet-body")
                        .readonly(library.busy)
                        .aria_label(tr::snippet_body())
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                )
                .child(muted(cx).child(tr::snippet_note()))
                .child(
                    row().justify_end().child(
                        Button::new("save-snippet")
                            .primary()
                            .small()
                            .disabled(library.busy)
                            .label(tr::save())
                            .on_click(cx.listener(|this, _, _, cx| this.save_snippet(cx))),
                    ),
                ),
            Page::Delete(_, name) => column()
                .track_focus(&self.focus)
                .gap_3()
                .child(div().child(tr::snippet_confirm()))
                .child(div().truncate().child(name.clone()))
                .child(
                    row().justify_end().child(
                        Button::new("confirm-snippet-delete")
                            .small()
                            .label(tr::delete_item())
                            .disabled(library.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.save_snippet(cx))),
                    ),
                ),
            Page::Parameters {
                version,
                name,
                values,
            } => {
                let version = *version;
                column()
                    .flex_1()
                    .gap_2()
                    .child(div().truncate().child(name.clone()))
                    .child(muted(cx).child(tr::snippet_parameters()))
                    .child(
                        column()
                            .id("parameter-list")
                            .overflow_y_scroll()
                            .flex_1()
                            .gap_2()
                            .children(values.iter().enumerate().map(|(i, (key, input))| {
                                column()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .child(muted(cx).child(key.clone()))
                                    .child(
                                        Input::new(input)
                                            .id(("snippet-parameter", i))
                                            .aria_label(key.clone()),
                                    )
                            })),
                    )
                    .child(muted(cx).child(if self.snippet_destination().is_some() {
                        tr::snippet_value()
                    } else {
                        tr::snippet_connect()
                    }))
                    .child(
                        row().justify_end().child(
                            Button::new("expand-snippet")
                                .small()
                                .primary()
                                .label(tr::snippet_preview())
                                .disabled(self.snippet_destination().is_none())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.preview_snippet(version, w, cx)
                                })),
                        ),
                    )
            }
        };
        column()
            .flex_1()
            .px_4()
            .py_3()
            .items_center()
            .child(panel.child(content))
    }
}

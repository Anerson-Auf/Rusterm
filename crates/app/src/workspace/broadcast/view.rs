use super::*;
use gpui_kit::{base::TestSupportExt as _, component::input::Textarea};

impl Workspace {
    fn recipient_row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let form = self.broadcast.as_ref().unwrap();
        let entry = &form.tabs[i];
        let theme = colors(cx);
        let id = entry.id;
        let online = entry.session(&self.tabs).is_some();
        let selected = entry.selected;
        row()
            .id(("broadcast-tab", entry.tab))
            .h(px(38.))
            .px_2()
            .rounded_md()
            .role(Role::Button)
            .aria_label(entry.label.clone())
            .aria_selected(selected)
            .when(form.cursor == i, |d| d.bg(rgb(theme.selection)))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme.hover)))
            .child(
                Icon::new(if selected {
                    IconName::CircleCheck
                } else {
                    IconName::Square
                })
                .small()
                .text_color(rgb(if selected {
                    theme.palette.accent
                } else {
                    theme.muted
                })),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(entry.label.clone()),
            )
            .when(!online, |d| {
                d.child(
                    muted(cx)
                        .text_color(rgb(theme.error))
                        .child(tr::session_closed()),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(form) = &mut this.broadcast
                    && form.tabs.get(i).is_some_and(|row| row.id == id)
                {
                    form.toggle(i);
                    form.focus.focus(w, cx);
                    cx.notify();
                }
            }))
            .test_support()
            .into_any_element()
    }

    fn broadcast_draft(&self, form: &Composer, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        column()
            .flex_1()
            .gap_2()
            .child(muted(cx).child(tr::broadcast_hint()))
            .child(
                uniform_list("broadcast-tabs", form.tabs.len(), move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(form) = &this.broadcast else {
                            return vec![];
                        };
                        range
                            .take_while(|i| *i < form.tabs.len())
                            .map(|i| this.recipient_row(i, cx))
                            .collect()
                    })
                })
                .track_scroll(&form.scroll)
                .flex_1()
                .min_h_0(),
            )
            .child(
                Textarea::new(&form.text)
                    .aria_label(tr::snippet_body())
                    .accessibility_id("broadcast-line")
                    .h(px(60.))
                    .w_full(),
            )
            .child(
                row().justify_end().child(
                    Button::new("broadcast-review")
                        .primary()
                        .small()
                        .label(tr::tunnel_review())
                        .disabled(form.count() == 0)
                        .on_click(cx.listener(|this, _, w, cx| this.review_broadcast(w, cx))),
                ),
            )
    }

    pub(in crate::workspace) fn broadcast_page(&self, form: &Composer, cx: &Context<Self>) -> Div {
        let theme = colors(cx);
        let count = form.count();
        let title = tr::broadcast_count(count);
        let mut panel = column()
            .flex_1()
            .track_focus(&form.focus)
            .max_h(px(620.))
            .w_full()
            .max_w(px(710.))
            .p_3()
            .gap_2()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.accent))
            .rounded_lg()
            .child(
                row()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("broadcast-count")
                            .role(Role::Status)
                            .aria_label(title.clone())
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(theme.palette.accent))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title)
                            .test_support(),
                    )
                    .child(
                        Button::new("broadcast-exit")
                            .small()
                            .ghost()
                            .label(tr::close())
                            .on_click(cx.listener(|this, _, w, cx| this.close_broadcast(w, cx))),
                    ),
            );
        if let Some(error) = form.message
            && matches!(form.step, Step::Choose)
        {
            panel = panel.child(div().text_color(rgb(theme.error)).child(error));
        }
        let content = match &form.step {
            Step::Choose => self.broadcast_draft(form, cx),
            Step::Review {
                display,
                recipients,
                ..
            } => {
                let ready = form.message.is_none()
                    && recipients
                        .iter()
                        .all(|&i| form.tabs[i].session(&self.tabs).is_some());
                column()
                    .flex_1()
                    .gap_2()
                    .child(div().child(if ready {
                        tr::broadcast_alert()
                    } else {
                        tr::broadcast_changed()
                    }))
                    .child(
                        column()
                            .id("broadcast-preview")
                            .flex_1()
                            .overflow_y_scroll()
                            .gap_1()
                            .children(
                                recipients.iter().map(|&i| {
                                    div().flex_shrink_0().child(form.tabs[i].label.clone())
                                }),
                            ),
                    )
                    .child(
                        Textarea::new(display)
                            .readonly(true)
                            .aria_label(tr::snippet_body())
                            .h(px(72.))
                            .w_full(),
                    )
                    .child(
                        row()
                            .justify_end()
                            .child(
                                Button::new("broadcast-back")
                                    .small()
                                    .label(tr::back())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.return_to_draft(w, cx)),
                                    ),
                            )
                            .child(
                                Button::new("broadcast-send")
                                    .primary()
                                    .small()
                                    .disabled(!ready)
                                    .label(tr::broadcast_send())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.send_broadcast(w, cx)),
                                    ),
                            ),
                    )
            }
            Step::Queued => column()
                .gap_3()
                .child(div().child(tr::broadcast_queued(count)))
                .child(
                    row().justify_end().child(
                        Button::new("broadcast-again")
                            .small()
                            .label(tr::broadcast_again())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.close_broadcast(w, cx);
                                this.open_broadcast(w, cx);
                            })),
                    ),
                ),
        };
        column()
            .flex_1()
            .px_4()
            .py_3()
            .items_center()
            .child(panel.child(content))
    }
}

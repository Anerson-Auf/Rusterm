use super::*;
use gpui_kit::component::input::Textarea;

impl Workspace {
    pub(in crate::workspace) fn text_page(&self, panel: &Editor, cx: &Context<Self>) -> Div {
        let online = self.text_online();
        let theme = colors(cx);
        let mode = panel.mode;
        let readonly = panel.busy || mode != Mode::Editing;
        let title = format!("{}/{}", panel.directory.trim_end_matches('/'), panel.name);
        let mut page = column()
            .flex_1()
            .gap_2()
            .px_4()
            .py_2()
            .track_focus(&self.focus)
            .child(
                row()
                    .flex_shrink_0()
                    .child(Icon::new(IconName::File).text_color(rgb(theme.palette.accent)))
                    .child(
                        div()
                            .id("edit-remote-path")
                            .min_w_0()
                            .flex_1()
                            .overflow_x_scroll()
                            .child(div().whitespace_nowrap().child(title)),
                    )
                    .when_some(panel.original.as_ref(), |r, doc| {
                        r.child(muted(cx).child(format!("UTF-8   {}", doc.line_ending())))
                    })
                    .child(
                        Button::new("text-close")
                            .ghost()
                            .small()
                            .disabled(panel.busy || mode == Mode::External)
                            .label(tr::close())
                            .on_click(cx.listener(|this, _, w, cx| this.close_text(false, w, cx))),
                    ),
            );
        if panel.busy {
            page = page.child(muted(cx).child(if mode == Mode::External {
                tr::external_wait()
            } else {
                tr::text_wait()
            }));
        } else if !online && mode != Mode::External {
            page = page.child(
                div()
                    .text_color(rgb(theme.error))
                    .child(tr::text_disconnected()),
            );
        } else if let Some(error) = &panel.error {
            page = page.child(div().text_color(rgb(theme.error)).child(error.clone()));
        } else if panel.saved {
            page = page.child(muted(cx).child(tr::text_saved()));
        }
        if panel.original.is_none() {
            return page;
        }
        let cancel = Button::new("text-cancel")
            .small()
            .label(tr::cancel())
            .on_click(cx.listener(|this, _, w, cx| this.text_mode(Mode::Editing, w, cx)));
        let actions = match mode {
            Mode::Compare => {
                if let Some(diff) = &panel.diff {
                    return page.child(self.comparison_view(diff, &panel.diff_scroll, cx));
                }
                return page;
            }
            Mode::External => row()
                .flex_wrap()
                .child(muted(cx).flex_1().min_w_0().child(
                    if panel.external.as_ref().is_some_and(|p| p.changed) {
                        tr::external_changed()
                    } else {
                        tr::external_hint()
                    },
                ))
                .child(
                    Button::new("external-cancel")
                        .small()
                        .disabled(panel.busy)
                        .label(tr::external_cancel())
                        .on_click(cx.listener(|this, _, w, cx| this.finish_external(false, w, cx))),
                )
                .child(
                    Button::new("external-read")
                        .primary()
                        .small()
                        .disabled(panel.busy)
                        .label(tr::external_use())
                        .on_click(cx.listener(|this, _, w, cx| this.finish_external(true, w, cx))),
                ),
            Mode::Editing => row()
                .flex_wrap()
                .child(
                    Button::new("text-compare")
                        .small()
                        .label(tr::text_compare())
                        .disabled(!online || panel.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.compare_text(w, cx))),
                )
                .when(
                    self.current()
                        .is_some_and(|t| t.files.selected_local.len() == 1),
                    |r| {
                        r.child(
                            Button::new("text-compare-local")
                                .small()
                                .label(tr::text_compare_local())
                                .disabled(!online || panel.busy)
                                .on_click(cx.listener(|this, _, w, cx| this.compare_local(w, cx))),
                        )
                    },
                )
                .child(
                    Button::new("text-external")
                        .small()
                        .disabled(panel.busy)
                        .label(tr::external_edit())
                        .tooltip(tr::external_hint())
                        .on_click(cx.listener(|this, _, w, cx| this.edit_externally(w, cx))),
                )
                .child(
                    Button::new("text-reload")
                        .small()
                        .label(tr::text_reload())
                        .disabled(!online || panel.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.reload_text(false, w, cx))),
                )
                .child(div().flex_1())
                .child(
                    Button::new("text-copy")
                        .small()
                        .label(tr::text_save_as())
                        .disabled(!online || panel.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.text_mode(Mode::Name, w, cx))),
                )
                .child(
                    Button::new("text-save")
                        .small()
                        .primary()
                        .label(tr::save())
                        .disabled(!online || panel.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.save_text(w, cx))),
                ),
            Mode::Name => row()
                .child(
                    Input::new(&panel.filename)
                        .id("text-name")
                        .aria_label(tr::file_name()),
                )
                .child(cancel)
                .child(
                    Button::new("text-save-copy")
                        .small()
                        .primary()
                        .label(tr::text_save_as())
                        .disabled(!online)
                        .on_click(cx.listener(|this, _, w, cx| this.save_text(w, cx))),
                ),
            Mode::Discard | Mode::Reload => row()
                .child(div().min_w_0().flex_1().child(tr::text_unsaved()))
                .child(cancel)
                .child(
                    Button::new("text-discard")
                        .danger()
                        .small()
                        .label(if mode == Mode::Reload {
                            tr::text_reload()
                        } else {
                            tr::text_discard()
                        })
                        .disabled(mode == Mode::Reload && !online)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if mode == Mode::Reload {
                                this.reload_text(true, w, cx)
                            } else {
                                this.close_text(true, w, cx)
                            }
                        })),
                ),
        };
        page.child(
            Textarea::new(&panel.field)
                .accessibility_id("text-content")
                .aria_label(tr::text_edit())
                .readonly(readonly)
                .font_family("Consolas")
                .flex_1()
                .min_h_0()
                .w_full(),
        )
        .child(actions.flex_shrink_0())
    }
}

use super::*;

pub(in crate::workspace::settings) fn actions(busy: bool, cx: &Context<Workspace>) -> Div {
    row()
        .flex_wrap()
        .child(
            Button::new("library-dav")
                .small()
                .label("WebDAV")
                .disabled(busy)
                .on_click(cx.listener(|v, _, w, cx| v.open_dav(w, cx))),
        )
        .child(
            Button::new("library-export")
                .small()
                .label(tr::bundle_export())
                .disabled(busy)
                .on_click(cx.listener(|v, _, _, cx| v.load_library(true, cx))),
        )
        .child(
            Button::new("library-import")
                .small()
                .label(tr::bundle_import())
                .disabled(busy)
                .on_click(cx.listener(|v, _, _, cx| v.load_library(false, cx))),
        )
}

fn edit(v: &mut Workspace, cx: &mut Context<Workspace>, f: impl FnOnce(&mut Panel)) {
    if let Some(p) = v
        .settings
        .as_mut()
        .filter(|r| !r.busy)
        .and_then(|r| r.library.as_mut())
    {
        f(p);
        cx.notify();
    }
}

impl Panel {
    fn entry(&self, i: usize, cx: &Context<Workspace>) -> impl IntoElement + use<> {
        let checked = self.choices[i];
        let name = self.plan.label(i);
        row()
            .id(("library-item", i))
            .h(px(36.))
            .px_2()
            .rounded_md()
            .role(Role::Button)
            .aria_selected(checked)
            .aria_label(name.clone())
            .cursor_pointer()
            .when(self.cursor == i, |d| d.bg(rgb(colors(cx).selection)))
            .hover(|d| d.bg(rgb(colors(cx).hover)))
            .child(Icon::new(if checked {
                IconName::CircleCheck
            } else {
                IconName::Square
            }))
            .child(div().min_w_0().flex_1().truncate().child(name))
            .when(!self.export || self.remote.is_some(), |d| {
                d.child(muted(cx).child(if self.plan.replaces(i) {
                    tr::bundle_replace()
                } else {
                    tr::bundle_new()
                }))
            })
            .on_click(cx.listener(move |v, _, _, cx| edit(v, cx, |p| p.toggle(i))))
            .test_support()
    }

    pub(in crate::workspace::settings) fn view(&self, r: &Review, cx: &Context<Workspace>) -> Div {
        let view = cx.entity();
        let count = self.choices.iter().filter(|b| **b).count();
        let title = if self.remote.is_some() {
            if self.export {
                tr::dav_send()
            } else {
                tr::dav_receive()
            }
        } else if self.export {
            tr::bundle_export()
        } else {
            tr::bundle_import()
        };
        let (old, new) = self.plan.detail(self.cursor);
        let details = column()
            .id(("library-details", self.cursor))
            .flex_1()
            .overflow_y_scroll()
            .when_some(old, |d, old| {
                d.child(muted(cx).child(tr::settings_current()))
                    .child(div().child(old))
            })
            .child(muted(cx).child(tr::bundle_proposed()))
            .child(div().child(new));
        column()
            .flex_1()
            .p_3()
            .gap_2()
            .child(div().text_size(px(18.)).child(title))
            .when_some(self.remote.as_ref(), |d, remote| {
                d.child(muted(cx).child(remote.label.clone()))
            })
            .child(muted(cx).child(tr::bundle_warning()))
            .child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("library-new")
                            .small()
                            .label(tr::bundle_select())
                            .disabled(r.busy)
                            .on_click(cx.listener(|v, _, _, cx| {
                                edit(v, cx, |p| {
                                    for (i, c) in p.choices.iter_mut().enumerate() {
                                        if !p.plan.replaces(i) && !p.plan.snippet(i) {
                                            *c = true;
                                        }
                                    }
                                })
                            })),
                    )
                    .child(
                        Button::new("library-clear")
                            .small()
                            .label(tr::server_uncheck_all())
                            .disabled(r.busy)
                            .on_click(
                                cx.listener(|v, _, _, cx| edit(v, cx, |p| p.choices.fill(false))),
                            ),
                    ),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        uniform_list("library-list", self.plan.len(), move |range, _, cx| {
                            view.update(cx, |v, cx| {
                                let Some(p) = v.settings.as_ref().and_then(|r| r.library.as_ref())
                                else {
                                    return vec![];
                                };
                                range
                                    .filter(|&i| i < p.plan.len())
                                    .map(|i| p.entry(i, cx))
                                    .collect()
                            })
                        })
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0(),
                    )
                    .child(details),
            )
            .when_some(r.message.as_ref().and_then(|m| m.as_ref().err()), |d, m| {
                d.child(div().text_color(rgb(colors(cx).error)).child(m.clone()))
            })
            .child(
                row()
                    .child(
                        muted(cx)
                            .flex_1()
                            .child(format!("{count} / {}", self.plan.len())),
                    )
                    .child(
                        Button::new("library-back")
                            .small()
                            .label(tr::back())
                            .disabled(r.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.exit_settings(w, cx))),
                    )
                    .child(
                        Button::new("library-apply")
                            .small()
                            .primary()
                            .label(title)
                            .disabled(count == 0 || r.busy)
                            .on_click(cx.listener(|v, _, _, cx| v.send_library(cx))),
                    ),
            )
    }
}

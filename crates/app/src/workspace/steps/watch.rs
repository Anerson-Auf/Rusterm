use super::*;

pub(in crate::workspace) struct Watch {
    pub(in crate::workspace) text: SharedString,
    pub(in crate::workspace) hit: bool,
    matcher: Matcher,
}

impl Watch {
    pub(in crate::workspace) fn new(text: SharedString) -> Option<Self> {
        literal(&text, 256).then(|| Self {
            matcher: Matcher::new(&text),
            text,
            hit: false,
        })
    }

    pub(in crate::workspace) fn output(&mut self, packets: &[Bytes]) -> bool {
        if self.hit || !packets.iter().any(|packet| self.matcher.feed(packet)) {
            return false;
        }
        self.hit = true;
        true
    }
}

impl Workspace {
    pub(in crate::workspace) fn watch_bar(&self, tab: &Tab, cx: &Context<Self>) -> Option<Div> {
        let watch = tab.watch.as_ref()?;
        let session = tab.session.id;
        let found = watch.hit;
        Some(
            row()
                .gap_1()
                .px_3()
                .py_1()
                .flex_shrink_0()
                .when(found, |d| d.bg(rgb(colors(cx).selection)))
                .child(
                    div()
                        .id("watch-status")
                        .role(Role::Status)
                        .aria_label(if found {
                            tr::watch_hit()
                        } else {
                            tr::watch_on()
                        })
                        .child(if found {
                            tr::watch_hit()
                        } else {
                            tr::watch_on()
                        })
                        .test_support(),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(watch.text.clone()),
                )
                .when(found, |d| {
                    d.child(
                        Button::new("watch-show")
                            .small()
                            .label(tr::watch_show())
                            .on_click(cx.listener(move |v, _, w, cx| {
                                let Some(text) = v
                                    .current()
                                    .filter(|t| t.session.id == session)
                                    .and_then(|t| t.watch.as_ref())
                                    .map(|p| p.text.clone())
                                else {
                                    return;
                                };
                                v.show_watch(text, w, cx);
                            })),
                    )
                    .child(
                        Button::new("watch-again")
                            .small()
                            .label(tr::watch_again())
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(t) = v.current_mut().filter(|t| t.session.id == session)
                                {
                                    t.watch = t.watch.take().and_then(|old| Watch::new(old.text));
                                    cx.notify();
                                }
                            })),
                    )
                })
                .child(
                    icon("watch-stop", IconName::Close, tr::stop()).on_click(cx.listener(
                        move |v, _, _, cx| {
                            if let Some(t) = v.current_mut().filter(|t| t.session.id == session) {
                                t.watch = None;
                                cx.notify();
                            }
                        },
                    )),
                ),
        )
    }
}

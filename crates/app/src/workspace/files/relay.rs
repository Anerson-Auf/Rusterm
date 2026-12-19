use super::*;
use rusterm_session::{Hop, Relay, SessionId, SftpPeer};

#[cfg(test)]
mod tests;

struct Destination {
    session: SessionId,
    label: String,
    path: String,
}

impl Destination {
    fn capture(tab: &Tab) -> Option<Self> {
        if !tab.state.ready() || tab.files.layout == Layout::Terminal || tab.files.busy() {
            return None;
        }
        let peer = tab.session.sftp_peer()?;
        Some(Self {
            session: tab.session.id,
            label: peer.label(),
            path: tab.files.list.as_ref()?.path.clone(),
        })
    }

    fn validate(&self, tabs: &[Tab]) -> Option<SftpPeer> {
        let target = tabs.iter().find(|t| t.session.id == self.session)?;
        if Self::capture(target)?.path != self.path {
            return None;
        }
        target.session.sftp_peer()
    }
}

pub(super) struct Review {
    item: Entry,
    source: String,
    destinations: Arc<Vec<Destination>>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl Tab {
    pub(in crate::workspace) fn relay_arrived(&mut self, path: String) {
        let files = &mut self.files;
        files.cache = cache::Cache::default();
        files.cacheable = false;
        if !files.busy()
            && files.selected_remote.is_empty()
            && files.location.is_none()
            && !matches!(files.status, Some(Notice::Error(_)))
            && files.list.as_ref().is_some_and(|list| list.path == path)
        {
            self.request(path, FileAction::Refresh);
        }
    }
}

impl Workspace {
    pub(super) fn review_relay(&mut self, item: Entry, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current().filter(|tab| {
            tab.state.ready() && !tab.files.busy() && tab.profile.is_some() && !item.directory
        }) else {
            return;
        };
        let destinations = self
            .tabs
            .iter()
            .filter(|t| t.session.id != tab.session.id)
            .filter_map(Destination::capture)
            .collect::<Vec<_>>();
        let source = tab.files.path();
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let files = &mut self.current_mut().unwrap().files;
        files.status = None;
        files.location = None;
        files.relay = Some(Review {
            item,
            source,
            destinations: Arc::new(destinations),
            selected: None,
            scroll: Default::default(),
            focus,
        });
        cx.notify();
    }

    pub(in crate::workspace) fn finish_relay(
        &mut self,
        submit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(review) = self.current_mut().and_then(|t| t.files.relay.take()) else {
            return false;
        };
        if submit {
            let peer = review
                .selected
                .and_then(|i| review.destinations.get(i))
                .and_then(|dest| Some((dest.validate(&self.tabs)?, dest.path.clone())));
            let tab = self.current_mut().unwrap();
            if let Some((peer, directory)) = peer
                && tab.state.ready()
                && !tab.files.busy()
                && tab.files.path() == review.source
            {
                tab.request(
                    review.source,
                    FileAction::Relay(Box::new(Relay {
                        peer,
                        directory,
                        item: review.item,
                    })),
                );
            } else {
                tab.files.status = Some(Notice::Error(tr::relay_changed().into()));
            }
        }
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    fn select_destination(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(review) = self.current_mut().and_then(|t| t.files.relay.as_mut()) else {
            return;
        };
        if index < review.destinations.len() {
            review.selected = Some(index);
            review.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub(super) fn relay_panel(&self, tab: &Tab, review: &Review, cx: &Context<Self>) -> Div {
        let source = Hop::from(tab.profile.as_ref().unwrap()).label();
        let item = join(&review.source, &review.item.name).unwrap_or_default();
        let rows = review.destinations.clone();
        let count = rows.len();
        let selected = review.selected;
        let target = selected.and_then(|i| review.destinations.get(i));
        let valid = target.and_then(|dest| dest.validate(&self.tabs)).is_some();
        let view = cx.entity();
        let conflict = match tab.files.conflict {
            Conflict::Stop => tr::conflict_stop(),
            Conflict::Skip => tr::conflict_skip(),
            Conflict::KeepBoth => tr::conflict_both(),
        };
        let line = |id: &'static str, text: String| {
            div()
                .id(id)
                .w_full()
                .overflow_x_scroll()
                .child(div().whitespace_nowrap().child(text))
                .test_support()
        };
        column()
            .flex_1()
            .gap_1()
            .p_2()
            .text_size(px(13.))
            .track_focus(&review.focus)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                let index = match event.keystroke.key.as_str() {
                    "home" => 0,
                    "end" => count.saturating_sub(1),
                    "up" => selected.unwrap_or(count).saturating_sub(1),
                    "down" => selected.map_or(0, |i| i + 1),
                    _ => return,
                };
                this.select_destination(index, cx);
                w.prevent_default();
                cx.stop_propagation();
            }))
            .child(line(
                "relay-from",
                format!("{}  {source}", tr::relay_source()),
            ))
            .child(line(
                "relay-source",
                format!("{item}  ({})", pretty(review.item.size)),
            ))
            .child(muted(cx).child(if count == 0 {
                tr::relay_hint()
            } else {
                tr::relay_target()
            }))
            .child(
                uniform_list("relay-destinations", count, move |range, _, cx| {
                    view.update(cx, |_, cx| {
                        range
                            .map(|index| {
                                let dest = &rows[index];
                                column()
                                    .id(("relay-destination", index))
                                    .h(px(48.))
                                    .w_full()
                                    .px_2()
                                    .justify_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .role(Role::Button)
                                    .aria_label(format!("{} {}", dest.label, dest.path))
                                    .hover(|d| d.bg(rgb(colors(cx).selection)))
                                    .when(selected == Some(index), |d| {
                                        d.bg(rgb(colors(cx).selection))
                                    })
                                    .child(div().truncate().child(dest.label.clone()))
                                    .child(muted(cx).truncate().child(dest.path.clone()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_destination(index, cx)
                                    }))
                                    .test_support()
                            })
                            .collect()
                    })
                })
                .track_scroll(&review.scroll)
                .flex_1()
                .min_h_0(),
            )
            .when_some(target, |d, dest| {
                d.child(line(
                    "relay-to",
                    format!("{}  {}", tr::relay_target(), dest.label),
                ))
                .child(line(
                    "relay-path",
                    join(&dest.path, &review.item.name).unwrap_or_default(),
                ))
            })
            .child(muted(cx).child(if selected.is_some() && !valid {
                tr::relay_changed().to_owned()
            } else {
                format!("{}  {conflict}", tr::name_conflicts())
            }))
            .child(
                row()
                    .justify_end()
                    .flex_wrap()
                    .child(
                        Button::new("cancel-relay")
                            .small()
                            .label(tr::cancel())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.finish_relay(false, w, cx);
                            })),
                    )
                    .child(
                        Button::new("confirm-relay")
                            .small()
                            .primary()
                            .disabled(!valid)
                            .label(tr::copy_action())
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.finish_relay(true, w, cx);
                            })),
                    ),
            )
    }
}

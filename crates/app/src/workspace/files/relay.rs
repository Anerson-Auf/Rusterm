use super::*;
use rusterm_session::{Hop, SessionId, SftpPeer};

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
    items: Arc<Vec<Entry>>,
    conflicts: Arc<BTreeSet<String>>,
    preview: Option<Arc<Listing>>,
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
        let selection = &tab.files.selected_remote;
        let items = if selection.contains(&item.name) && selection.len() > 1 {
            let Some(listing) = &tab.files.list else {
                return;
            };
            let items = listing
                .entries
                .iter()
                .filter(|entry| !entry.directory && selection.contains(&entry.name))
                .cloned()
                .collect::<Vec<_>>();
            if items.len() != selection.len() {
                return;
            }
            items
        } else {
            vec![item]
        };
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let files = &mut self.current_mut().unwrap().files;
        files.status = None;
        files.location = None;
        files.relay = Some(Review {
            items: Arc::new(items),
            conflicts: Arc::default(),
            preview: None,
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
                .and_then(|dest| {
                    let tab = self.tabs.iter().find(|t| t.session.id == dest.session)?;
                    if !Arc::ptr_eq(tab.files.list.as_ref()?, review.preview.as_ref()?) {
                        return None;
                    }
                    Some((dest.validate(&self.tabs)?, dest.path.clone()))
                });
            let tab = self.current_mut().unwrap();
            if let Some((peer, directory)) = peer
                && tab.state.ready()
                && !tab.files.busy()
                && tab.files.path() == review.source
            {
                tab.start_relay(Arc::unwrap_or_clone(review.items), peer, directory);
            } else {
                tab.files.status = Some(Notice::Error(tr::relay_changed().into()));
            }
        }
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    fn select_destination(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(review) = self.current().and_then(|t| t.files.relay.as_ref()) else {
            return;
        };
        let Some(dest) = review.destinations.get(index) else {
            return;
        };
        let Some(listing) = self
            .tabs
            .iter()
            .find(|t| t.session.id == dest.session)
            .and_then(|t| t.files.list.clone())
        else {
            return;
        };
        let planned: BTreeSet<&str> = review.items.iter().map(|e| e.name.as_str()).collect();
        let conflicts = listing
            .entries
            .iter()
            .filter(|item| planned.contains(item.name.as_str()))
            .map(|item| item.name.clone())
            .collect();
        let Some(review) = self.current_mut().and_then(|t| t.files.relay.as_mut()) else {
            return;
        };
        if index < review.destinations.len() {
            review.selected = Some(index);
            review.conflicts = Arc::new(conflicts);
            review.preview = Some(listing);
            review.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub(super) fn relay_panel(&self, tab: &Tab, review: &Review, cx: &Context<Self>) -> Div {
        let source = Hop::from(tab.profile.as_ref().unwrap()).label();
        let items = review.items.clone();
        let conflicts = review.conflicts.clone();
        let multiple = items.len() > 1;
        let summary = if multiple {
            let size = items
                .iter()
                .fold(0u64, |n, item| n.saturating_add(item.size));
            format!(
                "{}  {}",
                review.source,
                tr::selected_files(items.len(), &pretty(size))
            )
        } else {
            let path = join(&review.source, &items[0].name).unwrap_or_default();
            format!("{path}  ({})", pretty(items[0].size))
        };
        let rows = review.destinations.clone();
        let count = rows.len();
        let selected = review.selected;
        let target = selected.and_then(|i| review.destinations.get(i));
        let valid = target.is_some_and(|dest| {
            dest.validate(&self.tabs).is_some()
                && self
                    .tabs
                    .iter()
                    .find(|t| t.session.id == dest.session)
                    .and_then(|t| t.files.list.as_ref())
                    .zip(review.preview.as_ref())
                    .is_some_and(|(now, old)| Arc::ptr_eq(now, old))
        });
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
            .child(line("relay-source", summary))
            .when(multiple, |d| {
                d.child(
                    uniform_list("relay-items", items.len(), move |range, _, cx| {
                        range
                            .map(|index| {
                                let item = &items[index];
                                row()
                                    .id(("relay-item", index))
                                    .h(px(23.))
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .child(item.name.clone()),
                                    )
                                    .when(conflicts.contains(&item.name), |r| {
                                        r.child(muted(cx).child(tr::name_conflicts()))
                                    })
                                    .test_support()
                            })
                            .collect()
                    })
                    .h(px(72.))
                    .flex_shrink_0(),
                )
            })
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
                    if multiple {
                        dest.path.clone()
                    } else {
                        join(&dest.path, &review.items[0].name).unwrap_or_default()
                    },
                ))
            })
            .child(muted(cx).child(if selected.is_some() && !valid {
                tr::relay_changed().to_owned()
            } else {
                format!(
                    "{}  {}  {conflict}",
                    tr::name_conflicts(),
                    review.conflicts.len()
                )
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

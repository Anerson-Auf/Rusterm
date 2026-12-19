use super::*;
#[cfg(test)]
mod tests;
use rusterm_session::bookmarks::{Change, Owner};
use uuid::Uuid;

pub(super) struct Panel {
    side: Side,
    owner: Owner,
    path: String,
    entries: Vec<String>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    pending: Option<Uuid>,
    error: Option<String>,
    focus: FocusHandle,
}

impl Workspace {
    pub(super) fn bookmark_button(&self, tab: &Tab, side: Side, cx: &Context<Self>) -> Button {
        let local = side == Side::Local;
        let available = if local {
            tab.files.local.path.is_some()
        } else {
            tab.files.list.is_some() && tab.session.verified_fingerprint().is_some()
        };
        let id = tab.session.id;
        icon(
            if local {
                "local-bookmarks"
            } else {
                "remote-bookmarks"
            },
            IconName::Star,
            tr::folder_bookmarks(),
        )
        .disabled(!available || tab.files.busy() || self.storage_error.is_some())
        .on_click(cx.listener(move |this, _, w, cx| {
            if this.current().is_some_and(|t| t.session.id == id) {
                this.open_bookmarks(side, w, cx);
            }
        }))
    }

    fn open_bookmarks(&mut self, side: Side, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self
            .current_mut()
            .filter(|t| t.state.ready() && !t.files.busy())
        else {
            return;
        };
        let (owner, path) = match side {
            Side::Local => {
                let Some(path) = tab.files.local.path.as_deref().and_then(|p| p.to_str()) else {
                    return;
                };
                (Owner::Computer, path.to_owned())
            }
            Side::Remote => {
                let (Some(profile), Some(pin), Some(list)) = (
                    &tab.profile,
                    tab.session.verified_fingerprint(),
                    &tab.files.list,
                ) else {
                    return;
                };
                (
                    Owner::remote(profile, &tab.options.via, pin),
                    list.path.clone(),
                )
            }
        };
        tab.files.close_location();
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        tab.files.bookmarks = Some(Panel {
            side,
            owner,
            path,
            entries: vec![],
            cursor: 0,
            scroll: Default::default(),
            pending: None,
            error: None,
            focus,
        });
        self.edit_bookmarks(Change::Load, cx);
    }

    fn edit_bookmarks(&mut self, change: Change, cx: &mut Context<Self>) {
        let Some(panel) = self
            .current_mut()
            .and_then(|t| t.files.bookmarks.as_mut())
            .filter(|p| p.pending.is_none())
        else {
            return;
        };
        let id = Uuid::new_v4();
        panel.pending = Some(id);
        panel.error = None;
        let owner = panel.owner.clone();
        let result = self.store.bookmarks(owner, change);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = result
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr::store_unavailable())));
            let _ = view.update(cx, |this, cx| {
                let Some(panel) = this
                    .current_mut()
                    .and_then(|t| t.files.bookmarks.as_mut())
                    .filter(|p| p.pending == Some(id))
                else {
                    return;
                };
                panel.pending = None;
                match result {
                    Ok(entries) => {
                        let current = panel.entries.get(panel.cursor);
                        panel.cursor = current
                            .and_then(|key| entries.iter().position(|p| p == key))
                            .unwrap_or_else(|| panel.cursor.min(entries.len().saturating_sub(1)));
                        panel.entries = entries;
                    }
                    Err(error) => panel.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_bookmarks(&mut self, path: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let Some(panel) = tab.files.bookmarks.take() else {
            return;
        };
        if let Some(path) = path.filter(|p| panel.pending.is_none() && panel.entries.contains(p)) {
            let id = tab.session.id;
            match panel.side {
                Side::Remote => tab.request(path, FileAction::List),
                Side::Local => self.read_local(id, Some(path.into()), Navigation::Open, cx),
            }
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn bookmark_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self.current_mut().and_then(|t| t.files.bookmarks.as_mut()) else {
            return false;
        };
        if !panel.focus.contains_focused(w, cx) {
            return false;
        }
        match k.key.as_str() {
            "escape" => self.close_bookmarks(None, w, cx),
            "up" | "down" if !panel.entries.is_empty() => {
                panel.focus.focus(w, cx);
                panel.cursor = if k.key == "up" {
                    panel.cursor.saturating_sub(1)
                } else {
                    (panel.cursor + 1).min(panel.entries.len() - 1)
                };
                panel
                    .scroll
                    .scroll_to_item(panel.cursor, ScrollStrategy::Nearest);
                cx.notify();
            }
            "enter" if panel.pending.is_none() && panel.focus.is_focused(w) => {
                if let Some(path) = panel.entries.get(panel.cursor).cloned() {
                    self.close_bookmarks(Some(path), w, cx)
                }
            }
            _ => return false,
        }
        true
    }

    fn bookmark_row(path: &str, selected: bool, busy: bool, cx: &Context<Self>) -> Div {
        let path = path.to_string();
        let remove = path.clone();
        row()
            .h(px(history::ROW_HEIGHT))
            .child(
                div()
                    .id(SharedString::from(format!("bookmark-{path}")))
                    .role(Role::Button)
                    .aria_label(path.clone())
                    .truncate()
                    .min_w_0()
                    .flex_1()
                    .px_1()
                    .text_ellipsis_start()
                    .when(selected, |d| d.bg(rgb(colors(cx).selection)))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.underline())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.close_bookmarks(Some(path.clone()), w, cx)
                            }))
                    })
                    .child(remove.clone())
                    .test_support(),
            )
            .child(
                icon(
                    SharedString::from(format!("unbookmark-{remove}")),
                    IconName::StarFill,
                    tr::bookmark_remove(),
                )
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_bookmarks(Change::Remove(remove.clone()), cx)
                })),
            )
    }

    pub(super) fn bookmark_panel(&self, tab: &Tab, panel: &Panel, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let id = tab.session.id;
        let count = panel.entries.len();
        let saved = panel.entries.contains(&panel.path);
        let path = panel.path.clone();
        let label = if saved {
            tr::bookmark_remove()
        } else {
            tr::bookmark_add()
        };
        column()
            .track_focus(&panel.focus)
            .flex_1()
            .min_w_0()
            .p_2()
            .gap_1()
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(tr::folder_bookmarks()),
                    )
                    .child(
                        icon("close-bookmarks", IconName::Close, tr::close()).on_click(
                            cx.listener(|this, _, w, cx| this.close_bookmarks(None, w, cx)),
                        ),
                    ),
            )
            .child(muted(cx).truncate().child(path.clone()))
            .child(
                Button::new("bookmark-current")
                    .small()
                    .label(label)
                    .icon(if saved {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    })
                    .disabled(panel.pending.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let change = if saved {
                            Change::Remove(path.clone())
                        } else {
                            Change::Add(path.clone())
                        };
                        this.edit_bookmarks(change, cx)
                    })),
            )
            .when_some(panel.error.clone(), |d, error| {
                d.child(muted(cx).text_color(rgb(colors(cx).error)).child(error))
            })
            .when(count == 0 && panel.error.is_none(), |d| {
                d.child(muted(cx).child(if panel.pending.is_some() {
                    tr::loading_folder()
                } else {
                    tr::bookmark_empty()
                }))
            })
            .child(
                uniform_list(("bookmarks", tab.id), count, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(panel) = this
                            .current()
                            .filter(|t| t.session.id == id)
                            .and_then(|t| t.files.bookmarks.as_ref())
                        else {
                            return vec![];
                        };
                        range
                            .filter_map(|index| {
                                let path = panel.entries.get(index)?;
                                Some(Self::bookmark_row(
                                    path,
                                    index == panel.cursor,
                                    panel.pending.is_some(),
                                    cx,
                                ))
                            })
                            .collect()
                    })
                })
                .track_scroll(&panel.scroll)
                .min_h_0()
                .flex_1(),
            )
    }
}

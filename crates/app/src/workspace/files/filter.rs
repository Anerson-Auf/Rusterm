use super::*;
use gpui_kit::component::input::InputEvent;

#[cfg(test)]
mod tests;

#[derive(Default, Clone, Copy)]
struct Options {
    by_size: bool,
    reverse: bool,
    hide: bool,
}

enum Source {
    Local(Arc<Vec<Entry>>),
    Remote(Arc<Listing>),
}

impl Source {
    fn entries(&self) -> &[Entry] {
        match self {
            Self::Local(entries) => entries,
            Self::Remote(list) => &list.entries,
        }
    }
}

impl Options {
    fn rows(self, entries: &[Entry], needle: &str) -> Vec<usize> {
        let needle = needle.trim().to_lowercase();
        let mut rows = entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                if self.hide && entry.hidden {
                    return None;
                }
                (needle.is_empty() || entry.name.to_lowercase().contains(&needle)).then_some(i)
            })
            .collect::<Vec<_>>();
        if self.by_size || self.reverse {
            rows.sort_unstable_by(|&a, &b| {
                let (a, b) = (&entries[a], &entries[b]);
                b.directory.cmp(&a.directory).then_with(|| {
                    if self.by_size && !a.directory {
                        let size = a.size.cmp(&b.size);
                        (if self.reverse { size.reverse() } else { size })
                            .then_with(|| a.name.cmp(&b.name))
                    } else if self.reverse && !self.by_size {
                        b.name.cmp(&a.name)
                    } else {
                        a.name.cmp(&b.name)
                    }
                })
            });
        }
        rows
    }
}

pub(super) struct Filter {
    input: Entity<InputState>,
    options: Options,
    rows: Option<Vec<usize>>,
    pub scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    revision: u64,
    busy: bool,
    _change: Subscription,
}

impl Filter {
    fn new(side: Side, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = field(w, cx, tr::filter_files());
        let change = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(tab) = this.current_mut()
                && tab.files.filter(side).is_some_and(|f| f.input == input)
            {
                tab.update_filter(side, false, cx);
            }
        });
        input.update(cx, |field, cx| field.focus(w, cx));
        Self {
            input,
            options: Options::default(),
            rows: None,
            scroll: UniformListScrollHandle::default(),
            task: None,
            revision: 0,
            busy: false,
            _change: change,
        }
    }

    fn count(&self, len: usize) -> usize {
        self.rows.as_ref().map_or(len, Vec::len)
    }

    fn item(&self, i: usize) -> Option<usize> {
        self.rows.as_ref().map_or(Some(i), |r| r.get(i).copied())
    }
}

impl Browser {
    fn filter(&self, side: Side) -> Option<&Filter> {
        match side {
            Side::Local => self.local_filter.as_ref(),
            Side::Remote => self.remote_filter.as_ref(),
        }
    }

    fn filter_slot(&mut self, side: Side) -> &mut Option<Filter> {
        match side {
            Side::Local => &mut self.local_filter,
            Side::Remote => &mut self.remote_filter,
        }
    }

    pub(super) fn refresh_filters(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        for filter in [&self.local_filter, &self.remote_filter]
            .into_iter()
            .flatten()
        {
            filter.input.update(cx, |input, cx| {
                input.set_placeholder(tr::filter_files(), w, cx)
            });
        }
    }

    pub(super) fn filtering(&self) -> bool {
        self.local_filter.as_ref().is_some_and(|f| f.busy)
            || self.remote_filter.as_ref().is_some_and(|f| f.busy)
    }

    pub(super) fn count(&self, side: Side, len: usize) -> usize {
        if side == Side::Remote && self.preview.is_some() {
            return len;
        }
        self.filter(side).map_or(len, |f| f.count(len))
    }

    pub(super) fn row_index(&self, side: Side, i: usize) -> Option<usize> {
        if side == Side::Remote && self.preview.is_some() {
            return Some(i);
        }
        self.filter(side).map_or(Some(i), |f| f.item(i))
    }

    pub(super) fn contains_visible(&self, side: Side, name: &str, directory: bool) -> bool {
        let entries = match side {
            Side::Local => self.local.entries.as_slice(),
            Side::Remote => {
                let Some(list) = &self.list else { return false };
                list.entries.as_slice()
            }
        };
        let matches = |e: &Entry| e.directory == directory && e.name == name;
        if let Some(rows) = self.filter(side).and_then(|f| f.rows.as_deref()) {
            rows.iter().any(|&i| entries.get(i).is_some_and(matches))
        } else {
            entries.iter().any(matches)
        }
    }

    pub(super) fn list_scroll(&self, side: Side) -> &UniformListScrollHandle {
        if side == Side::Remote
            && let Some(p) = &self.preview
        {
            return &p.scroll;
        }
        if let Some(filter) = self.filter(side) {
            return &filter.scroll;
        }
        match side {
            Side::Local => &self.local.history.scroll,
            Side::Remote => &self.history.scroll,
        }
    }
}

impl Tab {
    pub(in crate::workspace) fn refresh_remote_filter(&mut self, cx: &mut Context<Workspace>) {
        self.update_filter(Side::Remote, true, cx);
    }

    pub(super) fn update_filter(
        &mut self,
        side: Side,
        preserve: bool,
        cx: &mut Context<Workspace>,
    ) {
        let files = &mut self.files;
        if files.filter(side).is_none() {
            return;
        }
        let source = match side {
            Side::Local => {
                files.selected_local.clear();
                Source::Local(files.local.entries.clone())
            }
            Side::Remote => {
                let Some(list) = files.list.clone() else {
                    return;
                };
                files.selected_remote.clear();
                Source::Remote(list)
            }
        };
        let filter = files.filter_slot(side).as_mut().unwrap();
        let needle = filter.input.read(cx).value();
        let options = filter.options;
        let id = self.session.id;
        let entity = filter.input.entity_id();
        filter.revision += 1;
        let revision = filter.revision;
        filter.task = None;
        filter.busy = false;
        if !preserve {
            filter.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
        if needle.trim().is_empty() && !options.hide && !options.reverse && !options.by_size {
            filter.rows = None;
            return;
        }
        if preserve {
            filter.rows = None;
        }
        filter.busy = true;
        let work = cx
            .background_executor()
            .spawn(async move { options.rows(source.entries(), &needle) });
        filter.task = Some(cx.spawn(async move |view, cx| {
            let rows = work.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(tab) = this.tabs.iter_mut().find(|t| t.session.id == id)
                    && let Some(filter) = tab.files.filter_slot(side)
                    && filter.input.entity_id() == entity
                    && filter.revision == revision
                {
                    filter.rows = Some(rows);
                    filter.busy = false;
                    cx.notify();
                }
            });
        }));
    }
}

impl Workspace {
    fn toggle_filter(&mut self, side: Side, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut() else {
            return;
        };
        let files = &mut tab.files;
        let slot = files.filter_slot(side);
        if slot.take().is_none() {
            let mut filter = Filter::new(side, w, cx);
            filter.scroll = {
                let scroll = UniformListScrollHandle::default();
                let offset = files.list_scroll(side).0.borrow().base_handle.offset();
                scroll.0.borrow().base_handle.set_offset(offset);
                scroll
            };
            *files.filter_slot(side) = Some(filter);
            files.location = None;
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn filter_button(&self, files: &Browser, side: Side, cx: &Context<Self>) -> Button {
        let id = if side == Side::Local {
            "filter-local"
        } else {
            "filter-remote"
        };
        let open = files.filter(side).is_some();
        let available = match side {
            Side::Local => files.local.path.is_some(),
            Side::Remote => files.list.is_some(),
        };
        icon(
            id,
            if open {
                IconName::Close
            } else {
                IconName::Search
            },
            if open {
                tr::close()
            } else {
                tr::filter_files()
            },
        )
        .aria_selected(open)
        .disabled(
            !available
                || files.local.loading
                || files.pending.is_some()
                || files.checking_drop.is_some(),
        )
        .on_click(cx.listener(move |this, _, w, cx| this.toggle_filter(side, w, cx)))
    }

    pub(super) fn filter_bar(
        &self,
        files: &Browser,
        side: Side,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let filter = files.filter(side)?;
        let Options {
            by_size,
            reverse,
            hide,
        } = filter.options;
        let local = side == Side::Local;
        let disabled =
            files.local.loading || files.pending.is_some() || files.checking_drop.is_some();
        let change = |update: fn(&mut Options)| {
            cx.listener(move |this, _, _, cx| {
                if let Some(tab) = this.current_mut()
                    && let Some(f) = tab.files.filter_slot(side)
                {
                    update(&mut f.options);
                    tab.update_filter(side, false, cx);
                }
            })
        };
        Some(
            row()
                .gap_1()
                .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                    if e.keystroke.key == "escape" {
                        this.toggle_filter(side, w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(
                    div().min_w_0().flex_1().child(
                        Input::new(&filter.input)
                            .id(if local { "local-query" } else { "remote-query" })
                            .small()
                            .aria_label(tr::filter_files())
                            .disabled(disabled)
                            .cleanable(true),
                    ),
                )
                .child(
                    Button::new(if local { "local-sort" } else { "remote-sort" })
                        .small()
                        .label(if by_size {
                            tr::sort_size()
                        } else {
                            tr::sort_name()
                        })
                        .tooltip(if by_size {
                            tr::sort_by_name()
                        } else {
                            tr::sort_by_size()
                        })
                        .disabled(disabled)
                        .on_click(change(|o| {
                            o.by_size = !o.by_size;
                            o.reverse = o.by_size;
                        })),
                )
                .child(
                    icon(
                        if local { "local-order" } else { "remote-order" },
                        if reverse {
                            IconName::ArrowDown
                        } else {
                            IconName::ArrowUp
                        },
                        if reverse {
                            tr::sort_ascending()
                        } else {
                            tr::sort_descending()
                        },
                    )
                    .disabled(disabled)
                    .on_click(change(|o| o.reverse = !o.reverse)),
                )
                .child(
                    icon(
                        if local {
                            "local-hidden"
                        } else {
                            "remote-hidden"
                        },
                        if hide {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        },
                        if hide {
                            tr::show_hidden()
                        } else {
                            tr::hide_hidden()
                        },
                    )
                    .disabled(disabled)
                    .aria_selected(!hide)
                    .on_click(change(|o| o.hide = !o.hide)),
                ),
        )
    }
}

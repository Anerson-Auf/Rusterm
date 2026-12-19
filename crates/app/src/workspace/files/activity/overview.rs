use super::*;
use rusterm_session::SessionId;

#[cfg(test)]
mod tests;

pub(in crate::workspace) struct Overview {
    selected: SessionId,
    offset: usize,
    scroll: UniformListScrollHandle,
    previous: Option<FocusHandle>,
}

struct Group {
    start: usize,
    count: usize,
    session: SessionId,
    tab: usize,
}

// Index tabs only. A queue can hold as many files as the remote listing.
fn groups(tabs: &[Tab]) -> (Vec<Group>, usize) {
    let mut total = 0;
    let mut groups = Vec::new();
    for (index, tab) in tabs.iter().enumerate() {
        if !tab.state.ready() || tab.profile.is_none() || !tab.files.has_transfers() {
            continue;
        }
        let count = 1 + tab.files.remaining();
        groups.push(Group {
            start: total,
            count,
            session: tab.session.id,
            tab: index,
        });
        total += count;
    }
    (groups, total)
}

fn locate(groups: &[Group], index: usize) -> Option<(&Group, usize)> {
    let pos = groups.partition_point(|g| g.start <= index);
    let group = groups.get(pos.checked_sub(1)?)?;
    let offset = index - group.start;
    (offset < group.count).then_some((group, offset))
}

impl Overview {
    fn index(&self, groups: &[Group]) -> usize {
        groups
            .iter()
            .find(|g| g.session == self.selected)
            .map_or(0, |g| g.start + self.offset.min(g.count - 1))
    }
}

impl Workspace {
    pub(super) fn all_queues(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let (groups, _) = groups(&self.tabs);
        if groups.len() < 2 {
            return false;
        }
        let first = groups
            .iter()
            .find(|g| self.tabs[g.tab].files.transferring())
            .unwrap_or(&groups[0]);
        let scroll = UniformListScrollHandle::default();
        scroll.scroll_to_item(first.start, ScrollStrategy::Top);
        self.overview = Some(Overview {
            selected: first.session,
            offset: 0,
            scroll,
            previous: w.focused(cx),
        });
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    fn leave_overview(
        &mut self,
        target: Option<SessionId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.overview.take() else {
            return;
        };
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|t| Some(t.session.id) == target && t.state.ready() && t.files.has_transfers())
        {
            self.show_queue(tab.id, w, cx);
        } else if let Some(focus) = panel.previous {
            focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn overview_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.overview else {
            return;
        };
        let (groups, total) = groups(&self.tabs);
        let index = panel.index(&groups);
        match event.keystroke.key.as_str() {
            "escape" => self.leave_overview(None, w, cx),
            "enter" => {
                let selected = locate(&groups, index).map(|(group, _)| group.session);
                self.leave_overview(selected, w, cx)
            }
            key => {
                let next = match key {
                    "up" => index.saturating_sub(1),
                    "down" => index + 1,
                    "home" => 0,
                    "end" => total.saturating_sub(1),
                    _ => return,
                };
                if let Some((group, offset)) = locate(&groups, next) {
                    panel.selected = group.session;
                    panel.offset = offset;
                    panel.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn overview_row(
        tab: &Tab,
        offset: usize,
        selected: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let files = &tab.files;
        let activity = &files.activity;
        let label = rusterm_session::Hop::from(tab.profile.as_ref()?).label();
        let (name, state) = if offset > 0 {
            (
                files.queue.waiting_name(offset - 1)?.to_string(),
                tr::filter_waiting().to_string(),
            )
        } else if let Some(active) = &activity.current {
            let progress = match files.progress {
                Some(Progress::Running { done, total, .. }) => {
                    format!("{} / {}", pretty(done), pretty(total))
                }
                Some(Progress::Paused { done, total }) => {
                    tr::paused_at(pretty(done), pretty(total))
                }
                Some(Progress::Waiting) => tr::waiting_for_slot().to_string(),
                _ => tr::transfers().to_string(),
            };
            (active.name.clone(), progress)
        } else if !files.recovery.rows.is_empty() {
            (
                tr::interrupted_count(files.recovery.rows.len()),
                tr::transfers().into(),
            )
        } else {
            let (last, outcome) = activity.log.front()?;
            let result = match outcome {
                Outcome::Complete => tr::transfer_done(),
                Outcome::Skipped => tr::transfer_skipped(),
                Outcome::Stopped => tr::transfer_cancelled(),
                Outcome::Failed => tr::transfer_error(),
            };
            (last.name.clone(), result.into())
        };
        let id = tab.session.id;
        Some(
            row()
                .id(SharedString::from(format!("queue-{}-{name}", id.0)))
                .role(Role::Button)
                .aria_label(format!("{label}, {name}, {state}"))
                .h(px(48.))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .when(selected, |d| d.bg(rgb(colors(cx).selection)))
                .hover(|d| d.bg(rgb(colors(cx).selection)))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(name))
                        .child(muted(cx).truncate().child(label)),
                )
                .child(muted(cx).truncate().max_w(px(210.)).child(state))
                .child(Icon::new(IconName::ChevronRight).small())
                .on_click(cx.listener(move |this, _, w, cx| this.leave_overview(Some(id), w, cx)))
                .test_support(),
        )
    }

    pub(in crate::workspace) fn overview_page(&self, panel: &Overview, cx: &Context<Self>) -> Div {
        let (groups, total) = groups(&self.tabs);
        let cursor = panel.index(&groups);
        let view = cx.entity();
        column()
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px_4()
            .py_2()
            .gap_2()
            .child(
                row()
                    .child(div().flex_1().child(tr::all_transfers()))
                    .child(
                        Button::new("close-overview")
                            .small()
                            .label(tr::back())
                            .on_click(
                                cx.listener(|this, _, w, cx| this.leave_overview(None, w, cx)),
                            ),
                    ),
            )
            .child(muted(cx).child(tr::all_transfers_hint()))
            .child(
                uniform_list("transfer-overview", total, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        range
                            .filter_map(|index| {
                                let (group, offset) = locate(&groups, index)?;
                                let tab = this
                                    .tabs
                                    .get(group.tab)
                                    .filter(|t| t.session.id == group.session)?;
                                Self::overview_row(tab, offset, index == cursor, cx)
                            })
                            .collect()
                    })
                })
                .track_scroll(&panel.scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}

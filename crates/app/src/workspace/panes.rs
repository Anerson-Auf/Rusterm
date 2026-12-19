use super::*;
use gpui_kit::base::TestSupportExt as _;
mod model;
pub(super) use model::Groups;
use model::{Direction, Tree};

#[derive(Clone)]
struct Divider(usize);

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workspace {
    pub(super) fn pane_visible(&self, id: usize) -> bool {
        let Some(active) = self.current() else {
            return false;
        };
        if self.editor.is_some()
            || self.shortcuts.is_some()
            || self.paste.is_some()
            || active.files.layout == files::Layout::Files
            || !(active.state.ready() || active.state.closed())
        {
            return false;
        }
        id == active.id
            || self.beside() == Some(id)
            || (self.panes.zoomed.is_none()
                && self
                    .panes
                    .group(active.id)
                    .is_some_and(|tree| tree.contains(id)))
    }

    pub(super) fn has_split(&self, id: usize) -> bool {
        self.panes.group(id).is_some()
    }

    pub(super) fn choosing_pane(&self) -> bool {
        self.panes.pending.is_some()
    }

    pub(super) fn cancel_split(&mut self) -> bool {
        self.panes.pending.take().is_some()
    }

    pub(super) fn switch_pane(&mut self, id: Option<usize>) {
        self.cancel_split();
        if self.panes.zoomed != id {
            self.panes.zoomed = None;
        }
    }

    pub(super) fn pick_adjacent(&mut self, reverse: bool, w: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        let Some(active) = self.tabs.iter().position(|t| Some(t.id) == self.active) else {
            return;
        };
        let candidate = (1..count)
            .map(|offset| {
                let at = if reverse {
                    active + count - offset
                } else {
                    active + offset
                };
                &self.tabs[at % count]
            })
            .find(|t| t.state.ready() && self.panes.group(t.id).is_none());
        if let Some(tab) = candidate {
            self.pick_tab(tab.id, w, cx);
        }
    }

    pub(super) fn pick_tab(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((source, direction)) = self.panes.pending.take() {
            if self.active != Some(source)
                || !self.current().is_some_and(|tab| tab.state.ready())
                || !self.tabs.iter().any(|t| t.id == id && t.state.ready())
                || !self.panes.join(source, id, direction)
            {
                cx.notify();
                return;
            }
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                && tab.files.layout == files::Layout::Files
            {
                tab.files.layout = files::Layout::Together;
            }
        }
        self.switch(Some(id), w, cx);
    }

    pub(super) fn focus_pane(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel_split();
        if self.active != Some(id) {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                && tab.files.layout == files::Layout::Files
            {
                tab.files.layout = files::Layout::Together;
            }
            self.switch(Some(id), w, cx);
        } else {
            self.find = None;
            self.focus.focus(w, cx);
        }
    }

    pub(super) fn toggle_zoom(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.current() else {
            return false;
        };
        if self.panes.group(tab.id).is_none()
            || tab.files.layout == files::Layout::Files
            || tab.files.editing()
        {
            return false;
        }
        self.panes.zoomed = if self.panes.zoomed.is_some() {
            None
        } else {
            Some(tab.id)
        };
        self.cancel_split();
        cx.notify();
        true
    }

    pub(super) fn pane_controls(&self, tab: &Tab, cx: &Context<Self>) -> Div {
        let id = tab.id;
        let has_group = self.panes.group(id).is_some();
        let other = self
            .tabs
            .iter()
            .any(|t| t.id != id && t.state.ready() && self.panes.group(t.id).is_none());
        let zoom = self.panes.zoomed == Some(id);
        row()
            .gap_0()
            .flex_shrink_0()
            .children(
                [
                    (
                        Direction::Right,
                        "split-right",
                        IconName::PanelRightOpen,
                        tr::split_right(),
                    ),
                    (
                        Direction::Below,
                        "split-below",
                        IconName::PanelBottomOpen,
                        tr::split_below(),
                    ),
                ]
                .map(|(direction, key, glyph, hint)| {
                    let allowed = other && tab.state.ready();
                    icon(key, glyph, if other { hint } else { tr::split_another() })
                        .disabled(!allowed)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.panes.pending = Some((id, direction));
                            this.focus.focus(w, cx);
                            cx.notify();
                        }))
                }),
            )
            .when(has_group, |d| {
                d.child(
                    icon(
                        "zoom-pane",
                        if zoom {
                            IconName::Minimize
                        } else {
                            IconName::Maximize
                        },
                        if zoom {
                            tr::restore_panes()
                        } else {
                            tr::zoom_pane()
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_zoom(cx);
                    })),
                )
            })
    }

    pub(super) fn pane_prompt(&self, cx: &Context<Self>) -> Option<Div> {
        let (_, direction) = self.panes.pending?;
        let label = match direction {
            Direction::Right => tr::pick_right(),
            Direction::Below => tr::pick_below(),
        };
        Some(
            row()
                .h(px(38.))
                .px_3()
                .bg(rgb(colors(cx).selection))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    Button::new("cancel-split")
                        .small()
                        .label(tr::cancel())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_split();
                            cx.notify();
                        })),
                ),
        )
    }

    pub(super) fn terminal_group(&self, tab: &Tab, cx: &mut Context<Self>) -> AnyElement {
        if self.panes.zoomed.is_none()
            && let Some(root) = self.panes.group(tab.id)
        {
            self.render_pane(root, cx)
        } else {
            self.terminal_surface(tab, cx).into_any_element()
        }
    }

    fn render_pane(&self, tree: &Tree, cx: &mut Context<Self>) -> AnyElement {
        match tree {
            Tree::Pane(id) => {
                let id = *id;
                let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
                    return div().into_any_element();
                };
                let active = self.active == Some(id);
                let heading = if tab.state.ready() {
                    tab.label()
                } else {
                    format!("{}  {}", tab.label(), tab.state.label())
                };
                let selected = colors(cx).palette.accent;
                column()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        row()
                            .id(("pane-label", id))
                            .h(px(28.))
                            .gap_1()
                            .px_2()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .bg(rgb(if active {
                                colors(cx).selection
                            } else {
                                colors(cx).palette.panel
                            }))
                            .border_b_1()
                            .border_color(rgb(if active { selected } else { colors(cx).border }))
                            .child(
                                Icon::new(IconName::SquareTerminal).small().text_color(rgb(
                                    if active { selected } else { colors(cx).muted },
                                )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(heading),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| this.focus_pane(id, w, cx)))
                            .child(
                                icon(
                                    ("detach-pane", id),
                                    IconName::PanelRightClose,
                                    tr::detach_pane(),
                                )
                                .on_click(cx.listener(
                                    move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        if let Some(sibling) = this.panes.detach(id)
                                            && this.active == Some(id)
                                        {
                                            this.switch(Some(sibling), w, cx);
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .test_support(),
                    )
                    .child(self.terminal_surface(tab, cx))
                    .into_any_element()
            }
            Tree::Split {
                key,
                direction,
                ratio,
                first,
                second,
            } => {
                let key = *key;
                let across = *direction == Direction::Right;
                let split = relative(*ratio);
                let first = self.render_pane(first, cx);
                let second = self.render_pane(second, cx);
                div()
                    .id(("split-group", key))
                    .flex()
                    .size_full()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .when(!across, |d| d.flex_col())
                    .items_stretch()
                    .child(
                        column()
                            .flex_shrink_0()
                            .when(across, |d| d.w(split))
                            .when(!across, |d| d.h(split))
                            .child(first),
                    )
                    .child(
                        div()
                            .id(("pane-divider", key))
                            .flex_shrink_0()
                            .when(across, |d| d.w(px(6.)).cursor(CursorStyle::ResizeLeftRight))
                            .when(!across, |d| d.h(px(6.)).cursor(CursorStyle::ResizeUpDown))
                            .bg(rgb(colors(cx).border))
                            .hover(|s| s.bg(rgb(colors(cx).palette.accent)))
                            .on_drag(Divider(key), |d, _, _, cx| cx.new(|_| d.clone()))
                            .test_support(),
                    )
                    .child(column().flex_1().child(second))
                    .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Divider>, _, cx| {
                        if e.drag(cx).0 != key {
                            return;
                        }
                        let delta = e.event.position - e.bounds.origin;
                        let (pos, length, minimum) = if across {
                            (delta.x, e.bounds.size.width, 140.)
                        } else {
                            (delta.y, e.bounds.size.height, 90.)
                        };
                        let total = f32::from(length);
                        if total > 2. * minimum + 6. {
                            let ratio =
                                (f32::from(pos) - 3.).clamp(minimum, total - minimum - 6.) / total;
                            this.panes.resize(key, ratio);
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            }
        }
    }
}

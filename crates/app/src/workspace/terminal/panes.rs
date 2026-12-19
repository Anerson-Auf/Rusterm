use super::*;

const MIN_WIDTH: f32 = 340.;
const DIVIDER: f32 = 6.;

#[derive(Clone)]
struct Divider;

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workspace {
    pub(in crate::workspace) fn beside(&self) -> Option<usize> {
        let active = self.active?;
        self.pair?.into_iter().find(|&id| id != active)
    }

    pub(in crate::workspace) fn can_pair(&self, id: usize) -> bool {
        !self.choosing_pane()
            && self.current().is_some_and(|t| {
                !self.has_split(t.id)
                    && !self.has_split(id)
                    && t.id != id
                    && t.shell_ready()
                    && t.files.layout == files::Layout::Terminal
            })
            && self
                .tabs
                .iter()
                .any(|t| t.id == id && t.shell_ready() && t.files.layout == files::Layout::Terminal)
    }

    pub(in crate::workspace) fn pair_with(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(active) = self.active
            && self.can_pair(id)
        {
            self.pair = Some([active, id]);
            self.switch(Some(active), w, cx);
        }
    }

    pub(in crate::workspace) fn neighbor(&self) -> Option<usize> {
        let active = self
            .current()
            .filter(|t| t.shell_ready() && t.files.layout == files::Layout::Terminal)?
            .id;
        if self.has_split(active) || self.choosing_pane() {
            return None;
        }
        let i = self.tabs.iter().position(|t| t.id == active)?;
        self.tabs[i + 1..]
            .iter()
            .chain(&self.tabs[..i])
            .find(|t| {
                t.shell_ready()
                    && t.files.layout == files::Layout::Terminal
                    && !self.has_split(t.id)
            })
            .map(|t| t.id)
    }

    pub(in crate::workspace) fn toggle_pair(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pair.take().is_some() {
            self.focus.focus(w, cx);
            cx.notify();
        } else if let Some(other) = self.neighbor() {
            self.pair_with(other, w, cx);
        }
    }

    pub(super) fn pane_control(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let paired = self.pair.is_some();
        let enabled = paired || self.neighbor().is_some();
        let hint = if paired {
            tr::join_panes()
        } else if enabled {
            tr::split_panes()
        } else {
            tr::need_terminal()
        };
        icon(
            "split-terminal",
            if paired {
                IconName::PanelRightClose
            } else {
                IconName::PanelRightOpen
            },
            hint,
        )
        .disabled(!enabled)
        .aria_selected(paired)
        .on_click(cx.listener(|this, _, w, cx| this.toggle_pair(w, cx)))
    }

    pub(in crate::workspace) fn terminal_workspace(
        &self,
        tab: &Tab,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some([left, right]) = self.pair else {
            return self.terminal_page(tab, w, cx).into_any_element();
        };
        let get = |id| self.tabs.iter().find(|t| t.id == id);
        let (Some(first), Some(second)) = (get(left), get(right)) else {
            return self.terminal_page(tab, w, cx).into_any_element();
        };
        let width = f32::from(w.viewport_size().width) - navigation::RAIL - DIVIDER;
        let stacked = width < 2. * MIN_WIDTH;
        let mut panes = if stacked {
            column()
        } else {
            row().gap_0().items_stretch()
        };
        let mut divider = div()
            .id("shell-divider")
            .flex_shrink_0()
            .bg(rgb(colors(cx).border));
        let mut leading = column().child(self.terminal_page(first, w, cx));
        if stacked {
            leading = leading.flex_1();
            divider = divider.h(px(1.));
        } else {
            leading = leading
                .w(px(
                    (self.pane_ratio * width).clamp(MIN_WIDTH, width - MIN_WIDTH)
                ))
                .flex_shrink_0();
            divider = divider
                .w(px(DIVIDER))
                .cursor(CursorStyle::ResizeLeftRight)
                .hover(|s| s.bg(rgb(colors(cx).palette.accent)))
                .on_drag(Divider, |d, _, _, cx| cx.new(|_| d.clone()));
            panes = panes.on_drag_move(cx.listener(|v, e: &DragMoveEvent<Divider>, w, cx| {
                let width = f32::from(w.viewport_size().width) - navigation::RAIL - DIVIDER;
                if width >= 2. * MIN_WIDTH {
                    v.pane_ratio =
                        (f32::from(e.event.position.x) - navigation::RAIL - DIVIDER / 2.)
                            .clamp(MIN_WIDTH, width - MIN_WIDTH)
                            / width;
                    cx.notify();
                }
            }));
        }
        panes
            .min_w_0()
            .min_h_0()
            .flex_1()
            .child(leading)
            .child(divider.test_support())
            .child(self.terminal_page(second, w, cx))
            .into_any_element()
    }
}

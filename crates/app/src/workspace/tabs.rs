use super::*;
use gpui_kit::base::{VirtualListScrollHandle, h_virtual_list};
use std::rc::Rc;

pub(super) struct Strip {
    width: Pixels,
    scroll: VirtualListScrollHandle,
    sizes: Rc<Vec<Size<Pixels>>>,
}

impl Strip {
    pub fn new() -> Self {
        Self {
            width: px(0.),
            scroll: VirtualListScrollHandle::new(),
            sizes: Rc::default(),
        }
    }
}

impl Workspace {
    pub(super) fn reveal_active_tab(&self) {
        if let Some(id) = self.active
            && let Some(index) = self.tabs.iter().position(|tab| tab.id == id)
        {
            self.strip
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn tab_strip(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = w.viewport_size().width;
        if self.strip.sizes.len() != self.tabs.len() || self.strip.width != width {
            self.strip.width = width;
            let slot = size(if width < px(680.) { px(144.) } else { px(188.) }, px(32.));
            self.strip.sizes = Rc::new(vec![slot; self.tabs.len()]);
            self.reveal_active_tab();
        }
        h_virtual_list(
            cx.entity(),
            "tabs",
            self.strip.sizes.clone(),
            |this, range, _, cx| {
                range
                    .filter_map(|index| this.tabs.get(index))
                    .map(|tab| {
                        let id = tab.id;
                        let active = this.active == Some(id);
                        let name = SharedString::from(tab.label());
                        row()
                            .gap_0()
                            .w_full()
                            .h_full()
                            .pr_1()
                            .min_w_0()
                            .rounded_md()
                            .when(active, |r| r.bg(rgb(colors(cx).selection)))
                            .child(
                                Button::new(("tab", id))
                                    .ghost()
                                    .small()
                                    .flex_1()
                                    .min_w_0()
                                    .label(name.clone())
                                    .tooltip(name)
                                    .aria_selected(active)
                                    .icon(if tab.state.closed() {
                                        IconName::CircleX
                                    } else if tab.state.ready() {
                                        IconName::SquareTerminal
                                    } else {
                                        IconName::Loader
                                    })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.switch(Some(id), w, cx)
                                    })),
                            )
                            .child(
                                icon(("close", id), IconName::Close, tr::close_tab()).on_click(
                                    cx.listener(move |this, _, w, cx| this.close(id, w, cx)),
                                ),
                            )
                    })
                    .collect()
            },
        )
        .track_scroll(&self.strip.scroll)
        .flex_1()
        .min_w_0()
        .h(px(32.))
    }
}

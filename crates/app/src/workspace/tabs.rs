use super::*;
use gpui_kit::base::{VirtualListScrollHandle, h_virtual_list};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use std::rc::Rc;

#[derive(Clone)]
struct DragTab {
    id: usize,
    name: SharedString,
    index: usize,
    pinned: bool,
}

impl Render for DragTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded_md()
            .py_2()
            .px_3()
            .max_w(px(220.))
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).palette.accent))
            .child(Icon::new(IconName::SquareTerminal).small())
            .child(div().truncate().child(self.name.clone()))
    }
}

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
    pub(super) fn toggle_pin(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let mut tab = self.tabs.remove(index);
        tab.pinned = !tab.pinned;
        let destination = self.tabs.partition_point(|t| t.pinned);
        self.tabs.insert(destination, tab);
        self.reveal_active_tab();
        cx.notify();
    }

    pub(super) fn move_tab(&mut self, source: usize, target: usize, cx: &mut Context<Self>) {
        let position = |id| self.tabs.iter().position(|t| t.id == id);
        let (Some(from), Some(to)) = (position(source), position(target)) else {
            return;
        };
        if from == to || self.tabs[from].pinned != self.tabs[to].pinned {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.reveal_active_tab();
        cx.notify();
    }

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
                    .filter_map(|index| this.tabs.get(index).map(|t| (index, t)))
                    .map(|(index, tab)| {
                        let id = tab.id;
                        let active = this.active == Some(id);
                        let name = SharedString::from(tab.label());
                        let pinned = tab.pinned;
                        let scheme = colors(cx);
                        let view = cx.weak_entity();
                        let drag = DragTab {
                            id,
                            name: name.clone(),
                            index,
                            pinned,
                        };
                        row()
                            .id(("tab-slot", id))
                            .gap_0()
                            .w_full()
                            .h_full()
                            .pr_1()
                            .min_w_0()
                            .border_r_1()
                            .border_color(rgb(scheme.border))
                            .when(active, |r| {
                                r.bg(rgb(scheme.palette.background))
                                    .border_t_2()
                                    .border_color(rgb(scheme.palette.accent))
                            })
                            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .drag_over::<DragTab>(move |style, drag, _, _| {
                                if drag.id == id || drag.pinned != pinned {
                                    return style;
                                }
                                let edge = if drag.index < index {
                                    style.border_r_2()
                                } else {
                                    style.border_l_2()
                                };
                                edge.border_color(rgb(scheme.palette.accent))
                                    .bg(rgb(scheme.selection))
                            })
                            .on_drop(cx.listener(move |this, drag: &DragTab, _, cx| {
                                this.move_tab(drag.id, id, cx)
                            }))
                            .child(
                                Button::new(("tab", id))
                                    .ghost()
                                    .small()
                                    .flex_1()
                                    .min_w_0()
                                    .label(
                                        tab.profile
                                            .as_ref()
                                            .map(|p| SharedString::from(p.host.clone()))
                                            .unwrap_or_else(|| name.clone()),
                                    )
                                    .tooltip(name)
                                    .aria_selected(active)
                                    .icon(if tab.state.closed() {
                                        IconName::CircleX
                                    } else if tab.state.ready() && tab.profile.is_some() {
                                        IconName::HardDrive
                                    } else if tab.state.ready() {
                                        IconName::SquareTerminal
                                    } else {
                                        IconName::Loader
                                    })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.switch(Some(id), w, cx)
                                    })),
                            )
                            .when_else(
                                pinned,
                                |r| {
                                    r.child(
                                        icon(("unpin", id), IconName::Star, tr::unpin_tab())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_pin(id, cx)
                                            })),
                                    )
                                },
                                |r| {
                                    r.child(
                                        icon(("close", id), IconName::Close, tr::close_tab())
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.close(id, w, cx)
                                            })),
                                    )
                                },
                            )
                            .context_menu(move |menu, _, _| {
                                let pin = view.clone();
                                let duplicate = view.clone();
                                let close = view.clone();
                                menu.item(
                                    PopupMenuItem::new(if pinned {
                                        tr::unpin_tab()
                                    } else {
                                        tr::pin_tab()
                                    })
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = pin.update(cx, |v, cx| v.toggle_pin(id, cx));
                                        },
                                    ),
                                )
                                .item(PopupMenuItem::new(tr::duplicate_tab()).on_click(
                                    move |_, w, cx| {
                                        let _ = duplicate.update(cx, |v, cx| {
                                            let Some(tab) = v.tabs.iter().find(|t| t.id == id)
                                            else {
                                                return;
                                            };
                                            if let Some(p) = tab.profile.clone() {
                                                v.load_profile(&p, w, cx);
                                            } else {
                                                v.start(Target::Local, w, cx);
                                            }
                                        });
                                    },
                                ))
                                .separator()
                                .item(
                                    PopupMenuItem::new(tr::close_tab()).on_click(
                                        move |_, w, cx| {
                                            let _ = close.update(cx, |v, cx| v.close(id, w, cx));
                                        },
                                    ),
                                )
                            })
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

use super::*;
use gpui_kit::base::{VirtualListScrollHandle, h_virtual_list};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use std::rc::Rc;

#[cfg(test)]
mod tests;

gpui_kit::assets::icon_assets!(Pins, [Pin]);

struct Lane {
    scroll: VirtualListScrollHandle,
    sizes: Rc<Vec<Size<Pixels>>>,
}

impl Default for Lane {
    fn default() -> Self {
        Self {
            scroll: VirtualListScrollHandle::new(),
            sizes: Rc::default(),
        }
    }
}

impl Lane {
    fn resize(&mut self, count: usize, width: Pixels) -> bool {
        let slot = size(width, px(32.));
        if self.sizes.len() == count && self.sizes.first().is_none_or(|s| *s == slot) {
            return false;
        }
        self.sizes = Rc::new(vec![slot; count]);
        true
    }
}

pub(super) struct Strip {
    pub(super) pinned: usize,
    width: Pixels,
    pins: Lane,
    tabs: Lane,
    pin: Icon,
}

impl Strip {
    pub fn new() -> Self {
        let svg = Pins.load("icons/pin.svg").unwrap().expect("bundled pin");
        Self {
            pinned: 0,
            width: px(0.),
            pins: Lane::default(),
            tabs: Lane::default(),
            pin: Icon::default().data(&svg),
        }
    }

    pub(super) fn remove(&mut self, index: usize) {
        if index < self.pinned {
            self.pinned -= 1;
        }
    }
}

#[derive(Clone)]
struct DragTab {
    index: usize,
    workspace: EntityId,
    id: usize,
    label: SharedString,
    pinned: bool,
}

impl Render for DragTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded_md()
            .py_1()
            .px_2()
            .max_w(px(280.))
            .bg(rgb(colors(cx).palette.panel))
            .border_1()
            .border_color(rgb(colors(cx).palette.accent))
            .text_color(rgb(colors(cx).palette.text))
            .child(Icon::new(IconName::SquareTerminal).small())
            .child(div().truncate().child(self.label.clone()))
    }
}

impl Workspace {
    pub(super) fn reveal_active_tab(&self) {
        if let Some(id) = self.active
            && let Some(index) = self.tabs.iter().position(|tab| tab.id == id)
        {
            let count = self.strip.pins.sizes.len();
            let (lane, slot) = if index < count {
                (&self.strip.pins, index)
            } else {
                (&self.strip.tabs, index - count)
            };
            lane.scroll.scroll_to_item(slot, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn pin_tab(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        if index < self.strip.pinned {
            self.strip.pinned -= 1;
            self.tabs.insert(self.strip.pinned, tab);
        } else {
            self.tabs.insert(self.strip.pinned, tab);
            self.strip.pinned += 1;
        }
        self.reveal_active_tab();
        cx.notify();
    }

    pub(super) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let (Some(a), Some(b)) = (
            self.tabs.iter().position(|t| t.id == from),
            self.tabs.iter().position(|t| t.id == to),
        ) else {
            return;
        };
        if a == b || (a < self.strip.pinned) != (b < self.strip.pinned) {
            return;
        }
        let tab = self.tabs.remove(a);
        self.tabs.insert(b, tab);
        self.reveal_active_tab();
        cx.notify();
    }

    pub(super) fn tab_shortcut(&mut self, action: Option<Binding>, cx: &mut Context<Self>) -> bool {
        let Some(action @ (Binding::Pin | Binding::Left | Binding::Right)) = action else {
            return false;
        };
        let Some(active) = self.active else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|t| t.id == active) else {
            return false;
        };
        match action {
            Binding::Pin => self.pin_tab(active, cx),
            Binding::Left | Binding::Right => {
                let delta = if action == Binding::Left { -1 } else { 1 };
                if let Some(dest) = index
                    .checked_add_signed(delta)
                    .and_then(|i| self.tabs.get(i))
                {
                    self.move_tab(active, dest.id, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn tab_strip(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = w.viewport_size().width;
        let pins = if width >= px(860.) && self.strip.pinned < self.tabs.len() {
            self.strip.pinned
        } else {
            0
        };
        let slot = if width < px(680.) { px(144.) } else { px(188.) };
        let resized = self.strip.pins.resize(pins, px(156.));
        if self.strip.tabs.resize(self.tabs.len() - pins, slot)
            || resized
            || self.strip.width != width
        {
            self.strip.width = width;
            self.reveal_active_tab();
        }
        row()
            .gap_1()
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .when(pins > 0, |r| {
                let pin_width =
                    px((pins as f32 * 156.).min(((f32::from(width) - 436.) * 0.42).max(156.)));
                r.child(
                    div()
                        .flex()
                        .w(pin_width)
                        .h_full()
                        .flex_shrink_0()
                        .child(self.tab_lane(true, cx)),
                )
                .child(div().h(px(20.)).w(px(1.)).bg(rgb(colors(cx).border)))
            })
            .child(self.tab_lane(false, cx))
    }

    fn tab_lane(&self, pinned: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (key, lane, start) = if pinned {
            ("pinned-tabs", &self.strip.pins, 0)
        } else {
            ("tabs", &self.strip.tabs, self.strip.pins.sizes.len())
        };
        h_virtual_list(
            cx.entity(),
            key,
            lane.sizes.clone(),
            move |this, range, _, cx| {
                range
                    .filter_map(|index| {
                        let i = index + start;
                        let tab = this.tabs.get(i)?;
                        Some(this.tab_button(tab, i, cx))
                    })
                    .collect()
            },
        )
        .track_scroll(&lane.scroll)
        .flex_1()
        .min_w_0()
        .h(px(32.))
    }

    fn tab_button(&self, tab: &Tab, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let pinned = index < self.strip.pinned;
        let view = cx.weak_entity();
        let scheme = colors(cx);
        let id = tab.id;
        let active = self.active == Some(id);
        let can_pair = self.can_pair(id);
        let alert = tab.watch.as_ref().is_some_and(|w| w.hit);
        let name = SharedString::from(tab.label());
        let hint = if pinned {
            tr::unpin_tab()
        } else {
            tr::pin_tab()
        };
        let pin_color = if pinned {
            scheme.palette.accent
        } else {
            scheme.muted
        };
        let workspace = cx.entity_id();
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
            .when(alert, |d| {
                d.bg(rgb(scheme.selection))
                    .border_b_2()
                    .border_color(rgb(scheme.palette.accent))
            })
            .drag_over::<DragTab>(move |style, drag, _, cx| {
                if drag.workspace != workspace || drag.id == id || drag.pinned != pinned {
                    return style;
                }
                let scheme = colors(cx);
                let edge = if drag.index < index {
                    style.border_r_2()
                } else {
                    style.border_l_2()
                };
                edge.border_color(rgb(scheme.palette.accent))
                    .bg(rgb(scheme.selection))
            })
            .on_drop(cx.listener(move |this, drag: &DragTab, _, cx| {
                if drag.workspace == workspace {
                    this.move_tab(drag.id, id, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id(("drag-tab", id))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .on_drag(
                        DragTab {
                            index,
                            workspace,
                            id,
                            label: name.clone(),
                            pinned,
                        },
                        |drag, _, _, cx| cx.new(|_| drag.clone()),
                    )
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
                            .tooltip(if alert {
                                SharedString::from(format!("{}  {name}", tr::watch_hit()))
                            } else {
                                name
                            })
                            .aria_selected(active)
                            .icon(if alert {
                                IconName::Search
                            } else if tab.state.closed() {
                                IconName::CircleX
                            } else if tab.state.ready() && tab.profile.is_some() {
                                IconName::HardDrive
                            } else if tab.state.ready() {
                                IconName::SquareTerminal
                            } else {
                                IconName::Loader
                            })
                            .on_click(cx.listener(move |this, _, w, cx| this.pick_tab(id, w, cx))),
                    ),
            )
            .child(
                Button::new((if pinned { "unpin" } else { "pin-tab" }, id))
                    .ghost()
                    .small()
                    .icon(self.strip.pin.clone().text_color(rgb(pin_color)))
                    .tooltip(hint)
                    .accessibility_label(hint)
                    .aria_selected(pinned)
                    .on_click(cx.listener(move |this, _, _, cx| this.pin_tab(id, cx))),
            )
            .when(!pinned, |r| {
                r.child(
                    icon(("close", id), IconName::Close, tr::close_tab())
                        .on_click(cx.listener(move |this, _, w, cx| this.close(id, w, cx))),
                )
            })
            .context_menu(move |menu, _, _| {
                let pin = view.clone();
                let duplicate = view.clone();
                let close = view.clone();
                let beside = view.clone();
                menu.item(
                    PopupMenuItem::new(if pinned {
                        tr::unpin_tab()
                    } else {
                        tr::pin_tab()
                    })
                    .on_click(move |_, _, cx| {
                        let _ = pin.update(cx, |v, cx| v.pin_tab(id, cx));
                    }),
                )
                .item(
                    PopupMenuItem::new(tr::duplicate_tab()).on_click(move |_, w, cx| {
                        let _ = duplicate.update(cx, |v, cx| {
                            let Some(tab) = v.tabs.iter().find(|t| t.id == id) else {
                                return;
                            };
                            if let Some(config) = tab.session.serial.clone() {
                                v.serial_dialog(Some(config), None, w, cx);
                            } else if let Some(p) = tab.profile.clone() {
                                let via = tab.options.via.clone();
                                let server = tab.server_id;
                                let file_only = tab.file_only;
                                v.load_profile(&p, w, cx);
                                v.form.file_only = file_only;
                                v.form.via = connect::JumpRoute::saved(via);
                                v.restore_server(server, &p);
                            } else {
                                v.start(Target::Local, w, cx);
                            }
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(tr::show_beside())
                        .disabled(!can_pair)
                        .on_click(move |_, w, cx| {
                            let _ = beside.update(cx, |v, cx| v.pair_with(id, w, cx));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(tr::close_tab()).on_click(move |_, w, cx| {
                        let _ = close.update(cx, |v, cx| v.close(id, w, cx));
                    }),
                )
            })
    }
}

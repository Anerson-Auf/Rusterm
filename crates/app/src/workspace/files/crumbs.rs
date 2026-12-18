use super::*;
use std::path::Path;

#[cfg(test)]
mod tests;

fn parent(side: Side, path: &str) -> Option<&str> {
    match side {
        Side::Local => Path::new(path).parent()?.to_str(),
        Side::Remote => {
            let path = path.trim_end_matches('/');
            let end = path.rfind('/')?;
            Some(&path[..end.max(1)])
        }
    }
}

pub(super) fn leaf(side: Side, path: &str) -> &str {
    match side {
        Side::Local => Path::new(path).file_name().and_then(|n| n.to_str()),
        Side::Remote => path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty()),
    }
    .unwrap_or(path)
}

fn ancestors(side: Side, path: &str) -> impl Iterator<Item = &str> {
    let first = location::validate_path(side, path)
        .is_ok()
        .then(|| parent(side, path))
        .flatten();
    std::iter::successors(first, move |p| parent(side, p))
}

pub(super) struct Trail {
    path: SharedString,
    ends: Vec<usize>,
}

impl Trail {
    pub fn new(side: Side, path: SharedString) -> Self {
        let ends = ancestors(side, &path).map(str::len).collect();
        Self { path, ends }
    }
}

impl Workspace {
    fn open_ancestor(&mut self, side: Side, target: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current_mut().filter(|tab| !tab.files.busy()) else {
            return;
        };
        let id = tab.session.id;
        match side {
            Side::Remote => tab.request(target.into(), FileAction::List),
            Side::Local => self.read_local(id, Some(target.into()), Navigation::Open, cx),
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn breadcrumbs(
        side: Side,
        path: &str,
        width: f32,
        busy: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let count = if width >= 520. {
            3
        } else if width >= 408. {
            2
        } else {
            1
        };
        let parts = ancestors(side, path).take(count).collect::<Vec<_>>();
        let key = if side == Side::Local {
            "local-crumb"
        } else {
            "remote-crumb"
        };
        parts
            .into_iter()
            .rev()
            .map(|target| {
                let name = leaf(side, target).to_owned();
                let target = SharedString::from(target.to_owned());
                row()
                    .id((key, target.len()))
                    .gap_0()
                    .min_w_0()
                    .max_w(px(95.))
                    .role(Role::Button)
                    .aria_label(target.clone())
                    .text_color(rgb(colors(cx).muted))
                    .py_1()
                    .child(div().min_w_0().truncate().child(name))
                    .child(Icon::new(IconName::ChevronRight).xsmall())
                    .when(!busy, |el| {
                        el.focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(colors(cx).palette.accent)))
                            .focus_visible(|s| s.underline())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.open_ancestor(side, &target, w, cx)
                            }))
                    })
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn ancestor_list(
        &self,
        side: Side,
        trail: &Arc<Trail>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let trail = trail.clone();
        let view = cx.entity();
        let key = if side == Side::Local {
            "local-ancestor"
        } else {
            "remote-ancestor"
        };
        let count = trail.ends.len();
        uniform_list("folder-ancestors", count, move |range, _, cx| {
            view.update(cx, |_, cx| {
                range
                    .map(|index| {
                        let end = trail.ends[index];
                        let target = SharedString::from(trail.path[..end].to_owned());
                        row()
                            .id((key, end))
                            .h(px(26.))
                            .w_full()
                            .px_1()
                            .role(Role::Button)
                            .aria_label(target.clone())
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors(cx).hover)))
                            .focus_visible(|s| s.bg(rgb(colors(cx).selection)))
                            .rounded_md()
                            .child(
                                Icon::new(IconName::Folder)
                                    .small()
                                    .text_color(rgb(colors(cx).palette.accent)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_ellipsis_start()
                                    .child(target.clone()),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.open_ancestor(side, &target, w, cx)
                            }))
                            .test_support()
                    })
                    .collect()
            })
        })
        .h(px(count.min(4) as f32 * 26.))
        .flex_shrink_0()
        .w_full()
    }
}

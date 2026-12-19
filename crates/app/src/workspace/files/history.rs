use super::Entry;
use gpui_kit::{UniformListScrollHandle, point, px};
use std::collections::VecDeque;

const LIMIT: usize = 64;
pub(super) const ROW_HEIGHT: f32 = 32.;

#[derive(Clone, Copy, Default)]
pub(super) enum Navigation {
    #[default]
    Open,
    Back,
    Forward,
}

struct Anchor {
    first: Entry,
    clipped: f32,
}

impl Anchor {
    fn capture(entries: &[Entry], offset: f32) -> Option<Self> {
        if offset <= 0. {
            return None;
        }
        let index = (offset / ROW_HEIGHT) as usize;
        Some(Self {
            first: entries.get(index)?.clone(),
            clipped: offset % ROW_HEIGHT,
        })
    }

    fn offset(&self, entries: &[Entry]) -> f32 {
        // If the item disappeared, keep the next name at the same position.
        let index = entries
            .binary_search_by(|entry| entry.by_name(&self.first))
            .unwrap_or_else(|next| next);
        index.min(entries.len().saturating_sub(1)) as f32 * ROW_HEIGHT + self.clipped
    }
}

struct Visit<T> {
    path: T,
    anchor: Option<Anchor>,
}

#[derive(Default)]
pub(super) struct History<T> {
    back: VecDeque<Visit<T>>,
    forward: Vec<Visit<T>>,
    pub scroll: UniformListScrollHandle,
}

impl<T: Eq + Clone> History<T> {
    fn visit(&self, direction: Navigation) -> Option<&Visit<T>> {
        match direction {
            Navigation::Back => self.back.back(),
            Navigation::Forward => self.forward.last(),
            Navigation::Open => None,
        }
    }

    pub fn target(&self, direction: Navigation) -> Option<&T> {
        self.visit(direction).map(|visit| &visit.path)
    }

    pub fn preview_scroll(
        &self,
        path: &T,
        direction: Navigation,
        entries: &[Entry],
    ) -> UniformListScrollHandle {
        let visit = self.visit(direction);
        let scroll = UniformListScrollHandle::default();
        if let Some(anchor) = visit
            .filter(|v| &v.path == path)
            .and_then(|v| v.anchor.as_ref())
        {
            scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(-anchor.offset(entries))));
        }
        scroll
    }

    pub fn adopt_preview(&self, scroll: &UniformListScrollHandle, old: &[Entry], new: &[Entry]) {
        let offset = -f32::from(scroll.0.borrow().base_handle.offset().y);
        let top = Anchor::capture(old, offset)
            .filter(|_| !new.is_empty())
            .map_or(0., |anchor| anchor.offset(new));
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-top)));
    }

    // Only the successful listing knows which directory the server actually opened.
    pub fn arrived(
        &mut self,
        from: &T,
        to: &T,
        direction: Navigation,
        old: &[Entry],
        new: &[Entry],
    ) {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let anchor = Anchor::capture(old, -f32::from(handle.offset().y));
        let restore = if from == to {
            anchor
        } else {
            let previous = Visit {
                path: from.clone(),
                anchor,
            };
            let target = match direction {
                Navigation::Back => {
                    self.forward.push(previous);
                    self.back.pop_back()
                }
                Navigation::Open | Navigation::Forward => {
                    if self.back.len() == LIMIT {
                        self.back.pop_front();
                    }
                    self.back.push_back(previous);
                    if matches!(direction, Navigation::Forward) {
                        self.forward.pop()
                    } else {
                        self.forward.clear();
                        None
                    }
                }
            };
            target
                .filter(|visit| &visit.path == to)
                .and_then(|visit| visit.anchor)
        };
        let offset = restore
            .filter(|_| !new.is_empty())
            .map_or(0., |anchor| anchor.offset(new));
        handle.set_offset(point(px(0.), px(-offset)));
    }
}

#[cfg(test)]
mod tests {
    use super::{History, LIMIT, Navigation::*};

    #[test]
    fn back_is_not_parent_and_refresh_keeps_the_forward_path() {
        let mut history = History::default();
        history.arrived(&"/srv/logs", &"/home/user", Open, &[], &[]);
        assert_eq!(history.target(Back), Some(&"/srv/logs"));
        history.arrived(&"/home/user", &"/srv/logs", Back, &[], &[]);
        history.arrived(&"/srv/logs", &"/srv/logs", Open, &[], &[]);
        assert_eq!(history.target(Forward), Some(&"/home/user"));
        history.arrived(&"/srv/logs", &"/home/user", Forward, &[], &[]);
        history.arrived(&"/home/user", &"/srv/logs", Back, &[], &[]);
        history.arrived(&"/srv/logs", &"/tmp", Open, &[], &[]);
        assert!(history.target(Forward).is_none());
        assert_eq!(history.target(Back), Some(&"/srv/logs"));
    }

    #[test]
    fn deleted_anchor_and_forward_use_the_new_listing() {
        use super::{Entry, ROW_HEIGHT};
        use gpui_kit::{point, px};
        use std::path::PathBuf;

        let entries = |names: &[&str]| {
            names
                .iter()
                .map(|name| Entry {
                    hidden: false,
                    stamp: None,
                    name: name.to_string(),
                    directory: false,
                    size: 0,
                })
                .collect::<Vec<_>>()
        };
        let mut history = History::default();
        let scroll = history.scroll.0.borrow().base_handle.clone();
        let a = PathBuf::from("build");
        let b = PathBuf::from("logs");
        let first = entries(&["b", "c", "d", "e"]);
        let second = entries(&["a", "c", "f"]);
        scroll.set_offset(point(px(0.), px(-ROW_HEIGHT - 9.)));
        history.arrived(&a, &b, Open, &first, &second);
        assert_eq!(scroll.offset().y, px(0.));
        scroll.set_offset(point(px(0.), px(-ROW_HEIGHT)));
        let changed = entries(&["a", "b", "d", "e"]);
        history.arrived(&b, &a, Back, &second, &changed);
        assert_eq!(scroll.offset().y, px(-2. * ROW_HEIGHT - 9.));
        history.arrived(&a, &a, Open, &changed, &[]);
        assert_eq!(scroll.offset().y, px(0.));
        history.arrived(&a, &b, Forward, &[], &entries(&["a", "b", "c", "f"]));
        assert_eq!(scroll.offset().y, px(-2. * ROW_HEIGHT));
    }

    #[test]
    fn older_visits_are_evicted() {
        let mut history = History::default();
        for i in 0..LIMIT + 5 {
            history.arrived(&i, &(i + 1), Open, &[], &[]);
        }
        assert_eq!(history.back.len(), LIMIT);
        assert_eq!(history.back.front().map(|visit| &visit.path), Some(&5));
    }
}

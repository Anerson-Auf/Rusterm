#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Right,
    Below,
}

pub(super) enum Tree {
    Pane(usize),
    Split {
        key: usize,
        direction: Direction,
        ratio: f32,
        first: Box<Tree>,
        second: Box<Tree>,
    },
}

impl Tree {
    pub fn contains(&self, id: usize) -> bool {
        match self {
            Self::Pane(tab) => *tab == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    fn first_tab(&self) -> usize {
        match self {
            Self::Pane(id) => *id,
            Self::Split { first, .. } => first.first_tab(),
        }
    }

    fn split(&mut self, source: usize, target: usize, direction: Direction, key: usize) -> bool {
        match self {
            Self::Pane(id) if *id == source => {
                *self = Self::Split {
                    key,
                    direction,
                    ratio: 0.5,
                    first: Box::new(Self::Pane(source)),
                    second: Box::new(Self::Pane(target)),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { first, second, .. } => {
                first.split(source, target, direction, key)
                    || second.split(source, target, direction, key)
            }
        }
    }

    fn remove(&mut self, id: usize) -> Option<usize> {
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        let other = if matches!(**first,Self::Pane(i) if i == id) {
            second
        } else if matches!(**second,Self::Pane(i) if i == id) {
            first
        } else {
            return first.remove(id).or_else(|| second.remove(id));
        };
        let sibling = other.first_tab();
        *self = std::mem::replace(&mut **other, Self::Pane(id));
        Some(sibling)
    }

    fn resize(&mut self, target: usize, fraction: f32) -> bool {
        match self {
            Self::Pane(_) => false,
            Self::Split { key, ratio, .. } if *key == target => {
                *ratio = fraction;
                true
            }
            Self::Split { first, second, .. } => {
                first.resize(target, fraction) || second.resize(target, fraction)
            }
        }
    }
}

#[derive(Default)]
pub(in crate::workspace) struct Groups {
    roots: Vec<Tree>,
    next: usize,
    pub(super) pending: Option<(usize, Direction)>,
    pub(super) zoomed: Option<usize>,
}

impl Groups {
    pub(super) fn group(&self, id: usize) -> Option<&Tree> {
        self.roots.iter().find(|tree| tree.contains(id))
    }

    pub(super) fn join(&mut self, source: usize, target: usize, direction: Direction) -> bool {
        if source == target || self.group(target).is_some() {
            return false;
        }
        self.zoomed = None;
        let key = self.next;
        self.next += 1;
        if !self
            .roots
            .iter_mut()
            .any(|t| t.split(source, target, direction, key))
        {
            let mut root = Tree::Pane(source);
            root.split(source, target, direction, key);
            self.roots.push(root);
        }
        true
    }

    pub(in crate::workspace) fn detach(&mut self, id: usize) -> Option<usize> {
        self.pending = None;
        let index = self.roots.iter().position(|t| t.contains(id))?;
        let sibling = self.roots[index].remove(id);
        if matches!(self.roots[index], Tree::Pane(_)) {
            self.roots.swap_remove(index);
        }
        self.zoomed = None;
        sibling
    }

    pub(super) fn resize(&mut self, key: usize, ratio: f32) {
        if ratio.is_finite() {
            self.roots
                .iter_mut()
                .any(|t| t.resize(key, ratio.clamp(0.1, 0.9)));
        }
    }
}

impl Groups {
    pub(in crate::workspace) fn snapshot(
        &self,
        tabs: &[super::Tab],
    ) -> Option<Vec<rusterm_session::layout::Pane>> {
        use rusterm_session::layout::Pane;
        fn encode(tree: &Tree, tabs: &[super::Tab]) -> Option<Pane> {
            Some(match tree {
                Tree::Pane(id) => Pane::Tab(tabs.iter().position(|tab| tab.id == *id)?),
                Tree::Split {
                    direction,
                    ratio,
                    first,
                    second,
                    ..
                } => Pane::Split {
                    below: *direction == Direction::Below,
                    ratio: *ratio,
                    first: Box::new(encode(first, tabs)?),
                    second: Box::new(encode(second, tabs)?),
                },
            })
        }
        self.roots.iter().map(|tree| encode(tree, tabs)).collect()
    }

    pub(in crate::workspace) fn restore(groups: Vec<rusterm_session::layout::Pane>) -> Self {
        use rusterm_session::layout::Pane;
        fn decode(pane: Pane, next: &mut usize) -> Tree {
            match pane {
                Pane::Tab(id) => Tree::Pane(id),
                Pane::Split {
                    below,
                    ratio,
                    first,
                    second,
                } => {
                    let key = *next;
                    *next += 1;
                    Tree::Split {
                        key,
                        ratio,
                        direction: if below {
                            Direction::Below
                        } else {
                            Direction::Right
                        },
                        first: Box::new(decode(*first, next)),
                        second: Box::new(decode(*second, next)),
                    }
                }
            }
        }
        let mut next = 0;
        let roots = groups
            .into_iter()
            .map(|group| decode(group, &mut next))
            .collect();
        Self {
            roots,
            next,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closing_a_leaf_collapses_its_parent_without_reassigning_siblings() {
        let mut panes = Groups::default();
        assert!(panes.join(0, 1, Direction::Right));
        assert!(panes.join(1, 2, Direction::Below));
        assert!(panes.join(3, 4, Direction::Below));
        assert!(!panes.join(2, 4, Direction::Below));
        assert!(!panes.join(2, 2, Direction::Below));
        assert_eq!(panes.detach(1), Some(2));
        assert!(panes.group(2).unwrap().contains(0));
        assert!(!panes.group(2).unwrap().contains(1));
        assert_eq!(panes.detach(0), Some(2));
        assert!(panes.group(2).is_none());
        assert!(panes.group(3).unwrap().contains(4));
        assert_eq!(panes.detach(1), None);
    }
}

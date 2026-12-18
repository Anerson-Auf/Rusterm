use std::collections::VecDeque;

const LIMIT: usize = 64;

#[derive(Clone, Copy, Default)]
pub(super) enum Navigation {
    #[default]
    Open,
    Back,
    Forward,
}

#[derive(Default)]
pub(super) struct History<T> {
    back: VecDeque<T>,
    forward: Vec<T>,
}

impl<T: Eq + Clone> History<T> {
    pub fn target(&self, direction: Navigation) -> Option<&T> {
        match direction {
            Navigation::Back => self.back.back(),
            Navigation::Forward => self.forward.last(),
            Navigation::Open => None,
        }
    }

    // Only the successful listing knows which directory the server actually opened.
    pub fn arrived(&mut self, from: &T, to: &T, direction: Navigation) {
        if from == to {
            return;
        }
        match direction {
            Navigation::Back => {
                self.back.pop_back();
                self.forward.push(from.clone());
                return;
            }
            Navigation::Forward => {
                self.forward.pop();
            }
            Navigation::Open => self.forward.clear(),
        }
        if self.back.len() == LIMIT {
            self.back.pop_front();
        }
        self.back.push_back(from.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::{History, LIMIT, Navigation::*};

    #[test]
    fn back_is_not_parent_and_refresh_keeps_the_forward_path() {
        let mut history = History::default();
        history.arrived(&"/srv/logs", &"/home/user", Open);
        assert_eq!(history.target(Back), Some(&"/srv/logs"));
        history.arrived(&"/home/user", &"/srv/logs", Back);
        history.arrived(&"/srv/logs", &"/srv/logs", Open);
        assert_eq!(history.target(Forward), Some(&"/home/user"));
        history.arrived(&"/srv/logs", &"/home/user", Forward);
        history.arrived(&"/home/user", &"/srv/logs", Back);
        history.arrived(&"/srv/logs", &"/tmp", Open);
        assert!(history.target(Forward).is_none());
        assert_eq!(history.target(Back), Some(&"/srv/logs"));
    }

    #[test]
    fn older_visits_are_evicted() {
        let mut history = History::default();
        for i in 0..LIMIT + 5 {
            history.arrived(&i, &(i + 1), Open);
        }
        assert_eq!(history.back.len(), LIMIT);
        assert_eq!(history.back.front(), Some(&5));
    }
}

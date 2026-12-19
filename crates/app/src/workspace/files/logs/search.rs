use super::*;

const BATCH: usize = 64;

#[derive(Default)]
pub(super) struct Search {
    query: String,
    carry: String,
    skip: usize,
    next: u64,
    remaining: usize,
    pub(super) line: Option<usize>,
    pub(super) split: bool,
    pub(super) done: bool,
}

impl Search {
    fn scan(&mut self, text: &str) -> Option<usize> {
        let start = self.skip;
        let mut joined = std::mem::take(&mut self.carry);
        let prefix = joined.len();
        joined.push_str(&text[start..]);
        if let Some(at) = joined.find(&self.query) {
            self.split = at < prefix;
            self.skip = start + at + self.query.len() - prefix;
            return Some(start + at.saturating_sub(prefix));
        }
        let mut cut = joined
            .len()
            .saturating_sub(self.query.len().saturating_sub(1));
        while !joined.is_char_boundary(cut) {
            cut += 1;
        }
        self.carry.push_str(&joined[cut..]);
        self.skip = 0;
        None
    }

    pub(super) fn check(&mut self, page: &Page) -> Option<Position> {
        self.line = None;
        self.split = false;
        if let Some(offset) = self.scan(&page.text) {
            self.line = Some(
                page.text.as_bytes()[..offset]
                    .iter()
                    .filter(|&&c| c == b'\n')
                    .count(),
            );
            return None;
        }
        self.done = page.end >= page.size;
        self.next = page.end;
        self.remaining = self.remaining.saturating_sub(1);
        (!self.done && self.remaining > 0).then_some(Position::After(page.end))
    }
}

impl Workspace {
    pub(super) fn log_find_bar(&mut self, show: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.log_viewer else {
            return;
        };
        if show {
            if panel.follow.take().is_some() {
                panel.loading = None
            }
            let input = panel
                .find
                .get_or_insert_with(|| field(w, cx, tr::find_hint()));
            input.update(cx, |f, cx| {
                f.focus(w, cx);
                f.select_all(w, cx);
            });
        } else {
            if panel.search.take().is_some() {
                panel.loading = None
            }
            panel.find = None;
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn next_log_match(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.log_viewer.as_mut().filter(|p| p.loading.is_none()) else {
            return;
        };
        let Some(input) = &panel.find else { return };
        let query = input.read(cx).value().to_string();
        if query.is_empty() || query.chars().count() > 1024 {
            panel.error = (!query.is_empty()).then(|| tr::find_limit().to_owned());
            panel.search = None;
            cx.notify();
            return;
        }
        panel.rotated = false;
        panel.error = None;
        panel.follow = None;
        let search = panel.search.get_or_insert_with(Search::default);
        if search.query != query || search.done {
            *search = Search {
                query,
                ..Default::default()
            };
        }
        search.remaining = BATCH;
        if search.line.is_some()
            && let Some(block) = &panel.block
        {
            if search.check(&block.page).is_none() {
                if let Some(line) = search.line {
                    panel.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
                }
                cx.notify();
                return;
            }
        }
        let position = Position::After(search.next);
        self.read_log(position, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::Search;
    #[test]
    fn matches_across_utf8_blocks_and_continues_after_the_hit() {
        let mut search = Search {
            query: "день".into(),
            ..Default::default()
        };
        assert_eq!(search.scan("строка\nде"), None);
        assert_eq!(search.scan("нь день"), Some(0));
        assert!(search.split);
        assert_eq!(search.scan("нь день"), Some("нь ".len()));
        assert!(!search.split);
        assert_eq!(search.scan("нь день"), None);
        assert_eq!(search.scan("день"), Some(0));
        assert!(search.carry.is_empty());
    }
}

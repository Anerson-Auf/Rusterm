use super::*;
use alacritty_terminal::term::cell::LineLength;
use std::collections::VecDeque;

const MAX_HITS: usize = 16_384;

/// Keep at most one query's positions for the lifetime of the search bar.
#[derive(Default)]
pub struct Search {
    ignore_case: bool,
    epoch: Option<Arc<()>>,
    query: String,
    hits: Vec<(Point, Point)>,
}

impl Search {
    pub fn ignore_case(&self) -> bool {
        self.ignore_case
    }
    pub fn set_ignore_case(&mut self, ignore: bool) {
        if self.ignore_case != ignore {
            self.ignore_case = ignore;
            self.epoch = None;
            self.hits.clear();
        }
    }
}

fn symbols(ch: char, ignore: bool) -> impl Iterator<Item = char> {
    let mut lower = (ignore && !ch.is_ascii()).then(|| ch.to_lowercase());
    let first = if let Some(chars) = &mut lower {
        chars.next().unwrap_or(ch)
    } else if ignore {
        ch.to_ascii_lowercase()
    } else {
        ch
    };
    std::iter::once(first).chain(lower.into_iter().flatten())
}

struct Pattern {
    chars: Vec<char>,
    prefix: Vec<usize>,
    matched: usize,
    cells: VecDeque<Point>,
}

impl Pattern {
    fn new(query: &str, ignore: bool) -> Self {
        let chars: Vec<_> = query.chars().flat_map(|ch| symbols(ch, ignore)).collect();
        let mut prefix = vec![0; chars.len()];
        // Prefix lengths let a failed partial match resume without rescanning the grid.
        for i in 1..chars.len() {
            let mut j = prefix[i - 1];
            while j > 0 && chars[i] != chars[j] {
                j = prefix[j - 1];
            }
            prefix[i] = j + usize::from(chars[i] == chars[j]);
        }
        Self {
            cells: VecDeque::with_capacity(chars.len()),
            chars,
            prefix,
            matched: 0,
        }
    }

    fn push(&mut self, ch: char, point: Point) -> Option<Point> {
        if self.matched == 0 && ch != self.chars[0] {
            return None;
        }
        if self.cells.len() == self.chars.len() {
            self.cells.pop_front();
        }
        self.cells.push_back(point);
        while self.matched > 0 && self.chars[self.matched] != ch {
            self.matched = self.prefix[self.matched - 1];
        }
        self.matched += usize::from(self.chars[self.matched] == ch);
        if self.matched == self.chars.len() {
            self.matched = 0;
            self.cells.front().copied()
        } else {
            None
        }
    }
}

impl Screen {
    /// Select a literal match and return its one-based index and the match count.
    /// Search wraps in both directions. An empty query leaves the selection alone.
    pub fn find(&mut self, query: &str, previous: bool) -> (usize, usize) {
        self.find_cached(query, previous, &mut Search::default())
    }

    pub fn find_cached(
        &mut self,
        query: &str,
        previous: bool,
        search: &mut Search,
    ) -> (usize, usize) {
        if query.is_empty() {
            return (0, 0);
        }

        let grid = self.term.grid();
        let selected = self
            .term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.term));
        let top = Line(-(grid.display_offset() as i32));
        let bottom = top + grid.screen_lines() - 1;
        let epoch = self.search_epoch.get_or_insert_with(|| Arc::new(()));
        if search.query == query && search.epoch.as_ref().is_some_and(|e| Arc::ptr_eq(e, epoch)) {
            let hits = &search.hits;
            let index = if previous {
                hits.partition_point(|(_, end)| {
                    selected.map_or(end.line <= bottom, |s| *end < s.start)
                })
                .checked_sub(1)
                .unwrap_or_else(|| hits.len().saturating_sub(1))
            } else {
                let next = hits.partition_point(|(start, _)| {
                    selected.map_or(start.line < top, |s| *start <= s.end)
                });
                if next == hits.len() { 0 } else { next }
            };
            let target = hits.get(index).map(|&(start, end)| (index + 1, start, end));
            return self.select_hit(target, hits.len());
        }
        search.epoch = None;
        search.hits.clear();
        let mut pattern = Pattern::new(query, search.ignore_case);
        let mut count = 0;
        let mut target = None;
        let mut wrap = None;
        for row in self.term.topmost_line().0..=self.term.bottommost_line().0 {
            let line = Line(row);
            let cells = &grid[line];
            for index in 0..cells.line_length().0 {
                let col = Column(index);
                let cell = &cells[col];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                if cell.flags.contains(Flags::HIDDEN) || cell.c.is_control() {
                    pattern.matched = 0;
                    continue;
                }
                let end = Point::new(line, col);
                let marks = cell.zerowidth().into_iter().flatten().copied();
                for ch in std::iter::once(cell.c)
                    .chain(marks)
                    .flat_map(|ch| symbols(ch, search.ignore_case))
                {
                    let Some(start) = pattern.push(ch, end) else {
                        continue;
                    };
                    count += 1;
                    if count <= MAX_HITS {
                        search.hits.push((start, end));
                    }
                    let hit = (count, start, end);
                    if previous {
                        wrap = Some(hit);
                        if selected.map_or(line <= bottom, |s| end < s.start) {
                            target = Some(hit);
                        }
                    } else {
                        wrap.get_or_insert(hit);
                        if selected.map_or(start.line >= top, |s| start > s.end) {
                            target.get_or_insert(hit);
                        }
                    }
                }
            }
            if !cells[self.term.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
            {
                pattern.matched = 0;
            }
        }

        if count <= MAX_HITS && query.len() <= 4096 {
            search.epoch = Some(epoch.clone());
            query.clone_into(&mut search.query);
        }
        self.select_hit(target.or(wrap), count)
    }

    fn select_hit(&mut self, hit: Option<(usize, Point, Point)>, count: usize) -> (usize, usize) {
        self.frame.dirty = true;
        let Some((index, start, end)) = hit else {
            self.term.selection = None;
            return (0, 0);
        };
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        self.term.selection = Some(selection);
        self.term.scroll_to_point(end);
        self.term.scroll_to_point(start);
        (index, count)
    }
}

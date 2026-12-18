use super::*;
use alacritty_terminal::term::cell::LineLength;
use std::collections::VecDeque;

struct Pattern {
    chars: Vec<char>,
    prefix: Vec<usize>,
    matched: usize,
    cells: VecDeque<Point>,
}

impl Pattern {
    fn new(query: &str) -> Self {
        let chars: Vec<_> = query.chars().collect();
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
        if query.is_empty() {
            return (0, 0);
        }

        let mut pattern = Pattern::new(query);
        let grid = self.term.grid();
        let selected = self
            .term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.term));
        let top = Line(-(grid.display_offset() as i32));
        let bottom = top + grid.screen_lines() - 1;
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
                for ch in std::iter::once(cell.c).chain(marks) {
                    let Some(start) = pattern.push(ch, end) else {
                        continue;
                    };
                    count += 1;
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

        self.frame.dirty = true;
        let Some((index, start, end)) = target.or(wrap) else {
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

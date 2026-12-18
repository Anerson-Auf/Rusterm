use super::*;
use alacritty_terminal::{
    selection::SelectionRange,
    term::{RenderableContent, TermDamage},
};

#[derive(Default)]
pub(super) struct Frame {
    pub dirty: bool,
    pub focus: Option<bool>,
    selection: Option<SelectionRange>,
    changed: Vec<usize>,
}

impl Screen {
    /// Visit rows replaced since the previous call, including rows that became blank.
    /// Each screen has a single incremental consumer. Request a full update after
    /// dropping its cached rows or changing the text metrics.
    pub fn update_rows(
        &mut self,
        focused: bool,
        force: bool,
        mut replace: impl FnMut(usize, Vec<Run>),
    ) {
        if !force && !self.frame.dirty && self.frame.focus == Some(focused) {
            return;
        }

        // Alacritty tracks cell and cursor damage. Selection belongs to the view.
        let selection = self.term.renderable_content().selection;
        let mut full = force || self.frame.focus.is_none() || selection != self.frame.selection;
        self.frame.changed.clear();
        match self.term.damage() {
            TermDamage::Full => full = true,
            TermDamage::Partial(lines) if !full => {
                self.frame.changed.extend(lines.map(|line| line.line));
            }
            TermDamage::Partial(_) => {}
        }
        self.term.reset_damage();
        self.frame.selection = selection;
        self.frame.focus = Some(focused);
        self.frame.dirty = false;
        let content = self.term.renderable_content();
        let palette = self.colors();
        let mut redraw = |row| {
            let mut runs = Vec::new();
            self.row_runs(&content, palette, focused, row, &mut runs);
            replace(row, runs);
        };
        if full {
            (0..self.term.screen_lines()).for_each(redraw);
        } else {
            for &row in &self.frame.changed {
                redraw(row);
            }
        }
    }

    pub fn runs(&self, focused: bool) -> Vec<Run> {
        let palette = self.colors();
        let content = self.term.renderable_content();
        let mut runs = Vec::new();
        for row in 0..self.term.screen_lines() {
            self.row_runs(&content, palette, focused, row, &mut runs);
        }
        runs
    }

    fn row_runs(
        &self,
        content: &RenderableContent<'_>,
        palette: TerminalColors,
        focused: bool,
        row: usize,
        runs: &mut Vec<Run>,
    ) {
        let mut merge = false;
        let line = Line(row as i32 - content.display_offset as i32);
        for (col, cell) in self.term.grid()[line].into_iter().enumerate() {
            let point = Point::new(line, Column(col));
            let f = cell.flags;
            if f.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let mut fg = palette::color(cell.fg, content.colors, palette);
            let mut bg = palette::color(cell.bg, content.colors, palette);
            if f.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if f.contains(Flags::DIM) {
                fg = (fg & 0xfefefe) >> 1;
            }
            if content.selection.is_some_and(|s| s.contains(point)) {
                bg = palette.selection;
                fg = palette.foreground;
            }
            let cursor = (content.cursor.point == point).then_some(content.cursor.shape);
            if matches!(cursor, Some(CursorShape::Block | CursorShape::HollowBlock)) {
                bg = if focused {
                    palette.cursor
                } else {
                    palette.foreground
                };
                fg = palette.background;
            }
            let style = Style {
                fg,
                bg,
                bold: f.contains(Flags::BOLD),
                italic: f.contains(Flags::ITALIC),
                underline: f.intersects(Flags::ALL_UNDERLINES),
                strike: f.contains(Flags::STRIKEOUT),
                cursor: cursor
                    .filter(|shape| matches!(shape, CursorShape::Beam | CursorShape::Underline)),
            };
            let ch = if f.contains(Flags::HIDDEN) || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            let width = if f.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let simple = ch.is_ascii() && cell.zerowidth().is_none() && width == 1;
            if simple
                && merge
                && let Some(last) = runs.last_mut()
                && last.row == row
                && last.col + last.width == col
                && last.style == style
            {
                last.text.push(ch);
                last.width += 1;
                continue;
            }
            merge = simple;
            if ch == ' '
                && bg == palette.background
                && !style.underline
                && !style.strike
                && style.cursor.is_none()
            {
                continue;
            }
            let mut text = ch.to_string();
            if !f.contains(Flags::HIDDEN)
                && let Some(chars) = cell.zerowidth()
            {
                text.extend(chars);
            }
            runs.push(Run {
                row,
                col,
                width,
                text,
                style,
            });
        }
    }
}

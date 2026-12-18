mod keys;
mod mouse;
pub use mouse::Mouse;
mod palette;
pub use palette::TerminalColors;

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, TermMode, cell::Flags},
    vte::ansi::{CursorShape, Processor, Rgb},
};
pub use keys::Key;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            cols: 100,
            rows: 30,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.rows.max(1).into()
    }
    fn columns(&self) -> usize {
        self.cols.max(2).into()
    }
}

pub enum Input {
    Data(Vec<u8>),
    Resize(Size),
}

struct Replies {
    colors: TerminalColors,
    size: Size,
    bytes: Vec<u8>,
}
struct Listener(Rc<RefCell<Replies>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut reply = self.0.borrow_mut();
        let size = reply.size;
        let message = match event {
            Event::PtyWrite(text) => text,
            Event::TextAreaSizeRequest(format) => format(WindowSize {
                num_lines: size.rows,
                num_cols: size.cols,
                cell_width: 9,
                cell_height: 19,
            }),
            Event::ColorRequest(index, format) => {
                let [_, r, g, b] = palette::index(index, reply.colors).to_be_bytes();
                format(Rgb { r, g, b })
            }
            _ => return,
        };
        reply.bytes.extend(message.as_bytes());
    }
}

pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    replies: Rc<RefCell<Replies>>,
}

pub const BACKGROUND: u32 = 0x0d0d0d;

#[derive(PartialEq, Eq, Clone, Copy)]
pub struct Style {
    pub fg: u32,
    pub bg: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

pub struct Run {
    pub row: usize,
    pub col: usize,
    pub width: usize,
    pub text: String,
    pub style: Style,
}

impl Default for Screen {
    fn default() -> Self {
        let size = Size::default();
        let replies = Rc::new(RefCell::new(Replies {
            colors: TerminalColors::default(),
            size,
            bytes: Vec::new(),
        }));
        Self {
            term: Term::new(
                Config {
                    scrolling_history: 10000,
                    ..Default::default()
                },
                &size,
                Listener(replies.clone()),
            ),
            parser: Processor::new(),
            replies,
        }
    }
}

impl Screen {
    pub fn colors(&self) -> TerminalColors {
        self.replies.borrow().colors
    }

    pub fn set_colors(&mut self, colors: TerminalColors) {
        self.replies.borrow_mut().colors = colors;
    }

    pub fn size(&self) -> Size {
        self.replies.borrow().size
    }

    pub fn resize(&mut self, size: Size) -> bool {
        if self.size() == size {
            return false;
        }
        self.replies.borrow_mut().size = size;
        self.term.resize(size);
        true
    }

    pub fn new_shell(&mut self) {
        let size = self.size();
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            self.term.swap_alt();
        }
        self.bottom();
        let mut next = Self::default();
        next.set_colors(self.colors());
        next.resize(size);
        std::mem::swap(self.term.grid_mut(), next.term.grid_mut());
        let grid = next.term.grid_mut();
        grid.cursor = Default::default();
        grid.saved_cursor = Default::default();
        grid.clear_viewport();
        next.feed(format!("\x1b[36m── {} ──\x1b[0m", rusterm_i18n::new_session()).as_bytes());
        let grid = next.term.grid_mut();
        grid.clear_viewport();
        grid.cursor = Default::default();
        *self = next;
    }

    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, data);
        std::mem::take(&mut self.replies.borrow_mut().bytes)
    }

    pub fn key(&self, key: Key<'_>) -> Option<Vec<u8>> {
        key.encode(self.term.mode().contains(TermMode::APP_CURSOR))
    }

    pub fn paste(&self, text: &str) -> Vec<u8> {
        let text = text
            .replace("\r\n", "\n")
            .replace(['\x1b', '\0', '\u{9b}'], "");
        if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.replace('\n', "\r").into_bytes()
        }
    }

    pub fn scroll(&mut self, lines: i32) -> Option<Vec<u8>> {
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            let code = if lines > 0 { "A" } else { "B" };
            let prefix = if self.term.mode().contains(TermMode::APP_CURSOR) {
                "O"
            } else {
                "["
            };
            Some(
                format!("\x1b{prefix}{code}")
                    .repeat(lines.unsigned_abs().min(20) as usize)
                    .into_bytes(),
            )
        } else {
            self.term.scroll_display(Scroll::Delta(lines));
            None
        }
    }

    pub fn bottom(&mut self) {
        self.term.selection = None;
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn select(&mut self, col: usize, row: usize, right: bool, start: bool) {
        let row =
            row.min(self.term.screen_lines() - 1) as i32 - self.term.grid().display_offset() as i32;
        let p = Point::new(Line(row), Column(col.min(self.term.columns() - 1)));
        let side = if right { Side::Right } else { Side::Left };
        if start {
            self.term.selection = Some(Selection::new(SelectionType::Simple, p, side));
        } else if let Some(s) = &mut self.term.selection {
            s.update(p, side);
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.term.selection_to_string()
    }

    pub fn runs(&self, focused: bool) -> Vec<Run> {
        let palette = self.colors();
        let content = self.term.renderable_content();
        let mut runs: Vec<Run> = Vec::new();
        let mut merge = false;
        for cell in content.display_iter {
            let f = cell.flags;
            if f.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let col = cell.point.column.0;
            let row = (cell.point.line.0 + content.display_offset as i32) as usize;
            let mut fg = palette::color(cell.fg, content.colors, palette);
            let mut bg = palette::color(cell.bg, content.colors, palette);
            if f.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if f.contains(Flags::DIM) {
                fg = (fg & 0xfefefe) >> 1;
            }
            if content.selection.is_some_and(|s| s.contains(cell.point)) {
                bg = palette.selection;
                fg = palette.foreground;
            }
            if content.cursor.point == cell.point && content.cursor.shape != CursorShape::Hidden {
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
            if ch == ' ' && bg == palette.background && !style.underline && !style.strike {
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
        runs
    }
}

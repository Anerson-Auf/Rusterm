mod find;
pub use find::Search;
mod frame;
mod keys;
mod mouse;
pub use mouse::Mouse;
mod palette;
pub use palette::TerminalColors;

pub use alacritty_terminal::vte::ansi::CursorShape;
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, TermMode, cell::Flags},
    vte::ansi::{Processor, Rgb},
};
pub use keys::Key;
use std::sync::{Arc, Mutex};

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

pub enum SelectionUnit {
    Word,
    Line,
}

pub enum Input {
    Data(Vec<u8>),
    Resize(Size),
}

struct Replies {
    colors: TerminalColors,
    size: Size,
    cell: (u16, u16),
    cursor: CursorShape,
    bytes: Vec<u8>,
}
struct Listener(Arc<Mutex<Replies>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut reply = self.0.lock().unwrap();
        let size = reply.size;
        let message = match event {
            Event::PtyWrite(text) => text,
            Event::TextAreaSizeRequest(format) => format(WindowSize {
                num_lines: size.rows,
                num_cols: size.cols,
                // The formatter multiplies these dimensions in u16.
                cell_width: reply.cell.0.min(u16::MAX / size.cols.max(1)),
                cell_height: reply.cell.1.min(u16::MAX / size.rows.max(1)),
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
    replies: Arc<Mutex<Replies>>,
    frame: frame::Frame,
    search_epoch: Option<Arc<()>>,
}

pub const BACKGROUND: u32 = 0x0d0d0d;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Style {
    pub fg: u32,
    pub bg: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub cursor: Option<CursorShape>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub row: usize,
    pub col: usize,
    pub width: usize,
    pub text: String,
    pub style: Style,
}

fn options(shape: CursorShape) -> Config {
    let mut config = Config {
        scrolling_history: 10000,
        ..Default::default()
    };
    config.default_cursor_style.shape = shape;
    config
}

impl Default for Screen {
    fn default() -> Self {
        let size = Size::default();
        let replies = Arc::new(Mutex::new(Replies {
            colors: TerminalColors::default(),
            size,
            cell: (9, 19),
            cursor: CursorShape::Block,
            bytes: Vec::new(),
        }));
        Self {
            term: Term::new(
                options(CursorShape::Block),
                &size,
                Listener(replies.clone()),
            ),
            parser: Processor::new(),
            frame: frame::Frame::default(),
            search_epoch: None,
            replies,
        }
    }
}

impl Screen {
    pub fn colors(&self) -> TerminalColors {
        self.replies.lock().unwrap().colors
    }

    pub fn set_colors(&mut self, colors: TerminalColors) {
        if self.colors() != colors {
            self.frame.focus = None;
            self.replies.lock().unwrap().colors = colors;
        }
    }

    pub fn set_display(&mut self, cell: (u16, u16), cursor: CursorShape) {
        let mut reply = self.replies.lock().unwrap();
        reply.cell = (cell.0.max(1), cell.1.max(1));
        if reply.cursor != cursor {
            reply.cursor = cursor;
            drop(reply);
            self.term.set_options(options(cursor));
            self.frame.dirty = true;
        }
    }

    pub fn size(&self) -> Size {
        self.replies.lock().unwrap().size
    }

    pub fn resize(&mut self, size: Size) -> bool {
        if self.size() == size {
            return false;
        }
        self.replies.lock().unwrap().size = size;
        self.search_epoch = None;
        self.term.resize(size);
        self.frame.focus = None;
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
        {
            let display = self.replies.lock().unwrap();
            next.set_display(display.cell, display.cursor);
        }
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
        if !data.is_empty() {
            self.frame.dirty = true;
            self.search_epoch = None;
        }
        self.parser.advance(&mut self.term, data);
        std::mem::take(&mut self.replies.lock().unwrap().bytes)
    }

    /// Wake the reader at this deadline even when no further output arrives.
    pub fn update_deadline(&self) -> Option<std::time::Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    /// Show an unfinished synchronized update on timeout or before closing the stream.
    pub fn finish_update(&mut self) -> Vec<u8> {
        if self.update_deadline().is_none() {
            return Vec::new();
        }
        self.search_epoch = None;
        self.parser.stop_sync(&mut self.term);
        self.frame.dirty = true;
        std::mem::take(&mut self.replies.lock().unwrap().bytes)
    }

    pub fn key(&self, key: Key<'_>) -> Option<Vec<u8>> {
        key.encode(self.term.mode().contains(TermMode::APP_CURSOR))
    }

    pub fn alternate_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn paste(&self, text: &str) -> Vec<u8> {
        self.encode_paste(text, self.bracketed_paste())
    }

    pub fn paste_plain(&self, text: &str) -> Vec<u8> {
        self.encode_paste(text, false)
    }

    fn encode_paste(&self, text: &str, bracketed: bool) -> Vec<u8> {
        let text = text
            .replace("\r\n", "\n")
            .replace(['\x1b', '\0', '\u{9b}'], "");
        if bracketed {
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
            self.frame.dirty = true;
            self.term.scroll_display(Scroll::Delta(lines));
            None
        }
    }

    pub fn bottom(&mut self) {
        self.frame.dirty |= self.term.selection.is_some() || self.term.grid().display_offset() != 0;
        self.term.selection = None;
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn select(&mut self, col: usize, row: usize, right: bool, start: bool, need_block: bool) {
        let row =
            row.min(self.term.screen_lines() - 1) as i32 - self.term.grid().display_offset() as i32;
        let p = Point::new(Line(row), Column(col.min(self.term.columns() - 1)));
        self.frame.dirty = true;
        let side = if right { Side::Right } else { Side::Left };
        if start {
            let selection_type = match need_block {
                true => SelectionType::Block,
                _ => SelectionType::Simple,
            };
            self.term.selection = Some(Selection::new(selection_type, p, side));
        } else if let Some(s) = &mut self.term.selection {
            s.update(p, side);
        }
    }

    pub fn expand_selection(&mut self, unit: SelectionUnit) {
        if let Some(selection) = &mut self.term.selection {
            selection.ty = match unit {
                SelectionUnit::Word => SelectionType::Semantic,
                SelectionUnit::Line => SelectionType::Lines,
            };
            self.frame.dirty = true;
        }
    }

    pub fn select_all(&mut self) {
        let start = Point::new(self.term.topmost_line(), Column(0));
        let end = Point::new(self.term.bottommost_line(), self.term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        self.term.selection = Some(selection);
        self.frame.dirty = true;
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    pub fn selected(&self) -> Option<String> {
        self.term.selection_to_string()
    }
}

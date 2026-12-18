use crate::BACKGROUND;
use alacritty_terminal::{term::color::Colors, vte::ansi::Color};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalColors {
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub selection: u32,
}

impl Default for TerminalColors {
    fn default() -> Self {
        Self {
            foreground: 0xe5e5e3,
            background: BACKGROUND,
            cursor: 0xdabc89,
            selection: 0x594b38,
        }
    }
}

const ANSI: [u32; 16] = [
    0x191919, 0xf57886, 0x68d5a5, 0xecc47d, 0x82aaff, 0xc799ed, 0x65cfde, 0xdedede, 0x818181,
    0xff99a5, 0x93f1ba, 0xffdb96, 0xaac6ff, 0xdcbcfa, 0x9cebfa, 0xffffff,
];

pub fn index(n: usize, palette: TerminalColors) -> u32 {
    match n {
        0..=15 => ANSI[n],
        16..=231 => {
            let level = |v: usize| [0, 95, 135, 175, 215, 255][v % 6];
            let i = n - 16;
            level(i / 36) << 16 | level(i / 6) << 8 | level(i)
        }
        232..=255 => (8 + (n as u32 - 232) * 10) * 0x010101,
        257 => palette.background,
        258 => palette.cursor,
        259..=266 => (ANSI[n - 259] & 0xfefefe) >> 1,
        _ => palette.foreground,
    }
}

pub fn color(value: Color, colors: &Colors, palette: TerminalColors) -> u32 {
    let n = match value {
        Color::Spec(rgb) => return u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]),
        Color::Indexed(i) => i as usize,
        Color::Named(name) => name as usize,
    };
    colors[n].map_or_else(
        || index(n, palette),
        |rgb| u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]),
    )
}

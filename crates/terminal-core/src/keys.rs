#[derive(Default)]
pub struct Key<'a> {
    pub name: &'a str,
    pub text: Option<&'a str>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Key<'_> {
    pub(crate) fn encode(self, app_cursor: bool) -> Option<Vec<u8>> {
        let modifier = 1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8;
        let special = |suffix: &str, ss3: bool| {
            if modifier > 1 {
                let (arg, last) = suffix.split_at(suffix.len() - 1);
                let arg = if arg.is_empty() { "1" } else { arg };
                format!("\x1b[{arg};{modifier}{last}").into_bytes()
            } else {
                let prefix = if ss3 { 'O' } else { '[' };
                format!("\x1b{prefix}{suffix}").into_bytes()
            }
        };
        let mut bytes = match self.name {
            "enter" | "return" => vec![13],
            "escape" => vec![27],
            "backspace" => vec![if self.ctrl { 8 } else { 127 }],
            "tab" if self.shift => b"\x1b[Z".to_vec(),
            "tab" => vec![9],
            "space" => vec![if self.ctrl { 0 } else { 32 }],
            "up" => return Some(special("A", app_cursor)),
            "down" => return Some(special("B", app_cursor)),
            "right" => return Some(special("C", app_cursor)),
            "left" => return Some(special("D", app_cursor)),
            "home" => return Some(special("H", app_cursor)),
            "end" => return Some(special("F", app_cursor)),
            "insert" => return Some(special("2~", false)),
            "delete" => return Some(special("3~", false)),
            "pageup" => return Some(special("5~", false)),
            "pagedown" => return Some(special("6~", false)),
            key if key.starts_with('f') && key.len() > 1 => {
                let n = key[1..].parse::<usize>().ok()?.checked_sub(1)?;
                let code = [
                    "P", "Q", "R", "S", "15~", "17~", "18~", "19~", "20~", "21~", "23~", "24~",
                ]
                .get(n)?;
                return Some(special(code, n < 4));
            }
            key if self.ctrl && key.len() == 1 && !self.alt => {
                let c = key.as_bytes()[0].to_ascii_uppercase();
                vec![match c {
                    b'@'..=b'_' => c & 31,
                    b'?' => 127,
                    _ => return None,
                }]
            }
            key => self
                .text
                .or_else(|| (key.chars().count() == 1).then_some(key))?
                .as_bytes()
                .to_vec(),
        };
        if self.alt && !self.ctrl {
            bytes.insert(0, 27);
        }
        Some(bytes)
    }
}

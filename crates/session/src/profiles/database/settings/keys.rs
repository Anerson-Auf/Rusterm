use rusterm_i18n as tr;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Commands,
    New,
    Close,
    Find,
    Pin,
    Zoom,
    Left,
    Right,
    Settings,
    Local,
}

use Binding::*;
pub const ACTIONS: [Binding; 10] = [
    Commands, New, Close, Find, Pin, Zoom, Left, Right, Settings, Local,
];
pub const AVAILABLE: &[&str] = &[
    "b", "d", "f", "g", "h", "j", "k", "l", "m", "n", "o", "p", "r", "s", "t", "u", "w", "y",
    "enter", "pageup", "pagedown", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

impl Binding {
    fn name(self) -> &'static str {
        match self {
            Commands => "commands",
            New => "new",
            Local => "local",
            Close => "close",
            Find => "find",
            Pin => "pin",
            Zoom => "zoom",
            Left => "move-left",
            Right => "move-right",
            Settings => "settings",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Commands => tr::command_palette(),
            New => tr::new_server(),
            Local => tr::local_shell(),
            Close => tr::shortcut_close(),
            Find => tr::open_find(),
            Pin => tr::toggle_pin(),
            Zoom => tr::toggle_zoom(),
            Left => tr::shortcut_left(),
            Right => tr::shortcut_right(),
            Settings => tr::shortcuts(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Keys([&'static str; ACTIONS.len()]);

impl Default for Keys {
    fn default() -> Self {
        Self([
            "p", "t", "w", "f", "d", "enter", "pageup", "pagedown", "k", "l",
        ])
    }
}

impl Keys {
    pub fn label(self, action: Binding) -> String {
        let code = self.0[action as usize];
        let key = match code {
            "pageup" => "Page Up".into(),
            "pagedown" => "Page Down".into(),
            "enter" => "Enter".into(),
            other => other.to_ascii_uppercase(),
        };
        format!("Ctrl+Shift+{key}")
    }

    pub fn lookup(self, code: &str) -> Option<Binding> {
        ACTIONS
            .into_iter()
            .find(|action| self.0[*action as usize] == code)
    }

    pub fn assign(&mut self, action: Binding, key: &str) -> Result<(), String> {
        let code = AVAILABLE
            .iter()
            .copied()
            .find(|code| *code == key)
            .ok_or_else(|| tr::shortcut_invalid().to_owned())?;
        if let Some(other) = self.lookup(code).filter(|other| *other != action) {
            return Err(tr::shortcut_used(other.label()));
        }
        self.0[action as usize] = code;
        Ok(())
    }

    pub fn from_map(map: &BTreeMap<String, String>) -> Option<Self> {
        let legacy = map.len() + 1 == ACTIONS.len() && !map.contains_key(Local.name());
        if !legacy && map.len() != ACTIONS.len() {
            return None;
        }
        let mut keys = Self::default();
        for action in ACTIONS {
            if legacy && action == Local {
                if keys.lookup(keys.0[Local as usize]) != Some(Local) {
                    keys.0[Local as usize] = AVAILABLE
                        .iter()
                        .copied()
                        .find(|key| keys.lookup(key).is_none())?;
                }
                continue;
            }
            let code = map.get(action.name())?.as_str();
            let at = action as usize;
            if keys.0[..at].contains(&code) {
                return None;
            }
            keys.0[at] = AVAILABLE.iter().copied().find(|key| *key == code)?;
        }
        Some(keys)
    }

    pub fn map(&self) -> BTreeMap<String, String> {
        ACTIONS
            .into_iter()
            .map(|action| (action.name().to_owned(), self.0[action as usize].to_owned()))
            .collect()
    }
}

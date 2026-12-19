use super::*;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) enum Binding {
    Commands,
    New,
    Close,
    Find,
    Pin,
    Zoom,
    Left,
    Right,
    Settings,
}

use Binding::*;
pub(super) const ACTIONS: [Binding; 9] =
    [Commands, New, Close, Find, Pin, Zoom, Left, Right, Settings];
const AVAILABLE: &[&str] = &[
    "b", "d", "f", "g", "h", "j", "k", "l", "m", "n", "o", "p", "r", "s", "t", "u", "w", "y",
    "enter", "pageup", "pagedown", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

impl Binding {
    fn name(self) -> &'static str {
        match self {
            Commands => "commands",
            New => "new",
            Close => "close",
            Find => "find",
            Pin => "pin",
            Zoom => "zoom",
            Left => "move-left",
            Right => "move-right",
            Settings => "settings",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Commands => tr::command_palette(),
            New => tr::new_server(),
            Close => tr::shortcut_close(),
            Find => tr::open_find(),
            Pin => tr::toggle_pin(),
            Zoom => tr::toggle_zoom(),
            Left => tr::shortcut_left(),
            Right => tr::shortcut_right(),
            Settings => tr::shortcuts(),
        }
    }

    pub(in crate::workspace) fn hint(self, cx: &App) -> String {
        current(cx).label(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Keys([&'static str; ACTIONS.len()]);

impl Default for Keys {
    fn default() -> Self {
        Self(["p", "t", "w", "f", "d", "enter", "pageup", "pagedown", "k"])
    }
}

fn chord(key: &Keystroke) -> Option<&'static str> {
    let m = key.modifiers;
    if !m.control || !m.shift || m.alt || m.platform {
        return None;
    }
    AVAILABLE
        .iter()
        .copied()
        .find(|code| *code == key.key.as_str())
}

impl Keys {
    pub(super) fn label(self, action: Binding) -> String {
        let code = self.0[action as usize];
        let key = match code {
            "pageup" => "Page Up".into(),
            "pagedown" => "Page Down".into(),
            "enter" => "Enter".into(),
            other => other.to_ascii_uppercase(),
        };
        format!("Ctrl+Shift+{key}")
    }

    fn lookup(self, code: &str) -> Option<Binding> {
        ACTIONS
            .into_iter()
            .find(|action| self.0[*action as usize] == code)
    }

    pub(super) fn assign(&mut self, action: Binding, key: &Keystroke) -> Result<(), String> {
        let code = chord(key).ok_or_else(|| tr::shortcut_invalid().to_owned())?;
        if let Some(other) = self.lookup(code).filter(|other| *other != action) {
            return Err(tr::shortcut_used(other.label()));
        }
        self.0[action as usize] = code;
        Ok(())
    }

    fn read(path: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(2049)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 2048 {
            return None;
        }
        let map: BTreeMap<&str, &str> = serde_json::from_slice(&bytes).ok()?;
        if map.len() != ACTIONS.len() {
            return None;
        }
        let mut keys = Self::default();
        for action in ACTIONS {
            let code = *map.get(action.name())?;
            let at = action as usize;
            if keys.0[..at].contains(&code) {
                return None;
            }
            keys.0[at] = AVAILABLE.iter().copied().find(|key| *key == code)?;
        }
        Some(keys)
    }

    pub(super) fn save(self, path: &Path) -> anyhow::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!(tr::config_missing()))?;
        std::fs::create_dir_all(parent)?;
        let map: BTreeMap<_, _> = ACTIONS
            .into_iter()
            .map(|action| (action.name(), self.0[action as usize]))
            .collect();
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(&serde_json::to_vec_pretty(&map)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }
}

pub(super) struct Preferences {
    pub path: Option<PathBuf>,
    pub keys: Keys,
    pub saving: bool,
}
impl Global for Preferences {}

impl Preferences {
    pub(super) fn load(path: Option<PathBuf>) -> Self {
        let keys = path.as_deref().and_then(Keys::read).unwrap_or_default();
        Self {
            path,
            keys,
            saving: false,
        }
    }
}

pub(super) fn current(cx: &App) -> Keys {
    cx.try_global::<Preferences>()
        .map(|prefs| prefs.keys)
        .unwrap_or_default()
}

pub(in crate::workspace) fn binding(key: &Keystroke, cx: &App) -> Option<Binding> {
    let m = key.modifiers;
    if m.control && !m.shift && !m.alt && !m.platform && key.key == "k" {
        return Some(Binding::Commands);
    }
    let code = chord(key)?;
    current(cx).lookup(code)
}

#[cfg(test)]
mod tests {
    use super::Keys;
    #[test]
    fn only_a_complete_unique_set_of_known_chords_can_load() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("prefs/shortcuts.json");
        let mut keys = Keys::default();
        keys.0.swap(0, 6);
        keys.save(&path)?;
        assert_eq!(Keys::read(&path), Some(keys));
        let valid = std::fs::read_to_string(&path)?;
        for invalid in [
            valid.replace("\"pageup\"", "\"v\""),
            valid.replace("\"pageup\"", "\"p\""),
            valid.replace("commands", "other"),
            format!("{valid}{}", " ".repeat(2048)),
            String::from("{}"),
        ] {
            std::fs::write(&path, invalid)?;
            assert_eq!(Keys::read(&path), None);
        }
        Ok(())
    }
}

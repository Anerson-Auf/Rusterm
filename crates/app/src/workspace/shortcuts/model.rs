use super::*;
pub(in crate::workspace) use rusterm_session::settings::Binding;
use rusterm_session::settings::Keys;
use std::io::Read;
use std::path::Path;

pub(in crate::workspace) trait Hint {
    fn hint(self, cx: &App) -> String;
}

impl Hint for Binding {
    fn hint(self, cx: &App) -> String {
        current(cx).label(self)
    }
}

pub(super) fn chord(key: &Keystroke) -> Option<&str> {
    let m = key.modifiers;
    (m.control && m.shift && !m.alt && !m.platform).then_some(key.key.as_str())
}

pub(in crate::workspace) fn legacy(path: &Path) -> Option<Keys> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(2049)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 2048 {
        return None;
    }
    Keys::from_map(&serde_json::from_slice(&bytes).ok()?)
}

pub(in crate::workspace) fn current(cx: &App) -> Keys {
    cx.try_global::<settings::Active>()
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
    use super::{Binding, Keys, legacy};
    #[test]
    fn only_a_complete_unique_set_of_known_chords_can_load() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("shortcuts.json");
        let mut keys = Keys::default();
        keys.assign(Binding::Commands, "g").unwrap();
        let valid = serde_json::to_string(&keys.map())?;
        std::fs::write(&path, &valid)?;
        assert_eq!(legacy(&path), Some(keys));
        for invalid in [
            valid.replace("\"pageup\"", "\"v\""),
            valid.replace("\"pageup\"", "\"g\""),
            valid.replace("commands", "other"),
            format!("{valid}{}", " ".repeat(2048)),
            String::from("{}"),
        ] {
            std::fs::write(&path, invalid)?;
            assert_eq!(legacy(&path), None);
        }
        Ok(())
    }
}

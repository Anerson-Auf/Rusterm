use super::ProfileWriter;
use crate::appearance::{Appearance, Palette, Typography};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension};
use rusterm_i18n::{self as tr, Preference};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

mod keys;
pub use keys::{ACTIONS, Binding, Keys};

const LIMIT: usize = 16384;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settings {
    pub language: Preference,
    pub appearance: Appearance,
    pub shortcuts: Keys,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    format: u8,
    language: String,
    colors: Palette,
    typography: Typography,
    #[serde(deserialize_with = "unique_shortcuts")]
    shortcuts: BTreeMap<String, String>,
}

fn unique_shortcuts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, String>, D::Error> {
    struct Map;
    impl<'de> serde::de::Visitor<'de> for Map {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("one shortcut per action")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut input: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut keys = BTreeMap::new();
            while let Some((action, key)) = input.next_entry::<String, String>()? {
                if keys.insert(action, key).is_some() {
                    return Err(serde::de::Error::custom("duplicate shortcut"));
                }
            }
            Ok(keys)
        }
    }
    deserializer.deserialize_map(Map)
}

impl Settings {
    fn validate(&self) -> Result<()> {
        self.appearance.validate()?;
        let bidi = self.appearance.typography.family.chars().any(|c| {
            matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        });
        ensure!(!bidi, tr::invalid_font());
        Ok(())
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let data = File {
            format: 1,
            language: self.language.code().to_owned(),
            colors: self.appearance.palette,
            typography: self.appearance.typography.clone(),
            shortcuts: self.shortcuts.map(),
        };
        let bytes = serde_json::to_vec_pretty(&data)?;
        ensure!(bytes.len() <= LIMIT, tr::bad_settings());
        Ok(bytes)
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= LIMIT, tr::bad_settings());
        let data: File =
            serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!(tr::bad_settings()))?;
        let language = Preference::parse(&data.language);
        ensure!(
            data.format == 1 && language.code() == data.language,
            tr::bad_settings()
        );
        // Appearance files allow partial legacy values. Portable files must be complete.
        ensure!(
            serde_json::to_value(&data)? == serde_json::from_slice::<serde_json::Value>(bytes)?,
            tr::bad_settings()
        );
        let settings = Self {
            language,
            appearance: Appearance {
                palette: data.colors,
                typography: data.typography,
            },
            shortcuts: Keys::from_map(&data.shortcuts).context(tr::bad_settings())?,
        };
        settings.validate()?;
        Ok(settings)
    }

    pub fn import(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), tr::bad_settings());
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        let bytes = self.encode()?;
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().context(tr::config_missing())?)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|error| error.error)?;
        Ok(())
    }
}

pub(super) fn read(db: &Connection) -> Result<Option<Settings>> {
    let payload: Option<Vec<u8>> = db.query_row(
        "SELECT CASE WHEN length(payload)<=?1 THEN payload ELSE X'' END FROM settings WHERE slot=1",
        [LIMIT as i64],
        |row| row.get(0),
    ).optional()?;
    payload.as_deref().map(Settings::decode).transpose()
}

impl ProfileWriter {
    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        write(&self.db, settings)
    }
}

pub(super) fn write(db: &Connection, settings: &Settings) -> Result<()> {
    let payload = settings.encode()?;
    db.execute(
        "INSERT INTO settings(slot,payload) VALUES(1,?1)
             ON CONFLICT(slot) DO UPDATE SET payload=excluded.payload",
        [payload],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;

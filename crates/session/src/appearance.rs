use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cursor {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typography {
    pub family: String,
    pub size: u8,
    pub gap: u8,
    pub cursor: Cursor,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            family: if cfg!(windows) {
                "Consolas"
            } else {
                "monospace"
            }
            .into(),
            size: 16,
            gap: 0,
            cursor: Cursor::Block,
        }
    }
}

impl Typography {
    pub const SIZE: std::ops::RangeInclusive<u8> = 10..=36;
    pub const GAP: std::ops::RangeInclusive<u8> = 0..=12;

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.family.trim().is_empty()
                && self.family.len() <= 256
                && !self.family.chars().any(char::is_control)
                && Self::SIZE.contains(&self.size)
                && Self::GAP.contains(&self.gap),
            tr::invalid_font()
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(flatten)]
    pub palette: Palette,
    #[serde(default)]
    pub typography: Typography,
}

impl From<Palette> for Appearance {
    fn from(palette: Palette) -> Self {
        Self {
            palette,
            typography: Typography::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub background: u32,
    pub panel: u32,
    pub text: u32,
    pub accent: u32,
    pub terminal: u32,
    pub foreground: u32,
}

impl Palette {
    pub const fn from_values(
        [background, panel, text, accent, terminal, foreground]: [u32; 6],
    ) -> Self {
        Self {
            background,
            panel,
            text,
            accent,
            terminal,
            foreground,
        }
    }

    pub fn values(self) -> [u32; 6] {
        [
            self.background,
            self.panel,
            self.text,
            self.accent,
            self.terminal,
            self.foreground,
        ]
    }

    fn validate(self) -> Result<Self> {
        ensure!(
            self.values().iter().all(|n| *n <= 0xffffff),
            tr::invalid_rgb()
        );
        ensure!(
            self.text != self.background
                && self.text != self.panel
                && self.foreground != self.terminal,
            tr::text_on_background()
        );
        ensure!(
            self.accent != self.panel
                && self.accent != self.background
                && self.accent != self.terminal,
            tr::accent_on_background()
        );
        Ok(self)
    }

    pub fn parse(fields: [&str; 6]) -> Result<Self> {
        let mut values = [0; 6];
        for (i, s) in fields.iter().enumerate() {
            let raw = s.trim();
            let raw = raw.strip_prefix('#').unwrap_or(raw);
            ensure!(
                raw.len() == 6 && raw.bytes().all(|b| b.is_ascii_hexdigit()),
                tr::hex_digits(i + 1)
            );
            values[i] = u32::from_str_radix(raw, 16)?;
        }
        Self::from_values(values).validate()
    }
}

impl Appearance {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_local_dir()
            .context(tr::config_missing())?
            .join("Rusterm")
            .join("palette.json"))
    }

    pub fn load() -> Result<Self> {
        Self::read(&Self::path()?)
    }

    fn read(path: &Path) -> Result<Self> {
        const LIMIT: u64 = 4096;
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= LIMIT, tr::palette_too_large());
        let settings: Self = serde_json::from_slice(&data)?;
        settings.validate()?;
        Ok(settings)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        self.palette.validate()?;
        self.typography.validate()
    }

    pub fn save(&self) -> Result<()> {
        self.write(&Self::path()?)
    }

    fn write(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let dir = path.parent().context(tr::config_missing())?;
        std::fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(file.as_file(), &self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_colors_and_typography_share_one_atomic_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("palette.json");
        let palette = Palette::from_values([1, 2, 3, 4, 5, 6]);
        std::fs::write(&path, serde_json::to_vec(&palette)?)?;
        let mut settings = Appearance::read(&path)?;
        assert_eq!(settings.typography, Typography::default());
        settings.typography = Typography {
            family: "Test Mono".into(),
            size: 22,
            gap: 4,
            cursor: Cursor::Beam,
        };
        settings.write(&path)?;
        let saved = settings.clone();
        for (size, gap) in [(0, 0), (37, 0), (18, 13)] {
            settings.typography.size = size;
            settings.typography.gap = gap;
            assert!(settings.write(&path).is_err());
        }
        assert_eq!(Appearance::read(&path)?, saved);
        Ok(())
    }

    #[test]
    fn saves_a_custom_palette_and_rejects_bad_colors_before_replacing_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings/palette.json");
        let fields = [
            "#102030",
            "192030",
            " #FFFFFe ",
            "75bc99",
            "080d12",
            "cfedff",
        ];
        let mut colors = Appearance::from(Palette::parse(fields)?);
        colors.write(&path)?;
        assert_eq!(Appearance::read(&path)?, colors);
        colors.palette.accent = 0xabcdef;
        colors.write(&path)?;
        let saved = colors.clone();
        colors.palette.accent = 0x1000000;
        assert!(colors.write(&path).is_err());
        assert_eq!(Appearance::read(&path)?, saved);
        for bad in [
            "###111", "123", "11223344", "-11223", "00éé", "xyzxyz", "#102030",
        ] {
            let mut input = fields;
            input[3] = bad;
            assert!(Palette::parse(input).is_err());
        }
        std::fs::write(
            &path,
            format!("{}{}", serde_json::to_string(&saved)?, " ".repeat(4096)),
        )?;
        assert!(Appearance::read(&path).is_err());
        Ok(())
    }
}

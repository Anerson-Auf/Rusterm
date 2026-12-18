use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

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
            "Нужен цвет RGB"
        );
        ensure!(
            self.text != self.background
                && self.text != self.panel
                && self.foreground != self.terminal,
            "Текст совпадает с фоном"
        );
        ensure!(
            self.accent != self.panel
                && self.accent != self.background
                && self.accent != self.terminal,
            "Акцент совпадает с фоном"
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
                "Укажи шесть цифр HEX в поле {}",
                i + 1
            );
            values[i] = u32::from_str_radix(raw, 16)?;
        }
        Self::from_values(values).validate()
    }

    fn path() -> Result<PathBuf> {
        Ok(dirs::config_local_dir()
            .context("Нет каталога настроек")?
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
        ensure!(data.len() as u64 <= LIMIT, "Файл палитры слишком большой");
        serde_json::from_slice::<Self>(&data)?.validate()
    }

    pub fn save(self) -> Result<()> {
        self.write(&Self::path()?)
    }

    fn write(self, path: &Path) -> Result<()> {
        self.validate()?;
        let dir = path.parent().context("Нет каталога настроек")?;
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
        let mut colors = Palette::parse(fields)?;
        colors.write(&path)?;
        assert_eq!(Palette::read(&path)?, colors);
        colors.accent = 0xabcdef;
        colors.write(&path)?;
        let saved = colors;
        colors.accent = 0x1000000;
        assert!(colors.write(&path).is_err());
        assert_eq!(Palette::read(&path)?, saved);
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
        assert!(Palette::read(&path).is_err());
        Ok(())
    }
}

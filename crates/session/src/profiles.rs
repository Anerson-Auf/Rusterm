use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct Profile {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key: Option<PathBuf>,
}

impl Profile {
    pub fn endpoint(&self) -> String {
        format!("[{}]:{}", self.host.to_ascii_lowercase(), self.port)
    }

    pub fn label(&self) -> String {
        format!("{}@{}", self.user, self.host)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.port > 0 && !self.host.is_empty() && !self.user.is_empty(),
            "Укажи сервер, порт и пользователя"
        );
        ensure!(
            !self.host.contains(['/', '\\', '@', '[', ']'])
                && !self.host.chars().any(char::is_whitespace)
                && !self.user.chars().any(char::is_control),
            "Проверь адрес и имя пользователя"
        );
        Ok(())
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Profiles {
    pub recent: Vec<Profile>,
    known: BTreeMap<String, String>,
    #[serde(default)]
    accounts: std::collections::BTreeSet<(String, String)>,
}

impl Profiles {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_local_dir()
            .context("Нет каталога настроек")?
            .join("Rusterm")
            .join("profiles.json"))
    }
    pub fn load() -> Result<Self> {
        match std::fs::read(Self::path()?) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self) -> Result<()> {
        let path = Self::path()?;
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(file.as_file(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn fingerprint(&self, profile: &Profile) -> Option<String> {
        self.known.get(&profile.endpoint()).cloned()
    }

    pub fn equipment_pin(&self, profile: &Profile) -> Option<String> {
        if self
            .accounts
            .contains(&(profile.endpoint(), profile.user.clone()))
            || self.recent.contains(profile)
        {
            self.fingerprint(profile)
        } else {
            None
        }
    }

    pub fn trust(&mut self, profile: &Profile, fingerprint: String) -> Result<()> {
        let mut next = self.clone();
        let pin = next
            .known
            .entry(profile.endpoint())
            .or_insert_with(|| fingerprint.clone());
        ensure!(pin == &fingerprint, "Ключ сервера изменился");
        next.save()?;
        *self = next;
        Ok(())
    }

    pub fn remember(&mut self, profile: Profile) -> Result<()> {
        let mut next = self.clone();
        if profile.key.is_none() {
            next.accounts
                .insert((profile.endpoint(), profile.user.clone()));
        }
        next.recent.retain(|p| p != &profile);
        next.recent.insert(0, profile);
        next.recent.truncate(20);
        next.save()?;
        *self = next;
        Ok(())
    }
}

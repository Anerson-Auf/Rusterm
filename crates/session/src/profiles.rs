use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::PathBuf};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum AgentProvider {
    OpenSsh,
    #[cfg(windows)]
    Pageant,
}

impl AgentProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenSsh => "OpenSSH",
            #[cfg(windows)]
            Self::Pageant => "Pageant",
        }
    }

    pub(crate) fn agent(self) -> rusterm_ssh_engine::Agent {
        match self {
            Self::OpenSsh => rusterm_ssh_engine::Agent::OpenSsh,
            #[cfg(windows)]
            Self::Pageant => rusterm_ssh_engine::Agent::Pageant,
        }
    }

    pub async fn keys(self) -> Result<Vec<crate::AgentKey>> {
        let deadline = std::time::Duration::from_secs(5);
        let mut keys = tokio::time::timeout(deadline, self.agent().keys()).await??;
        keys.sort_unstable_by(|a, b| a.fingerprint.cmp(&b.fingerprint));
        keys.dedup_by(|a, b| a.fingerprint == b.fingerprint);
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_password_and_key_entries_round_trip_unchanged() {
        for key in [json!(null), json!("keys/id_ed25519")] {
            let item = json!({"user":"test", "host":"localhost", "port":22, "key":key});
            let profile: Profile = serde_json::from_value(item.clone()).unwrap();
            assert!(profile.validate().is_ok());
            assert_eq!(serde_json::to_value(profile).unwrap(), item);
        }
    }

    #[test]
    fn agent_choice_is_separate_from_server_trust_and_password_login() {
        let fingerprint = format!("SHA256:{}", "A".repeat(43));
        let item = json!({
            "user":"test", "host":"127.0.0.1", "port":22,
            "key":{"agent":"openssh", "fingerprint":fingerprint}
        });
        let saved = json!({"recent":[item], "known":{"[127.0.0.1]:22":"server"}});
        let profiles: Profiles = serde_json::from_value(saved).unwrap();
        let profile = &profiles.recent[0];
        assert_eq!(serde_json::to_value(profile).unwrap(), item);
        assert!(profile.validate().is_ok());
        assert_eq!(profiles.fingerprint(profile).as_deref(), Some("server"));
        let mut password = profile.clone();
        password.key = None;
        assert!(profiles.equipment_pin(&password).is_none());
        let mut invalid = item;
        invalid["key"]["fingerprint"] = json!("invalid");
        assert!(
            serde_json::from_value::<Profile>(invalid.clone())
                .unwrap()
                .validate()
                .is_err()
        );
        invalid["key"]["agent"] = json!("other");
        assert!(serde_json::from_value::<Profile>(invalid).is_err());
    }
}

// Existing profiles store a path as a JSON string or null for password login.
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum LoginKey {
    File(PathBuf),
    Agent {
        agent: AgentProvider,
        fingerprint: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct Profile {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key: Option<LoginKey>,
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
            tr::missing_fields()
        );
        ensure!(
            !self.host.contains(['/', '\\', '@', '[', ']'])
                && !self.host.chars().any(char::is_whitespace)
                && !self.user.chars().any(char::is_control),
            tr::invalid_host()
        );
        if let Some(LoginKey::Agent { fingerprint, .. }) = &self.key {
            ensure!(
                fingerprint
                    .strip_prefix("SHA256:")
                    .is_some_and(|s| s.len() == 43
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))),
                tr::agent_choose()
            );
        }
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
            .context(tr::config_missing())?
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
        ensure!(pin == &fingerprint, tr::host_changed());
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

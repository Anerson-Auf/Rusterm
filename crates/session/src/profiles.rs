use anyhow::{Context, Result, ensure};
use rusterm_i18n as tr;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

mod database;
pub use database::bundle;
pub use database::{bookmarks, layout, settings, snippets};
pub use database::passwords::{ForgetPassword, PasswordSave, SavedLogin};
pub mod server_file;
pub use database::{ProfileWriter, SavedServer, Server, ServerChange, ServerOptions};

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
    Certificate {
        key: PathBuf,
        certificate: PathBuf,
    },
    Interactive {
        keyboard_interactive: bool,
    },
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
        if let Some(LoginKey::Certificate { key, certificate }) = &self.key {
            ensure!(
                key != certificate
                    && rusterm_sftp_engine::local::absolute(key)
                    && rusterm_sftp_engine::local::absolute(certificate),
                tr::certificate_paths()
            );
        }
        if let Some(LoginKey::Interactive {
            keyboard_interactive,
        }) = &self.key
        {
            ensure!(*keyboard_interactive, tr::auth_error());
        }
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

type KnownHosts = Arc<BTreeMap<String, String>>;
type VerifiedAccounts = Arc<BTreeSet<(String, String)>>;
type PasswordRefs = Arc<BTreeMap<i64, crate::credentials::CredentialId>>;

#[derive(Default, Serialize, Deserialize)]
pub struct Profiles {
    /// Present only on the initial load. Move this handle to the background
    /// queue before displaying the first snapshot.
    #[serde(skip)]
    pub writer: Option<ProfileWriter>,
    #[serde(skip)]
    pub startup: Option<Result<layout::Layout>>,
    #[serde(skip)]
    pub settings: Option<Result<settings::Settings>>,
    #[serde(skip)]
    pub saved: std::sync::Arc<[SavedServer]>,
    #[serde(skip)]
    vault: Option<std::sync::Arc<dyn crate::credentials::CredentialStore>>,
    #[serde(skip)]
    passwords: PasswordRefs,
    pub recent: Vec<Profile>,
    known: KnownHosts,
    #[serde(default)]
    accounts: VerifiedAccounts,
}

impl Profiles {
    /// Share a committed snapshot without duplicating the writer or startup layout.
    pub fn snapshot(&self) -> Self {
        Self {
            writer: None,
            startup: None,
            settings: None,
            saved: self.saved.clone(),
            vault: self.vault.clone(),
            passwords: self.passwords.clone(),
            recent: self.recent.clone(),
            known: self.known.clone(),
            accounts: self.accounts.clone(),
        }
    }

    fn directory() -> Result<PathBuf> {
        Ok(dirs::config_local_dir()
            .context(tr::config_missing())?
            .join("Rusterm"))
    }

    pub fn load() -> Result<Self> {
        Self::open(&Self::directory()?)
    }

    pub fn load_for_update() -> Result<Self> {
        Self::open_for_update(&Self::directory()?)
    }

    pub fn fingerprint(&self, profile: &Profile) -> Option<String> {
        self.known.get(&profile.endpoint()).cloned()
    }

    pub fn equipment_pin(&self, profile: &Profile) -> Option<String> {
        if self
            .accounts
            .contains(&(profile.endpoint(), profile.user.clone()))
        {
            self.fingerprint(profile)
        } else {
            None
        }
    }
}

use super::{Connection, Profile, Profiles};
use crate::credentials::{Address, CredentialId, CredentialStore};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, Transaction};
use rusterm_i18n as tr;
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

pub struct PasswordSave {
    server: Option<(i64, Uuid)>,
    profile: Profile,
    pin: Option<String>,
    secret: Zeroizing<String>,
    copy: Option<Arc<std::sync::OnceLock<Zeroizing<String>>>>,
}

#[derive(Clone)]
pub struct SavedLogin {
    id: CredentialId,
    profile: Profile,
    pin: String,
    vault: Arc<dyn CredentialStore>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ForgetPassword(CredentialId);

pub(super) fn references(db: &Connection) -> Result<BTreeMap<i64, CredentialId>> {
    let mut statement = db.prepare("SELECT server_id, credential_id FROM credential_refs")?;
    let mut rows = statement.query(())?;
    let mut refs = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let server = row.get(0)?;
        let key = Uuid::try_parse(row.get_ref(1)?.as_str()?)?;
        refs.insert(server, CredentialId(Address::Server(server, key)));
    }
    Ok(refs)
}

impl Profiles {
    fn password_entry(&self, id: i64, profile: &Profile) -> bool {
        matches!(
            profile.key,
            None | Some(crate::LoginKey::File(_) | crate::LoginKey::Certificate { .. })
        ) && self
            .saved
            .iter()
            .any(|s| s.id == id && s.server.profile == *profile && s.server.options.via.is_empty())
    }

    pub fn can_store_passwords(&self) -> bool {
        self.vault.is_some()
    }

    pub fn password_reference(&self, id: i64) -> Option<ForgetPassword> {
        self.passwords.get(&id).copied().map(ForgetPassword)
    }

    pub fn save_on_login(&self, id: i64, profile: &Profile, secret: &str) -> Result<PasswordSave> {
        ensure!(
            self.vault.is_some()
                && self.password_entry(id, profile)
                && !self.passwords.contains_key(&id)
                && (profile.key.is_some() || !secret.is_empty())
                && secret.len() <= 2560,
            tr::password_save_failed()
        );
        Ok(PasswordSave {
            copy: profile.key.is_some().then(Default::default),
            server: Some((id, Uuid::new_v4())),
            profile: profile.clone(),
            pin: self.fingerprint(profile),
            secret: Zeroizing::new(secret.to_owned()),
        })
    }

    pub fn remember_account(&self, profile: &Profile, secret: &str) -> Result<PasswordSave> {
        ensure!(
            self.vault.is_some()
                && profile.key.is_none()
                && profile.validate().is_ok()
                && !secret.is_empty()
                && secret.len() <= 2560,
            tr::password_save_failed()
        );
        Ok(PasswordSave {
            copy: None,
            server: None,
            profile: profile.clone(),
            pin: self.fingerprint(profile),
            secret: Zeroizing::new(secret.to_owned()),
        })
    }

    pub fn account_login(&self, profile: &Profile) -> Option<SavedLogin> {
        let pin = self.fingerprint(profile)?;
        Some(SavedLogin {
            id: CredentialId::account(profile, &pin)?,
            profile: profile.clone(),
            pin,
            vault: self.vault.clone()?,
        })
    }

    pub fn saved_login(&self, id: i64, profile: &Profile) -> Option<SavedLogin> {
        if !self.password_entry(id, profile) {
            return None;
        }
        Some(SavedLogin {
            id: *self.passwords.get(&id)?,
            profile: profile.clone(),
            pin: match self.fingerprint(profile) {
                Some(pin) => pin,
                None if profile.key.is_none() => String::new(),
                None => return None,
            },
            vault: self.vault.clone()?,
        })
    }
}

// Bind each blob to the original account and verified host even if SQLite is edited.
fn binding(server: i64, key: Uuid, profile: &Profile, pin: &str) -> Result<Vec<u8>> {
    if profile.key.is_some() {
        let mut bytes = serde_json::to_vec(&(2, server, key.to_string(), profile, pin))?;
        bytes.push(0);
        return Ok(bytes);
    }
    let mut bytes = serde_json::to_vec(&(
        1,
        server,
        key.to_string(),
        &profile.host,
        profile.port,
        &profile.user,
        pin,
    ))?;
    bytes.push(0);
    Ok(bytes)
}

impl SavedLogin {
    pub fn server_reference(&self) -> Option<ForgetPassword> {
        matches!(self.id.0, Address::Server(..)).then_some(ForgetPassword(self.id))
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub(crate) fn pin(&self) -> &str {
        &self.pin
    }

    /// Blocking operation for a manual login. Library passwords require a database transaction.
    pub fn forget_account(self) -> Result<()> {
        ensure!(
            matches!(self.id.0, Address::Account(_)),
            tr::password_delete_failed()
        );
        self.vault
            .remove(self.id)
            .map_err(|_| anyhow::anyhow!(tr::password_delete_failed()))
    }

    pub fn read_saved_password(self) -> Option<Zeroizing<String>> {
        if !matches!(self.id.0, Address::Server(..)) || self.profile.key.is_some() {
            return None;
        }
        self.payload()
    }

    pub(crate) fn read(self) -> Option<String> {
        if self.profile.key.is_some() {
            return None;
        }
        self.payload().map(|mut s| std::mem::take(&mut *s))
    }

    pub(crate) fn read_key(self) -> Option<(Zeroizing<String>, Zeroizing<String>)> {
        self.profile.key.as_ref()?;
        let payload = self.payload()?;
        let (key, phrase) = payload.split_once('\0')?;
        if key.is_empty() {
            return None;
        }
        Some((
            Zeroizing::new(key.to_owned()),
            Zeroizing::new(phrase.to_owned()),
        ))
    }

    pub(crate) fn approved(mut self, pin: &str) -> Option<Self> {
        if pin.is_empty() || !self.pin.is_empty() {
            return None;
        }
        self.pin = pin.to_owned();
        Some(self)
    }

    fn payload(self) -> Option<Zeroizing<String>> {
        if self.pin.is_empty() {
            return None;
        }
        let bytes = self.vault.get(self.id).ok()??;
        let password = match self.id.0 {
            Address::Account(_) => {
                if CredentialId::account(&self.profile, &self.pin)? != self.id {
                    return None;
                }
                bytes.as_slice()
            }
            Address::Server(server, key) => {
                let prefix = binding(server, key, &self.profile, &self.pin).ok()?;
                bytes.strip_prefix(prefix.as_slice())?
            }
        };
        if password.is_empty() {
            return None;
        }
        Some(Zeroizing::new(
            std::str::from_utf8(password).ok()?.to_owned(),
        ))
    }
}

fn current_login(db: &Connection, server: i64) -> Result<Profile> {
    let (json, settings): (String, String) = db.query_row(
        "SELECT profile,settings FROM saved_servers WHERE id=?1",
        [server],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    ensure!(
        serde_json::from_str::<crate::ServerOptions>(&settings)?
            .via
            .is_empty(),
        tr::password_unavailable()
    );
    Ok(serde_json::from_str(&json)?)
}

pub(super) fn check_edit(db: &Connection, id: i64, profile: Option<&Profile>) -> Result<()> {
    let saved: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM credential_refs WHERE server_id=?1)",
        [id],
        |r| r.get(0),
    )?;
    if saved {
        ensure!(
            Some(&current_login(db, id)?) == profile,
            tr::forget_before_edit()
        );
    }
    Ok(())
}

pub(super) struct Write<'a> {
    id: CredentialId,
    vault: &'a dyn CredentialStore,
    data: Zeroizing<Vec<u8>>,
}

pub(super) fn import<'a>(
    db: &Connection,
    vault: Option<&'a dyn CredentialStore>,
    server: i64,
    profile: &Profile,
    password: Zeroizing<String>,
) -> Result<Write<'a>> {
    let vault = vault.ok_or_else(|| anyhow::anyhow!(tr::password_save_failed()))?;
    ensure!(
        profile.key.is_none() && current_login(db, server)? == *profile && !password.is_empty(),
        tr::server_import_changed()
    );
    let pin: Option<String> = db
        .query_row(
            "SELECT fingerprint FROM known_hosts WHERE endpoint=?1",
            [profile.endpoint()],
            |r| r.get(0),
        )
        .optional()?;
    let key = Uuid::new_v4();
    let id = CredentialId(Address::Server(server, key));
    let mut data = Zeroizing::new(binding(
        server,
        key,
        profile,
        pin.as_deref().unwrap_or_default(),
    )?);
    data.extend_from_slice(password.as_bytes());
    ensure!(data.len() <= 2450, tr::password_save_failed());
    db.execute(
        "INSERT INTO credential_refs VALUES (?1, ?2)",
        (server, key.to_string()),
    )
    .map_err(|_| anyhow::anyhow!(tr::server_import_changed()))?;
    Ok(Write { id, vault, data })
}

pub(super) fn commit_batch(tx: Transaction<'_>, writes: Vec<Write<'_>>) -> Result<()> {
    let mut count = 0;
    let result = (|| {
        for w in &writes {
            w.vault
                .save(w.id, &w.data)
                .map_err(|_| anyhow::anyhow!(tr::password_save_failed()))?;
            count += 1;
        }
        tx.commit()?;
        Ok(())
    })();
    if result.is_err() {
        let mut failed = false;
        for w in &writes[..count] {
            failed |= w.vault.remove(w.id).is_err();
        }
        ensure!(!failed, tr::password_delete_failed());
    }
    result
}

pub(super) fn bind_imports(
    db: &Connection,
    profiles: &Profiles,
    endpoint: &str,
    pin: &str,
) -> Result<()> {
    ensure!(!pin.is_empty(), tr::host_changed());
    for entry in profiles.saved.iter() {
        let server = entry.id;
        if entry.server.profile.key.is_some() || entry.server.profile.endpoint() != endpoint {
            continue;
        }
        let Some(&id) = profiles.passwords.get(&server) else {
            continue;
        };
        let Address::Server(_, key) = id.0 else {
            continue;
        };
        let profile = current_login(db, server)?;
        ensure!(profile == entry.server.profile, tr::server_import_changed());
        let unavailable = || anyhow::anyhow!(tr::password_unavailable());
        let vault = profiles.vault.as_deref().ok_or_else(unavailable)?;
        let bytes = vault
            .get(id)
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        let pending = binding(server, key, &profile, "")?;
        let mut data = Zeroizing::new(binding(server, key, &profile, pin)?);
        if bytes.starts_with(&data) {
            continue;
        }
        let password = bytes
            .strip_prefix(pending.as_slice())
            .ok_or_else(unavailable)?;
        ensure!(
            !password.is_empty() && data.len() + password.len() <= 2560,
            tr::password_save_failed()
        );
        data.extend_from_slice(password);
        vault
            .save(id, &data)
            .map_err(|_| anyhow::anyhow!(tr::password_save_failed()))?;
    }
    Ok(())
}

impl PasswordSave {
    pub fn server_reference(&self) -> Option<ForgetPassword> {
        let (server, key) = self.server?;
        Some(ForgetPassword(CredentialId(Address::Server(server, key))))
    }

    pub fn key_target(&self) -> Option<crate::Target> {
        Some(crate::Target::RememberKey {
            profile: self.profile.clone(),
            secret: self.secret.clone(),
            pin: self.pin.clone(),
            copy: self.copy.clone()?,
        })
    }

    pub fn trust(&mut self, fingerprint: &str) {
        self.pin.get_or_insert_with(|| fingerprint.to_owned());
    }

    pub(super) fn prepare<'a>(
        self,
        db: &Connection,
        profile: &Profile,
        vault: Option<&'a dyn CredentialStore>,
    ) -> Result<Write<'a>> {
        let failed = || anyhow::anyhow!(tr::password_save_failed());
        let vault = vault.ok_or_else(failed)?;
        let pin = self.pin.as_deref().ok_or_else(failed)?;
        let known: Option<String> = db
            .query_row(
                "SELECT fingerprint FROM known_hosts WHERE endpoint=?1",
                [profile.endpoint()],
                |r| r.get(0),
            )
            .optional()?;
        ensure!(
            known.as_deref() == Some(pin) && !pin.is_empty() && profile == &self.profile,
            tr::password_save_failed()
        );
        let Some((server, key)) = self.server else {
            let id = CredentialId::account(profile, pin).ok_or_else(failed)?;
            return Ok(Write {
                id,
                vault,
                data: Zeroizing::new(self.secret.as_bytes().to_vec()),
            });
        };
        ensure!(
            current_login(db, server)? == *profile,
            tr::password_save_failed()
        );
        let id = CredentialId(Address::Server(server, key));
        let mut data = Zeroizing::new(binding(server, key, profile, pin)?);
        if let Some(copy) = self.copy {
            let key = copy.get().ok_or_else(failed)?;
            ensure!(
                !key.is_empty() && !key.contains('\0'),
                tr::password_save_failed()
            );
            data.extend_from_slice(key.as_bytes());
            data.push(0);
        }
        data.extend_from_slice(self.secret.as_bytes());
        ensure!(data.len() <= 65536, tr::password_save_failed());
        db.execute(
            "INSERT INTO credential_refs VALUES (?1, ?2)",
            (server, key.to_string()),
        )
        .map_err(|_| failed())?;
        Ok(Write { id, vault, data })
    }
}

impl Write<'_> {
    pub(super) fn save_and_commit(self, tx: Transaction<'_>) -> Result<()> {
        // Manual logins can replace a password. Commit first so rollback never removes an older value.
        if matches!(self.id.0, Address::Account(_)) {
            tx.commit()?;
            return self
                .vault
                .save(self.id, &self.data)
                .map_err(|_| anyhow::anyhow!(tr::vault_write_error()));
        }
        self.vault
            .save(self.id, &self.data)
            .map_err(|_| anyhow::anyhow!(tr::password_save_failed()))?;
        if let Err(error) = tx.commit() {
            // A fresh identifier means cleanup cannot overwrite or remove a previous password.
            self.vault
                .remove(self.id)
                .map_err(|_| anyhow::anyhow!(tr::password_delete_failed()))?;
            return Err(error.into());
        }
        Ok(())
    }
}

impl ForgetPassword {
    pub(super) fn remove(self, db: &Connection, vault: Option<&dyn CredentialStore>) -> Result<()> {
        let failed = || anyhow::anyhow!(tr::password_delete_failed());
        let vault = vault.ok_or_else(failed)?;
        let Address::Server(server, key) = self.0.0 else {
            return Err(failed());
        };
        let count = db.execute(
            "DELETE FROM credential_refs WHERE server_id=?1 AND credential_id=?2",
            (server, key.to_string()),
        )?;
        ensure!(count == 1, tr::password_delete_failed());
        vault.remove(self.0).map_err(|_| failed())
    }
}

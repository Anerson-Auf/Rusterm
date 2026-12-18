use super::{Connection, Profile, Profiles};
use crate::credentials::{CredentialId, CredentialStore};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, Transaction};
use rusterm_i18n as tr;
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

pub struct PasswordSave {
    server: i64,
    profile: Profile,
    pin: Option<String>,
    secret: Zeroizing<String>,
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
        refs.insert(server, CredentialId { server, key });
    }
    Ok(refs)
}

impl Profiles {
    fn password_entry(&self, id: i64, profile: &Profile) -> bool {
        profile.key.is_none()
            && self.saved.iter().any(|s| {
                s.id == id && s.server.profile == *profile && s.server.options.via.is_empty()
            })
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
                && !secret.is_empty()
                && secret.len() <= 2560,
            tr::password_save_failed()
        );
        Ok(PasswordSave {
            server: id,
            profile: profile.clone(),
            pin: self.fingerprint(profile),
            secret: Zeroizing::new(secret.to_owned()),
        })
    }

    pub fn saved_login(&self, id: i64, profile: &Profile) -> Option<SavedLogin> {
        if !self.password_entry(id, profile) {
            return None;
        }
        Some(SavedLogin {
            id: *self.passwords.get(&id)?,
            profile: profile.clone(),
            pin: self.fingerprint(profile)?,
            vault: self.vault.clone()?,
        })
    }
}

// Bind each blob to the original account and verified host even if SQLite is edited.
fn binding(id: CredentialId, profile: &Profile, pin: &str) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(&(
        1,
        id.server,
        id.key.to_string(),
        &profile.host,
        profile.port,
        &profile.user,
        pin,
    ))?;
    bytes.push(0);
    Ok(bytes)
}

impl SavedLogin {
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub(crate) fn pin(&self) -> &str {
        &self.pin
    }

    pub(crate) fn read(self) -> Option<String> {
        let bytes = self.vault.get(self.id).ok()??;
        let prefix = binding(self.id, &self.profile, &self.pin).ok()?;
        let password = bytes.strip_prefix(prefix.as_slice())?;
        if password.is_empty() {
            return None;
        }
        Some(std::str::from_utf8(password).ok()?.to_owned())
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

impl PasswordSave {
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
            known.as_deref() == Some(pin)
                && !pin.is_empty()
                && profile == &self.profile
                && current_login(db, self.server)? == *profile,
            tr::password_save_failed()
        );
        let id = CredentialId::new(self.server);
        let mut data = Zeroizing::new(binding(id, profile, pin)?);
        ensure!(
            data.len() + self.secret.len() <= 2560,
            tr::password_save_failed()
        );
        data.extend_from_slice(self.secret.as_bytes());
        db.execute(
            "INSERT INTO credential_refs VALUES (?1, ?2)",
            (self.server, id.key.to_string()),
        )
        .map_err(|_| failed())?;
        Ok(Write { id, vault, data })
    }
}

impl Write<'_> {
    pub(super) fn save_and_commit(self, tx: Transaction<'_>) -> Result<()> {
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
        let count = db.execute(
            "DELETE FROM credential_refs WHERE server_id=?1 AND credential_id=?2",
            (self.0.server, self.0.key.to_string()),
        )?;
        ensure!(count == 1, tr::password_delete_failed());
        vault.remove(self.0).map_err(|_| failed())
    }
}

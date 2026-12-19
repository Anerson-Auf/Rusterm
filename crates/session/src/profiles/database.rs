use super::{Profile, Profiles};
use crate::credentials::CredentialStore;
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use rusterm_i18n as tr;
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};

mod host_key;
pub mod layout;
pub mod settings;
pub mod snippets;
pub(crate) mod passwords;
mod servers;
pub use servers::{SavedServer, Server, ServerChange, ServerOptions};

#[cfg(test)]
mod tests;

const APPLICATION: i32 = i32::from_be_bytes(*b"RSTM");
const VERSION: i32 = 7;

pub struct ProfileWriter {
    db: Connection,
    vault: Option<Arc<dyn CredentialStore>>,
    saved: Arc<[SavedServer]>,
}

impl Profiles {
    /// Open a Rusterm data directory, importing its legacy profiles on first use.
    pub fn open(root: &Path) -> Result<Self> {
        Self::open_with_store(root, crate::credentials::system())
    }

    pub fn open_with_store(root: &Path, vault: Option<Arc<dyn CredentialStore>>) -> Result<Self> {
        Self::open_database(root, vault, false)
    }

    /// Keep a schema change private until the updater accepts this launch.
    pub fn open_for_update(root: &Path) -> Result<Self> {
        Self::open_database(root, crate::credentials::system(), true)
    }

    fn open_database(
        root: &Path,
        vault: Option<Arc<dyn CredentialStore>>,
        updating: bool,
    ) -> Result<Self> {
        fs::create_dir_all(root)?;
        let mut db = Connection::open(root.join("profiles.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.pragma_update(None, "trusted_schema", false)?;
        db.pragma_update(None, "foreign_keys", true)?;
        check_version(&db)?;
        let journal: String =
            db.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        ensure!(journal == "wal", tr::database_journal());
        db.pragma_update(None, "synchronous", "FULL")?;

        let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = check_version(&tx)?;
        if version == 0 {
            tx.execute_batch(include_str!("schema.sql"))?;
            import_json(root, &tx)?;
            tx.pragma_update(None, "application_id", APPLICATION)?;
        }
        if version < 2 {
            tx.execute_batch(include_str!("servers.sql"))?;
        }
        if version < 3 {
            tx.execute_batch(
                "ALTER TABLE saved_servers ADD COLUMN settings TEXT NOT NULL DEFAULT '{}'",
            )?;
        }
        if version < 4 {
            tx.execute_batch(
                "CREATE TABLE credential_refs (
                    server_id INTEGER PRIMARY KEY REFERENCES saved_servers(id) ON DELETE RESTRICT,
                    credential_id TEXT NOT NULL UNIQUE CHECK(length(credential_id)=36)
                ) STRICT;",
            )?;
        }
        if version < 5 {
            tx.execute_batch(
                "CREATE TABLE workspaces (
                    slot INTEGER PRIMARY KEY CHECK(slot=1),
                    payload BLOB NOT NULL CHECK(length(payload)<=262144)
                ) STRICT;",
            )?;
        }
        if version < 6 {
            tx.execute_batch(
                "CREATE TABLE snippets (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    revision INTEGER NOT NULL DEFAULT 1,
                    name TEXT NOT NULL,
                    category TEXT NOT NULL,
                    body TEXT NOT NULL
                ) STRICT;",
            )?;
        }
        if version < 7 {
            tx.execute_batch(
                "CREATE TABLE settings (
                    slot INTEGER PRIMARY KEY CHECK(slot=1),
                    payload BLOB NOT NULL CHECK(length(payload)<=16384)
                ) STRICT;",
            )?;
            tx.pragma_update(None, "user_version", VERSION)?;
        }
        let mut profiles = snapshot(&tx, &vault)?;
        profiles.saved = servers::read(&tx)?;
        profiles.startup = layout::read(&tx).transpose();
        profiles.settings = settings::read(&tx).transpose();
        if updating && version < VERSION {
            // The writer owns this connection until confirmation. Closing it before
            // COMMIT lets SQLite roll back both the schema and user_version.
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            drop(tx);
        } else {
            tx.commit()?;
        }
        profiles.writer = Some(ProfileWriter {
            db,
            vault,
            saved: profiles.saved.clone(),
        });
        Ok(profiles)
    }
}

impl ProfileWriter {
    pub fn transfer_directory(&self) -> Option<std::path::PathBuf> {
        Some(Path::new(self.db.path()?).parent()?.join("transfers"))
    }

    pub fn upgrade_pending(&self) -> bool {
        !self.db.is_autocommit()
    }

    /// Call once after the updater exits, before accepting any queued writes.
    pub fn confirm_upgrade(&mut self) -> Result<()> {
        self.db.execute_batch("COMMIT")?;
        Ok(())
    }
}

fn check_version(db: &Connection) -> Result<i32> {
    let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
    ensure!(version <= VERSION, tr::database_newer());
    if version == 0 {
        let empty: bool =
            db.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", (), |r| {
                r.get(0)
            })?;
        ensure!(empty && app == 0, tr::database_invalid());
    } else {
        ensure!(version > 0 && app == APPLICATION, tr::database_invalid());
    }
    Ok(version)
}

fn import_json(root: &Path, db: &Connection) -> Result<()> {
    let bytes = match fs::read(root.join("profiles.json")) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let legacy: Profiles = serde_json::from_slice(&bytes)?;
    for (endpoint, pin) in legacy.known {
        db.execute("INSERT INTO known_hosts VALUES (?1, ?2)", (endpoint, pin))?;
    }
    for (endpoint, username) in legacy.accounts {
        db.execute(
            "INSERT INTO verified_accounts VALUES (?1, ?2)",
            (endpoint, username),
        )?;
    }
    for profile in legacy.recent.iter().rev() {
        record_visit(db, profile)?;
    }

    // A previous attempt may have saved the backup just before a rollback.
    let backup = root.join("profiles.json.bak");
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    if let Err(error) = file.persist_noclobber(&backup) {
        if error.error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error.error.into());
        }
        ensure!(fs::read(backup)? == bytes, tr::backup_conflict());
    }
    Ok(())
}

fn record_visit(db: &Connection, profile: &Profile) -> Result<()> {
    profile.validate()?;
    db.execute(
        "INSERT INTO profiles(host, port, username, login_key, last_used)
         VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(last_used), 0) + 1 FROM profiles))
         ON CONFLICT(host, port, username, login_key) DO UPDATE SET last_used = excluded.last_used",
        params![
            profile.host,
            profile.port,
            profile.user,
            serde_json::to_string(&profile.key)?
        ],
    )?;
    Ok(())
}

fn snapshot(db: &Connection, vault: &Option<Arc<dyn CredentialStore>>) -> Result<Profiles> {
    let mut profiles = Profiles {
        vault: vault.clone(),
        passwords: passwords::references(db)?,
        ..Default::default()
    };
    let mut statement = db.prepare(
        "SELECT host, port, username, login_key FROM profiles ORDER BY last_used DESC LIMIT 20",
    )?;
    let mut rows = statement.query(())?;
    while let Some(row) = rows.next()? {
        let profile = Profile {
            host: row.get(0)?,
            port: row.get(1)?,
            user: row.get(2)?,
            key: serde_json::from_str(row.get_ref(3)?.as_str()?)?,
        };
        profile.validate()?;
        profiles.recent.push(profile);
    }
    profiles.known = db
        .prepare("SELECT endpoint, fingerprint FROM known_hosts")?
        .query_map((), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    profiles.accounts = db
        .prepare("SELECT endpoint, username FROM verified_accounts")?
        .query_map((), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(profiles)
}

impl ProfileWriter {
    pub fn trust(&mut self, profile: &Profile, fingerprint: &str) -> Result<Profiles> {
        profile.validate()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO known_hosts VALUES (?1, ?2) ON CONFLICT(endpoint) DO NOTHING",
            (profile.endpoint(), fingerprint),
        )?;
        let mut next = snapshot(&tx, &self.vault)?;
        next.saved = self.saved.clone();
        ensure!(
            next.fingerprint(profile).as_deref() == Some(fingerprint),
            tr::host_changed()
        );
        tx.commit()?;
        Ok(next)
    }

    pub fn remember_login(
        &mut self,
        profile: &Profile,
        verified: &str,
        password: Option<passwords::PasswordSave>,
    ) -> Result<Profiles> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM known_hosts WHERE endpoint=?1 AND fingerprint=?2)",
            (profile.endpoint(), verified),
            |row| row.get(0),
        )?;
        ensure!(current, tr::host_changed());
        record_visit(&tx, profile)?;
        if profile.key.is_none() {
            tx.execute(
                "INSERT INTO verified_accounts VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                (profile.endpoint(), &profile.user),
            )?;
        }
        tx.execute(
            "DELETE FROM profiles WHERE id IN
             (SELECT id FROM profiles ORDER BY last_used DESC LIMIT -1 OFFSET 20)",
            (),
        )?;
        let write = password
            .map(|p| p.prepare(&tx, profile, self.vault.as_deref()))
            .transpose()?;
        let mut next = snapshot(&tx, &self.vault)?;
        next.saved = self.saved.clone();
        if let Some(write) = write {
            write.save_and_commit(tx)?;
        } else {
            tx.commit()?;
        }
        Ok(next)
    }
}

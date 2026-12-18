use super::{Profile, Profiles, SavedServer};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use rusterm_i18n as tr;
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};

#[cfg(test)]
mod tests;

const APPLICATION: i32 = i32::from_be_bytes(*b"RSTM");
const VERSION: i32 = 2;

pub struct ProfileWriter(Connection);

impl Profiles {
    /// Open a Rusterm data directory, importing its legacy profiles on first use.
    pub fn open(root: &Path) -> Result<Self> {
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

        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = check_version(&tx)?;
        if version == 0 {
            tx.execute_batch(include_str!("schema.sql"))?;
            import_json(root, &tx)?;
            tx.pragma_update(None, "application_id", APPLICATION)?;
        }
        if version < 2 {
            tx.execute_batch(include_str!("servers.sql"))?;
            tx.pragma_update(None, "user_version", VERSION)?;
        }
        let mut profiles = snapshot(&tx)?;
        tx.commit()?;
        profiles.writer = Some(ProfileWriter(db));
        Ok(profiles)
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

fn snapshot(db: &Connection) -> Result<Profiles> {
    let mut profiles = Profiles::default();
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
    let mut servers = db.prepare(
        "SELECT id, name, group_name, favorite, profile FROM servers
         ORDER BY favorite DESC, group_name COLLATE NOCASE, name COLLATE NOCASE, id",
    )?;
    let mut rows = servers.query(())?;
    while let Some(row) = rows.next()? {
        let server = SavedServer {
            id: row.get(0)?,
            name: row.get(1)?,
            group: row.get(2)?,
            favorite: row.get(3)?,
            profile: serde_json::from_str(row.get_ref(4)?.as_str()?)?,
        };
        server.validate()?;
        profiles.servers.push(server);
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
    pub fn save_server(&mut self, server: &SavedServer) -> Result<Profiles> {
        server.validate()?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO servers (id, name, group_name, favorite, profile) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, group_name=excluded.group_name,
             favorite=excluded.favorite, profile=excluded.profile",
            params![server.id,server.name,server.group,server.favorite,serde_json::to_string(&server.profile)?],
        )?;
        let next = snapshot(&tx)?;
        tx.commit()?;
        Ok(next)
    }

    pub fn remove_server(&mut self, id: &str) -> Result<Profiles> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM servers WHERE id = ?1", [id])?;
        let next = snapshot(&tx)?;
        tx.commit()?;
        Ok(next)
    }

    pub fn trust(&mut self, profile: &Profile, fingerprint: &str) -> Result<Profiles> {
        profile.validate()?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO known_hosts VALUES (?1, ?2) ON CONFLICT(endpoint) DO NOTHING",
            (profile.endpoint(), fingerprint),
        )?;
        let next = snapshot(&tx)?;
        ensure!(
            next.fingerprint(profile).as_deref() == Some(fingerprint),
            tr::host_changed()
        );
        tx.commit()?;
        Ok(next)
    }

    pub fn remember(&mut self, profile: &Profile) -> Result<Profiles> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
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
        let next = snapshot(&tx)?;
        tx.commit()?;
        Ok(next)
    }
}

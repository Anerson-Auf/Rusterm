use super::*;
use crate::{AgentProvider, LoginKey};
use serde_json::json;
use tempfile::tempdir;

fn login(host: &str) -> Profile {
    Profile {
        host: host.into(),
        port: 22,
        user: "ops".into(),
        key: None,
    }
}

#[test]
fn json_is_imported_once_with_exact_backup_and_separate_trust() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut file = login("db");
    file.key = Some(LoginKey::File("ключи/id_ed25519".into()));
    let mut agent = login("app");
    agent.key = Some(LoginKey::Agent {
        agent: AgentProvider::OpenSsh,
        fingerprint: format!("SHA256:{}", "A".repeat(43)),
    });
    let password = login("local");
    let bytes = serde_json::to_vec_pretty(&json!({
        "recent": [agent, file, password],
        "known": {"[app]:22":"pin1","[db]:22":"pin2","[local]:22":"pin3","[old]:22":"pin4"},
        "accounts":[["[old]:22","ops"]]
    }))?;
    let source = root.join("profiles.json");
    fs::write(&source, &bytes)?;
    let first = Profiles::open(root)?;
    assert_eq!(first.recent, [agent.clone(), file, password.clone()]);
    assert_eq!(first.fingerprint(&agent).as_deref(), Some("pin1"));
    assert_eq!(first.equipment_pin(&password).as_deref(), Some("pin3"));
    assert_eq!(first.equipment_pin(&login("old")).as_deref(), Some("pin4"));
    assert!(first.equipment_pin(&login("app")).is_none());
    assert!(first.equipment_pin(&login("db")).is_none());
    assert_eq!(fs::read(&source)?, bytes);
    assert_eq!(fs::read(root.join("profiles.json.bak"))?, bytes);
    let mut writer = first.writer.unwrap();
    let journal: String = writer
        .0
        .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
    assert_eq!(journal, "wal");
    writer.remember(&login("new"))?;
    drop(writer);
    fs::write(source, b"{corrupt")?;
    let second = Profiles::open(root)?;
    assert_eq!(second.recent[0], login("new"));
    assert_eq!(second.recent[1..], first.recent);
    assert_eq!(second.known, first.known);
    assert_eq!(fs::read(root.join("profiles.json.bak"))?, bytes);
    Ok(())
}

#[test]
fn failed_backup_rolls_back_schema_and_data_then_retries() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let source = root.join("profiles.json");
    let backup = root.join("profiles.json.bak");
    fs::write(&source, b"{")?;
    assert!(Profiles::open(root).is_err());
    assert!(!backup.exists());
    let bytes = serde_json::to_vec(&json!({"recent":[login("host")],"known":{"[host]:22":"pin"}}))?;
    fs::write(&source, &bytes)?;
    fs::write(&backup, b"different backup")?;
    assert!(Profiles::open(root).is_err());
    assert_eq!(fs::read(&backup)?, b"different backup");
    assert_eq!(fs::read(&source)?, bytes);
    let db = Connection::open(root.join("profiles.sqlite3"))?;
    assert_eq!(check_version(&db)?, 0);
    drop(db);
    fs::write(&backup, &bytes)?;
    let profiles = Profiles::open(root)?;
    assert_eq!(profiles.recent, [login("host")]);
    assert!(profiles.accounts.is_empty());
    assert_eq!(profiles.fingerprint(&login("host")).as_deref(), Some("pin"));
    Ok(())
}

#[test]
fn foreign_and_future_databases_do_not_fall_back_to_legacy_pins() -> Result<()> {
    for version in [0, VERSION, VERSION + 1] {
        let dir = tempdir()?;
        let root = dir.path();
        let db = Connection::open(root.join("profiles.sqlite3"))?;
        db.execute_batch("CREATE TABLE unrelated(n INTEGER)")?;
        db.pragma_update(None, "user_version", version)?;
        fs::write(root.join("profiles.json"), br#"{"recent":[],"known":{}}"#)?;
        assert!(Profiles::open(root).is_err());
        assert!(!root.join("profiles.json.bak").exists());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))?,
            version
        );
        assert!(db.prepare("SELECT n FROM unrelated").is_ok());
    }
    Ok(())
}

#[test]
fn concurrent_snapshots_cannot_replace_a_pin_or_lose_visits() -> Result<()> {
    let dir = tempdir()?;
    let mut a = Profiles::open(dir.path())?.writer.unwrap();
    let mut b = Profiles::open(dir.path())?.writer.unwrap();
    let server = login("DB");
    a.trust(&server, "first")?;
    assert!(b.trust(&login("db"), "other").is_err());
    let next = b.trust(&server, "first")?;
    assert_eq!(next.fingerprint(&login("db")).as_deref(), Some("first"));
    assert!(next.equipment_pin(&server).is_none());
    a.remember(&server)?;
    for index in 0..22 {
        b.remember(&login(&format!("host{index}")))?;
    }
    let recent = a.remember(&login("host4"))?;
    assert_eq!(recent.recent.len(), 20);
    assert_eq!(recent.recent[0], login("host4"));
    assert_eq!(recent.recent[1], login("host21"));
    assert!(!recent.recent.contains(&server));
    assert_eq!(recent.equipment_pin(&server).as_deref(), Some("first"));
    let mut other = server;
    other.user = "guest".into();
    assert!(recent.equipment_pin(&other).is_none());
    Ok(())
}

#[test]
fn a_rejected_write_cannot_leave_a_partial_visit() -> Result<()> {
    let dir = tempdir()?;
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    writer.0.execute_batch(
        "CREATE TRIGGER reject BEFORE INSERT ON verified_accounts
         BEGIN SELECT RAISE(ABORT, 'write rejected'); END;",
    )?;
    assert!(writer.remember(&login("host")).is_err());
    drop(writer);
    let after = Profiles::open(dir.path())?;
    assert!(after.recent.is_empty());
    assert!(after.accounts.is_empty());
    Ok(())
}

#[test]
fn upgrade_preserves_trust_and_bookmarks_are_independent_of_history() -> Result<()> {
    let dir = tempdir()?;
    let db = Connection::open(dir.path().join("profiles.sqlite3"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.pragma_update(None, "application_id", APPLICATION)?;
    db.pragma_update(None, "user_version", 1)?;
    let profile = login("db");
    db.execute(
        "INSERT INTO known_hosts VALUES (?1, 'trusted')",
        [profile.endpoint()],
    )?;
    drop(db);
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let mut server = SavedServer {
        id: "db".into(),
        name: "База".into(),
        group: "Production".into(),
        favorite: false,
        profile: profile.clone(),
    };
    let saved = writer.save_server(&server)?;
    assert!(saved.recent.is_empty());
    assert_eq!(saved.equipment_pin(&profile), None);
    let mut other = server.clone();
    other.id = "api".into();
    other.name = "API".into();
    other.profile = login("api");
    writer.save_server(&other)?;
    server.favorite = true;
    server.name = "Main DB".into();
    writer.save_server(&server)?;
    for i in 0..22 {
        writer.remember(&login(&format!("host-{i}")))?;
    }
    drop(writer);
    let profiles = Profiles::open(dir.path())?;
    assert_eq!(profiles.servers, [server.clone(), other.clone()]);
    assert_eq!(profiles.recent.len(), 20);
    assert_eq!(profiles.equipment_pin(&profile), None);
    let mut writer = profiles.writer.unwrap();
    server.name.clear();
    assert!(writer.save_server(&server).is_err());
    let saved = writer.remove_server("db")?;
    assert_eq!(saved.servers, [other]);
    assert_eq!(saved.fingerprint(&profile).as_deref(), Some("trusted"));
    Ok(())
}

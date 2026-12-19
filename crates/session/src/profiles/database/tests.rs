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
fn tunnel_presets_survive_renames_and_never_follow_a_different_route() -> Result<()> {
    use crate::forwarding::{Mode, Rule};
    let dir = tempdir()?;
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let mut server = Server {
        profile: login("dev"),
        name: "Original".into(),
        tags: vec![],
        folder: String::new(),
        color: None,
        favorite: false,
        options: ServerOptions::default(),
    };
    let (initial, id) = writer.edit(ServerChange::Save(None, server.clone()))?;
    let rule = Rule {
        listen: 0,
        mode: Mode::Socks5,
    };
    let change = |p: &Profiles, rule: Rule, keep| ServerChange::Tunnel {
        expected: Box::new(p.saved[0].clone()),
        rule,
        keep,
    };
    let bad = Rule {
        listen: 0,
        mode: Mode::Remote { port: 80 },
    };
    assert!(writer.edit(change(&initial, bad, true)).is_err());
    let (mut current, _) = writer.edit(change(&initial, rule.clone(), true))?;
    assert!(writer.edit(change(&current, rule.clone(), true)).is_err());
    assert!(writer.edit(change(&initial, rule.clone(), true)).is_err());
    server.name = "Renamed".into();
    writer.edit(ServerChange::Save(id, server.clone()))?;
    drop(writer);
    let reopened = Profiles::open(dir.path())?;
    assert_eq!(reopened.saved[0].server.options.tunnels, [rule.clone()]);
    let mut writer = reopened.writer.unwrap();
    for listen in 1001..1008 {
        (current, _) = writer.edit(change(
            &current,
            Rule {
                listen,
                mode: Mode::Socks5,
            },
            true,
        ))?;
    }
    assert!(
        writer
            .edit(change(
                &current,
                Rule {
                    listen: 1008,
                    mode: Mode::Socks5
                },
                true
            ))
            .is_err()
    );
    let (removed, _) = writer.edit(change(&current, rule.clone(), false))?;
    assert!(!removed.saved[0].server.options.tunnels.contains(&rule));
    server.options.via = vec![crate::Hop::from(&login("bastion"))];
    let (routed, _) = writer.edit(ServerChange::Save(id, server.clone()))?;
    assert!(routed.saved[0].server.options.tunnels.is_empty());
    assert!(writer.edit(change(&initial, rule.clone(), true)).is_err());
    writer.edit(change(&routed, rule.clone(), true))?;
    server.profile.user = "another".into();
    let (other, _) = writer.edit(ServerChange::Save(id, server))?;
    assert!(other.saved[0].server.options.tunnels.is_empty());
    assert!(writer.edit(change(&routed, rule, true)).is_err());
    Ok(())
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
    assert_eq!(first.fingerprint(&password).as_deref(), Some("pin3"));
    assert!(first.equipment_pin(&password).is_none());
    assert_eq!(first.equipment_pin(&login("old")).as_deref(), Some("pin4"));
    assert!(first.equipment_pin(&login("app")).is_none());
    assert!(first.equipment_pin(&login("db")).is_none());
    assert_eq!(fs::read(&source)?, bytes);
    assert_eq!(fs::read(root.join("profiles.json.bak"))?, bytes);
    let mut writer = first.writer.unwrap();
    let journal: String = writer
        .db
        .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
    assert_eq!(journal, "wal");
    writer.trust(&login("new"), "new-pin")?;
    writer.remember_login(&login("new"), "new-pin", None)?;
    drop(writer);
    fs::write(source, b"{corrupt")?;
    let second = Profiles::open(root)?;
    assert_eq!(second.recent[0], login("new"));
    assert_eq!(second.recent[1..], first.recent);
    let mut known = first.known;
    Arc::make_mut(&mut known).insert(login("new").endpoint(), "new-pin".into());
    assert_eq!(second.known, known);
    assert_eq!(fs::read(root.join("profiles.json.bak"))?, bytes);
    Ok(())
}

fn previous_database(root: &Path) -> Result<Connection> {
    let db = Connection::open(root.join("profiles.sqlite3"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.pragma_update(None, "application_id", APPLICATION)?;
    db.pragma_update(None, "user_version", 1)?;
    db.execute("INSERT INTO known_hosts VALUES ('[db]:22', 'pin')", ())?;
    Ok(db)
}

#[test]
fn an_unconfirmed_update_leaves_the_previous_schema_and_pin_intact() -> Result<()> {
    let dir = tempdir()?;
    let reader = previous_database(dir.path())?;
    let candidate = Profiles::open_for_update(dir.path())?;
    assert!(candidate.writer.as_ref().unwrap().upgrade_pending());
    assert_eq!(check_version(&reader)?, 1);
    assert_eq!(candidate.fingerprint(&login("db")).as_deref(), Some("pin"));
    drop(candidate);
    assert_eq!(check_version(&reader)?, 1);
    let new_table: bool = reader.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='saved_servers')",
        [],
        |row| row.get(0),
    )?;
    assert!(!new_table);
    let pin: String =
        reader.query_row("SELECT fingerprint FROM known_hosts", [], |row| row.get(0))?;
    assert_eq!(pin, "pin");
    Ok(())
}

#[test]
fn confirmed_upgrade_publishes_all_tables_before_the_first_write() -> Result<()> {
    let dir = tempdir()?;
    let reader = previous_database(dir.path())?;
    let mut writer = Profiles::open_for_update(dir.path())?.writer.unwrap();
    assert_eq!(check_version(&reader)?, 1);
    writer.confirm_upgrade()?;
    assert!(!writer.upgrade_pending());
    assert_eq!(check_version(&reader)?, VERSION);
    let rows: i64 = reader.query_row("SELECT count(*) FROM saved_servers", [], |row| row.get(0))?;
    assert_eq!(rows, 0);
    writer.remember_login(&login("db"), "pin", None)?;
    drop(writer);
    let reopened = Profiles::open_for_update(dir.path())?;
    assert!(!reopened.writer.unwrap().upgrade_pending());
    assert_eq!(reopened.recent, [login("db")]);
    Ok(())
}

#[test]
fn unconfirmed_first_import_can_retry_from_the_same_json() -> Result<()> {
    let dir = tempdir()?;
    let json = br#"{"recent":[],"known":{"[db]:22":"pin"}}"#;
    fs::write(dir.path().join("profiles.json"), json)?;
    drop(Profiles::open_for_update(dir.path())?);
    let reader = Connection::open(dir.path().join("profiles.sqlite3"))?;
    assert_eq!(check_version(&reader)?, 0);
    assert_eq!(fs::read(dir.path().join("profiles.json.bak"))?, json);
    let profiles = Profiles::open_with_store(dir.path(), None)?;
    assert_eq!(profiles.fingerprint(&login("db")).as_deref(), Some("pin"));
    assert_eq!(check_version(&reader)?, VERSION);
    Ok(())
}

#[test]
fn server_settings_upgrade_preserves_existing_entries_and_validates_edits() -> Result<()> {
    let dir = tempdir()?;
    let db = Connection::open(dir.path().join("profiles.sqlite3"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.execute_batch(include_str!("../servers.sql"))?;
    db.pragma_update(None, "application_id", APPLICATION)?;
    db.pragma_update(None, "user_version", 2)?;
    db.execute("INSERT INTO groups VALUES ('Ops')", ())?;
    db.execute(
        "INSERT INTO saved_servers VALUES (13, 'Mail', 'Ops', ?1, 0, NULL)",
        [serde_json::to_string(&login("mail"))?],
    )?;
    drop(db);
    let initial = Profiles::open(dir.path())?;
    let mut writer = initial.writer.unwrap();
    let mut server = initial.saved[0].server.clone();
    assert_eq!(initial.saved[0].id, 13);
    assert_eq!(
        server.options,
        ServerOptions {
            keepalive: 20,
            tmux: None,
            via: vec![],
            tunnels: vec![],
            typography: None
        }
    );
    assert!(serde_json::from_str::<ServerOptions>(r#"{"tmux":"one;two"}"#).is_err());
    server.options.tmux = crate::TmuxSession::new("mail");
    server.options.keepalive = 0;
    server.options.typography = Some(crate::appearance::Typography {
        gap: 13,
        ..Default::default()
    });
    assert!(
        writer
            .edit(ServerChange::Save(Some(13), server.clone()))
            .is_err()
    );
    assert_eq!(Profiles::open(dir.path())?.saved, initial.saved);
    server.options.typography.as_mut().unwrap().gap = 2;
    writer.edit(ServerChange::Save(Some(13), server.clone()))?;
    drop(writer);
    assert_eq!(Profiles::open(dir.path())?.saved[0].server, server);
    Ok(())
}

#[test]
fn upgrading_history_keeps_trust_separate_from_saved_servers() -> Result<()> {
    let dir = tempdir()?;
    let db = Connection::open(dir.path().join("profiles.sqlite3"))?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.pragma_update(None, "application_id", APPLICATION)?;
    db.pragma_update(None, "user_version", 1)?;
    db.execute("INSERT INTO known_hosts VALUES ('[db]:22', 'pin')", ())?;
    record_visit(&db, &login("db"))?;
    drop(db);
    let initial = Profiles::open(dir.path())?;
    assert_eq!(initial.recent, [login("db")]);
    let mut writer = initial.writer.unwrap();
    let mut server = Server {
        options: ServerOptions {
            keepalive: 55,
            tunnels: vec![],
            tmux: crate::TmuxSession::new("prod_mail"),
            via: vec![crate::Hop::from(&login("bastion"))],
            typography: Some(crate::appearance::Typography::default()),
        },
        name: "Primary".into(),
        folder: " /Prod// SQL/ ".into(),
        tags: vec![" daily ".into(), "daily".into(), "blue".into()],
        favorite: true,
        color: Some(0x86c8fb),
        profile: login("other"),
    };
    let (first, id) = writer.edit(ServerChange::Save(None, server.clone()))?;
    assert_eq!(first.saved[0].server.folder, "Prod/SQL");
    assert_eq!(first.saved[0].server.tags, ["blue", "daily"]);
    assert!(first.equipment_pin(&server.profile).is_none());
    assert_eq!(first.recent, initial.recent);
    server.name = "Mirror".into();
    let (_, copy) = writer.edit(ServerChange::Save(None, server.clone()))?;
    assert_ne!(id, copy);
    server.folder = "QA".into();
    server.tags.clear();
    server.profile = login("new");
    let (changed, _) = writer.edit(ServerChange::Save(copy, server.clone()))?;
    assert_eq!(changed.saved[0].server, server);
    assert_eq!(changed.saved[1].server, first.saved[0].server);
    assert_eq!(changed.fingerprint(&login("db")).as_deref(), Some("pin"));
    assert!(changed.equipment_pin(&login("db")).is_none());
    let visited = writer.remember_login(&login("db"), "pin", None)?;
    assert_eq!(visited.equipment_pin(&login("db")).as_deref(), Some("pin"));
    assert!(std::sync::Arc::ptr_eq(&changed.saved, &visited.saved));
    let (after, _) = writer.edit(ServerChange::Remove(id.unwrap()))?;
    assert_eq!(after.saved.len(), 1);
    assert!(writer.edit(ServerChange::Save(id, server.clone())).is_err());
    server.folder = "QA/../db".into();
    assert!(writer.edit(ServerChange::Save(copy, server)).is_err());
    drop(writer);
    let loaded = Profiles::open(dir.path())?;
    assert_eq!(loaded.saved, after.saved);
    assert_eq!(loaded.fingerprint(&login("db")).as_deref(), Some("pin"));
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
    a.remember_login(&server, "first", None)?;
    for index in 0..22 {
        let profile = login(&format!("host{index}"));
        b.trust(&profile, "pin")?;
        b.remember_login(&profile, "pin", None)?;
    }
    let recent = a.remember_login(&login("host4"), "pin", None)?;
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
fn revisits_share_logins_but_new_accounts_leave_old_snapshots_unchanged() -> Result<()> {
    let dir = tempdir()?;
    let mut writer = Profiles::open_with_store(dir.path(), None)?.writer.unwrap();
    let mut user = login("db");
    let trusted = writer.trust(&user, "pin")?;
    let signed_in = writer.remember_login(&user, "pin", None)?;
    assert!(trusted.accounts.is_empty());
    assert_eq!(signed_in.accounts.len(), 1);
    let other_window = signed_in.snapshot();
    let before = writer.db.total_changes();
    let revisit = writer.remember_login(&user, "pin", None)?;
    assert_eq!(writer.db.total_changes(), before);
    for snapshot in [&revisit, &other_window] {
        assert!(Arc::ptr_eq(&signed_in.known, &snapshot.known));
        assert!(Arc::ptr_eq(&signed_in.accounts, &snapshot.accounts));
        assert!(Arc::ptr_eq(&signed_in.passwords, &snapshot.passwords));
    }
    user.user = "backup".into();
    let second = writer.remember_login(&user, "pin", None)?;
    assert_eq!(second.accounts.len(), 2);
    assert_eq!(other_window.accounts.len(), 1);
    assert!(other_window.equipment_pin(&user).is_none());
    assert_eq!(second.equipment_pin(&user).as_deref(), Some("pin"));
    let first = login("db");
    let back = writer.remember_login(&first, "pin", None)?;
    assert_eq!(back.recent[0].user, first.user);
    assert_eq!(back.recent[1].user, user.user);
    assert!(writer.remember_login(&first, "wrong", None).is_err());
    Ok(())
}

#[test]
fn another_connection_and_rolled_back_changes_invalidate_shared_state() -> Result<()> {
    let dir = tempdir()?;
    let mut writer = Profiles::open_with_store(dir.path(), None)?.writer.unwrap();
    let db = login("db");
    let app = login("app");
    writer.trust(&db, "old")?;
    writer.trust(&app, "app-key")?;
    let prior = writer.remember_login(&db, "old", None)?;
    let external = Connection::open(dir.path().join("profiles.sqlite3"))?;
    external.execute(
        "UPDATE known_hosts SET fingerprint='new' WHERE endpoint=?1",
        [db.endpoint()],
    )?;
    external.execute(
        "DELETE FROM verified_accounts WHERE endpoint=?1",
        [db.endpoint()],
    )?;
    assert!(writer.remember_login(&db, "old", None).is_err());
    let after = writer.remember_login(&app, "app-key", None)?;
    assert_eq!(prior.fingerprint(&db).as_deref(), Some("old"));
    assert_eq!(after.fingerprint(&db).as_deref(), Some("new"));
    assert!(!after.accounts.contains(&(db.endpoint(), db.user.clone())));
    {
        let tx = writer.db.transaction()?;
        tx.execute("DELETE FROM known_hosts WHERE endpoint=?1", [db.endpoint()])?;
        tx.rollback()?;
    }
    let fresh = writer.remember_login(&app, "app-key", None)?;
    assert_eq!(fresh.fingerprint(&db).as_deref(), Some("new"));
    assert!(!Arc::ptr_eq(&fresh.known, &after.known));
    Ok(())
}

#[test]
fn a_rejected_write_cannot_leave_a_partial_visit() -> Result<()> {
    let dir = tempdir()?;
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    writer.db.execute_batch(
        "CREATE TRIGGER reject BEFORE INSERT ON verified_accounts
         BEGIN SELECT RAISE(ABORT, 'write rejected'); END;",
    )?;
    writer.trust(&login("host"), "pin")?;
    assert!(writer.remember_login(&login("host"), "pin", None).is_err());
    drop(writer);
    let after = Profiles::open(dir.path())?;
    assert!(after.recent.is_empty());
    assert!(after.accounts.is_empty());
    Ok(())
}

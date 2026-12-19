use super::{config, export, preview};
use crate::{AgentProvider, LoginKey, Profiles};
use anyhow::Result;
use std::fs;

#[test]
fn literal_aliases_and_defaults_use_the_first_value_for_each_field() -> Result<()> {
    let list = config::parse(
        r#"
        # shared host
        Host db-01 db-02
            HOSTname = "db.example" # comment
            port=2201
            IdentityFile "~/.ssh/a # b"
        Host db-01
            User first
            Port 99
        Host *
            User ops
            Port 22
        Host db-02
            User later
        Host v6
            HostName 2001:db8::1
    "#,
        "",
    )?;
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].name, "db-01");
    assert_eq!(list[0].profile.host, "db.example");
    assert_eq!(list[0].profile.port, 2201);
    assert_eq!(list[0].profile.user, "first");
    assert_eq!(list[1].profile.user, "ops");
    assert_eq!(list[2].profile.port, 22);
    assert_eq!(list[2].profile.host, "2001:db8::1");
    assert!(list.iter().all(|server| server.profile.key.is_none()));
    assert!(config::parse("Host name", "").is_err());
    assert_eq!(
        config::parse("Host name", "fallback")?[0].profile.user,
        "fallback"
    );
    Ok(())
}

#[test]
fn size_limits_and_line_numbers_apply_before_import() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    fs::write(&path, "\u{feff}\n\nHost db\n  ProxyJump other\n")?;
    let err = preview(&path, &[], "ops").err().unwrap().to_string();
    assert_eq!(err, rusterm_i18n::server_config_line(4));
    let hosts: String = (0..=super::LIMIT).map(|i| format!("Host s{i}\n")).collect();
    fs::write(&path, hosts)?;
    assert!(preview(&path, &[], "ops").is_err());
    let file = fs::File::create(&path)?;
    file.set_len(super::MAX_BYTES as u64 + 1)?;
    drop(file);
    assert!(preview(&path, &[], "ops").is_err());
    Ok(())
}

#[test]
fn unsupported_routing_and_commands_stop_the_import() {
    for line in [
        "Host db-*",
        "Host !db",
        "Host * alias",
        "HostName %h",
        "Include extra",
        "Match exec something",
        "ProxyCommand something",
        "ProxyJump bastion",
        "LocalCommand something",
        "RemoteCommand something",
        "Port 0",
        "Port 65536",
        "User \"unterminated",
    ] {
        let result = config::parse(&format!("Host prod\nUser admin\n{line}\n"), "");
        assert!(result.is_err(), "{line}");
    }
}

#[test]
fn selection_is_atomic_and_reimport_preserves_existing_entries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    fs::write(&path, "\u{feff}Host a b c\nUser ops\n")?;
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let first = preview(&path, &[], "")?;
    let duplicate = preview(&path, &[], "")?;
    let (saved, _) = writer.edit(first.select(&[true, false, true]))?;
    assert_eq!(saved.saved.len(), 2);
    assert!(saved.recent.is_empty());
    assert!(saved.fingerprint(&saved.saved[0].server.profile).is_none());
    assert!(writer.edit(duplicate.select(&[true, true, true])).is_err());
    let remaining = preview(&path, &Profiles::open(dir.path())?.saved, "")?;
    assert_eq!(remaining.skipped, 2);
    assert_eq!(remaining.entries[0].name, "b");
    let (final_list, _) = writer.edit(remaining.select(&[true]))?;
    assert_eq!(final_list.saved.len(), 3);
    assert!(preview(&path, &final_list.saved, "")?.entries.is_empty());
    Ok(())
}

#[test]
fn json_round_trip_excludes_authentication_and_cannot_replace_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("config");
    let destination = dir.path().join("servers.json");
    fs::write(&config, "Host a b\nUser ops\n")?;
    let imported = preview(&config, &[], "")?;
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let (saved, _) = writer.edit(imported.select(&[true, true]))?;
    let mut servers = saved.saved.to_vec();
    servers[0].server.tags.push("архив".into());
    servers[0].server.options.via.push(crate::Hop {
        host: "jump.example".into(),
        user: "ops".into(),
        port: 22,
    });
    servers[0].server.favorite = true;
    servers[0].server.color = Some(0x123456);
    servers[0].server.profile.key = Some(LoginKey::File("private-path".into()));
    servers[1].server.profile.key = Some(LoginKey::Agent {
        agent: AgentProvider::OpenSsh,
        fingerprint: format!("SHA256:{}", "a".repeat(43)),
    });
    export(&dir.path().join("servers"), &servers)?;
    let bytes = fs::read_to_string(&destination)?;
    for marker in [
        "private-path",
        "agent",
        "fingerprint",
        "SHA256:",
        "password",
        "key",
    ] {
        assert!(!bytes.contains(marker));
    }
    assert!(export(&destination, &[]).is_err());
    assert_eq!(fs::read_to_string(&destination)?, bytes);
    assert!(export(&config.with_extension("exe"), &servers).is_err());
    let parsed = preview(&destination, &[], "")?;
    for (item, mut original) in parsed.entries.iter().zip(servers) {
        original.server.profile.key = None;
        assert_eq!(*item, original.server);
    }
    fs::write(
        &destination,
        bytes.replace("\"format\": 1", "\"format\": 2"),
    )?;
    assert!(preview(&destination, &[], "").is_err());
    fs::write(
        &destination,
        bytes.replace("\"user\":", "\"password\": \"\", \"user\":"),
    )?;
    assert!(preview(&destination, &[], "").is_err());
    Ok(())
}

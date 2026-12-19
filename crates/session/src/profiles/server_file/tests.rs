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
    fs::write(&path, "\u{feff}\n\nHost db\n  ProxyJump other:0\n")?;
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
fn identity_review_is_per_alias_and_never_opens_or_saves_a_key() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    fs::write(
        &path,
        r#"
Host db
  IdentityFile "~/.ssh/a # b"
  IdentitiesOnly yes
Host api
  CertificateFile C:\keys\api-cert.pub
Host *
  IdentityFile %d/.ssh/default
  IdentitiesOnly no
"#,
    )?;
    let preview = preview(&path, &[], "ops")?;
    assert_eq!(
        preview.skipped_identity(0).as_deref(),
        Some(
            r#"CertificateFile "C:\keys\api-cert.pub", IdentityFile "%d/.ssh/default", IdentitiesOnly no"#
        )
    );
    assert_eq!(
        preview.skipped_identity(1).as_deref(),
        Some(r#"IdentityFile "~/.ssh/a # b", IdentityFile "%d/.ssh/default", IdentitiesOnly yes"#)
    );
    assert!(preview.skipped_identity(2).is_none());
    let crate::ServerChange::Import(rows) = preview.select(&[true, true]) else {
        panic!()
    };
    assert!(rows.iter().all(|row| row.profile.key.is_none()));
    for directive in [
        "IdentitiesOnly maybe",
        "IdentityFile a b",
        "CertificateFile a\u{202e}b",
    ] {
        assert!(config::parse(&format!("Host app\n{directive}"), "ops").is_err());
    }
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
        "ProxyJump %h",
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
fn proxyjump_resolves_aliases_overrides_and_nested_routes_before_import() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    fs::write(
        &path,
        r#"Host app
    HostName app.example
    User appuser
    ProxyJump ops@edge:2222,bridge
Host tools
    HostName tools.example
    ProxyJump bridge
Host bridge
    HostName int.example
    Port 2200
    ProxyJump ops@edge:2222
Host edge
    HostName gate.example
    Port 2201
    User another
    ProxyJump none
Host *
    User admin
"#,
    )?;
    let data = preview(&path, &[], "")?;
    assert_eq!(data.entries.len(), 4);
    let route = |s: &crate::Server| {
        s.options
            .via
            .iter()
            .map(crate::Hop::label)
            .collect::<Vec<_>>()
    };
    let expected = ["ops@[gate.example]:2222", "admin@[int.example]:2200"];
    assert_eq!(data.entries[0].profile.user, "appuser");
    assert_eq!(data.entries[0].profile.host, "app.example");
    assert_eq!(data.entries[0].profile.port, 22);
    assert_eq!(route(&data.entries[0]), expected);
    assert_eq!(route(&data.entries[1]), expected[..1]);
    assert!(data.entries[2].options.via.is_empty());
    assert_eq!(route(&data.entries[3]), expected);
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let (saved, _) = writer.edit(data.select(&[true, false, false, false]))?;
    assert_eq!(saved.saved.len(), 1);
    assert!(saved.recent.is_empty());
    assert_eq!(
        route(&Profiles::open(dir.path())?.saved[0].server),
        expected
    );
    assert_eq!(preview(&path, &saved.saved, "")?.skipped, 1);
    Ok(())
}

#[test]
fn proxyjump_defaults_use_the_gateway_account_and_allow_an_explicit_opt_out() -> Result<()> {
    let list = config::parse(
        "Host direct\nProxyJump none\nHost target\nUser other\nHost *\nProxyJump [2001:db8::1]:2201,gateway\nUser ops",
        "",
    );
    // A catch-all route also applies to an undeclared gateway, creating a cycle.
    assert!(list.is_err());
    let list = config::parse(
        "Host direct gateway\nProxyJump none\nHost target\nUser other\nHost *\nProxyJump gateway\nUser ops",
        "",
    )?;
    assert!(list[0].options.via.is_empty());
    assert!(list[1].options.via.is_empty());
    assert_eq!(list[2].options.via[0].label(), "ops@[gateway]:22");

    let list = config::parse(
        "Host target\nUser db\nProxyJump first@[2001:db8::1]:2201,192.0.2.1,gw,ops@last:23\nProxyJump none",
        "fallback",
    )?;
    let labels: Vec<_> = list[0].options.via.iter().map(crate::Hop::label).collect();
    assert_eq!(
        labels,
        [
            "first@[2001:db8::1]:2201",
            "fallback@[192.0.2.1]:22",
            "fallback@[gw]:22",
            "ops@[last]:23"
        ]
    );
    Ok(())
}

#[test]
fn invalid_jump_routes_report_the_directive_and_never_become_direct_logins() {
    for spec in [
        "gateway,",
        ",gateway",
        "@host",
        "user@",
        "a@b@c",
        "a::22",
        "[::1",
        "[::1]junk",
        "[wrong]:22",
        "gw:0",
        "gw:65536",
        "gw:+22",
        "gw:",
        "one two",
        "gw/%h",
        "$USER@host",
        "ssh://gw",
        "x;run",
        "gw,none",
        "a,b,c,d,e",
        "gw,other@GW",
        "target",
        "TARGET:22",
    ] {
        let text = format!("Host target\nUser db\nProxyJump {spec}\n");
        let err = config::parse(&text, "ops").unwrap_err();
        assert_eq!(
            err.to_string(),
            rusterm_i18n::server_config_line(3),
            "{spec}"
        );
    }
    for text in [
        "Host a\nProxyJump b\nHost b\nProxyJump a",
        "Host a\nProxyJump b,c\nHost c\nProxyJump d",
        "Host a\nProxyJump b\nHost b\nProxyJump c,d,e,f",
        "Host a\nHostName host\nProxyJump b\nHost b\nHostName HOST",
        "Host a\nProxyJump gate\nHost Gate\nHostName x\nHost GATE\nHostName y",
    ] {
        assert!(config::parse(text, "ops").is_err(), "{text}");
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

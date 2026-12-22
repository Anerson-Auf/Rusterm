use super::super::{LIMIT, export, preview};
use crate::Profiles;
use anyhow::Result;
use std::fs;

#[test]
fn electerm_address_prefixes_keep_the_explicit_port_and_reject_embedded_users() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("servers.json");
    fs::write(
        &path,
        r#"[
        {"host":"sftp://db.example","port":2022},
        {"host":"SSH://[2001:db8::1]/"},
        {"host":"sftp://user@host"},
        {"host":"sftp://host/folder"},
        {"host":"sftp://host:23"},
        {"host":"http://other"}
    ]"#,
    )?;
    let data = preview(&path, &[], "ops")?;
    assert_eq!((data.entries.len(), data.unsupported), (2, 4));
    assert_eq!(data.entries[0].profile.host, "db.example");
    assert_eq!(data.entries[0].profile.port, 2022);
    assert_eq!(data.entries[1].profile.host, "2001:db8::1");
    Ok(())
}

#[test]
fn local_database_replays_updates_deletions_and_legacy_groups() -> Result<()> {
    let root = tempfile::tempdir()?;
    let user = root.path().join("users/one");
    fs::create_dir_all(&user)?;
    let path = user.join("electerm.bookmarks.nedb");
    fs::write(
        &path,
        r#"{"$$indexCreated":{"fieldName":"title"}}
{"_id":"a","host":"old","username":"old"}
{"_id":"b","host":"gone","username":"old"}
{"_id":"a","id":"alias","host":"db.example","username":"ops","port":2222,"title":"Main","passwordEncrypted":true,"password":"omit","privateKey":"omit"}
{"_id":"b","$$deleted":true}
{"_id":"c","enableSsh":false,"host":"disabled"}
{"_id":"d","host":"db.example","username":"ops","port":2222,"title":"Main"}
{"$$indexRemoved":"title"}"#,
    )?;
    fs::write(
        user.join("electerm.bookmarkGroups.nedb"),
        r#"{"_id":"1","id":"g","title":"Old","bookmarkIds":["a"]}
{"_id":"1","id":"g","title":"Database","bookmarkIds":["a","d"]}"#,
    )?;
    assert_eq!(super::local::find(root.path())?, path);
    let data = preview(&path, &[], "")?;
    assert_eq!(
        (data.entries.len(), data.skipped, data.unsupported),
        (1, 1, 1)
    );
    let db = &data.entries[0];
    assert_eq!(db.folder, "Database");
    assert_eq!(db.profile.host, "db.example");
    assert_eq!(db.profile.port, 2222);
    assert!(db.profile.key.is_none());
    let mut writer = Profiles::open(root.path())?.writer.unwrap();
    let (saved, _) = writer.edit(data.select(&[true]))?;
    assert!(preview(&path, &saved.saved, "")?.entries.is_empty());
    assert!(saved.password_reference(saved.saved[0].id).is_none());
    assert!(saved.recent.is_empty());
    Ok(())
}

#[test]
fn local_accounts_are_never_combined_or_partially_loaded() -> Result<()> {
    let root = tempfile::tempdir()?;
    assert!(super::local::find(root.path()).is_err());
    for name in ["one", "two"] {
        let user = root.path().join("users").join(name);
        fs::create_dir_all(&user)?;
        let path = user.join("electerm.bookmarks.nedb");
        fs::write(&path, "{\"_id\":1,\"host\":\"a\"}\n{\"_id\":")?;
        assert!(preview(&path, &[], "ops").is_err());
    }
    assert!(super::local::find(root.path()).is_err());
    Ok(())
}

#[test]
fn nested_groups_survive_selective_import_without_credentials() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("electerm.json");
    fs::write(
        &path,
        r#"{
        "bookmarks": [
          {"id": 7, "type":"ssh", "title":"Main", "host":"db.example", "port":"2201",
           "username":"ops", "password":"omit-password", "privateKey":"omit-key",
           "privateKeyPath":"omit-path", "fingerprint":"omit-trust",
           "runScripts":[{"script":"omit-script"}], "sshTunnels":[{"title":"omit-tunnel"}]},
          {"id":"two","host":"[2001:db8::1]", "proxy":"", "connectionHoppings":[]},
          {"type":"telnet","host":"skip"}
        ],
        "bookmarkGroups": [
          {"id":"db","bookmarkIds":[7],"title":"Базы"},
          {"id":"prod","bookmarkGroupIds":["db"],"title":"Prod"}
        ],
        "settings":{"password":"omit-setting"}
    }"#,
    )?;
    let data = preview(&path, &[], " default ")?;
    assert_eq!(
        (data.entries.len(), data.unsupported, data.skipped),
        (2, 1, 0)
    );
    let db = &data.entries[0];
    assert_eq!(db.folder, "Prod/Базы");
    assert_eq!(db.name, "Main");
    assert_eq!(db.profile.user, "ops");
    assert_eq!(db.profile.port, 2201);
    assert!(db.profile.key.is_none());
    let other = &data.entries[1];
    assert_eq!(other.folder, "Electerm");
    assert_eq!(other.profile.host, "2001:db8::1");
    assert_eq!(other.profile.port, 22);
    assert_eq!(other.profile.user, "default");
    let mut writer = Profiles::open(dir.path())?.writer.unwrap();
    let (saved, _) = writer.edit(data.select(&[true, false]))?;
    assert_eq!(saved.saved.len(), 1);
    assert!(saved.recent.is_empty());
    assert!(saved.fingerprint(&saved.saved[0].server.profile).is_none());
    let out = dir.path().join("out.json");
    export(&out, &saved.saved)?;
    assert!(!fs::read_to_string(out)?.contains("omit-"));
    let next = preview(&path, &Profiles::open(dir.path())?.saved, "default")?;
    assert_eq!(
        (next.entries.len(), next.skipped, next.unsupported),
        (1, 1, 1)
    );
    Ok(())
}

#[test]
fn arrays_and_single_legacy_bookmarks_share_the_duplicate_check() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bookmarks.json");
    let row = r#"{"host":"db.example","user":"bob","port":2022}"#;
    fs::write(&path, format!("\u{feff} \n[{row},{row}]"))?;
    let data = preview(&path, &[], "")?;
    assert_eq!(data.skipped, 1);
    assert_eq!(data.entries[0].profile.port, 2022);
    assert_eq!(data.entries[0].profile.user, "bob");
    fs::write(&path, row)?;
    assert_eq!(data.entries, preview(&path, &[], "")?.entries);
    Ok(())
}

#[test]
fn never_downgrade_routed_or_non_ssh_bookmarks_to_direct_connections() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bookmarks.json");
    fs::write(
        &path,
        r#"[
        {"host":"db","enableSsh":false}, {"host":"db","connectionHoppings":[{"host":"hop"}]},
        {"host":"db","proxy":"socks5://proxy"}, {"host":"db","proxyCommand":"custom"},
        {"type":"rdp","host":"office"}, {"type":"serial","path":"COM1"},
        {"host":"db","port":65536}, {"host":"db","port":0}, {"host":"bad host"},
        {"host":"ssh://alice:pass@example.com"}, {"host":"x:2200"}
    ]"#,
    )?;
    let data = preview(&path, &[], "ops")?;
    assert!(data.entries.is_empty());
    assert_eq!((data.unsupported, data.skipped), (11, 0));
    fs::write(&path, r#"{"host":"db"}"#)?;
    assert_eq!(preview(&path, &[], "")?.unsupported, 1);
    Ok(())
}

#[test]
fn malformed_or_ambiguous_files_fail_before_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bookmarks.json");
    for invalid in [
        r#"{"format":2,"host":"db"}"#,
        r#"{"servers":null,"bookmarks":[{"host":"db"}]}"#,
        r#"{"bookmarks":[{"host":"db"}],"bookmarkGroups":[{"id":"a","title":"A","bookmarkGroupIds":["a"]}]}"#,
        r#"{"bookmarks":[{"host":"db"}],"bookmarkGroups":[{"id":"a","title":"../secrets"}]}"#,
        r#"[{"id":1,"host":"one"},{"id":1,"host":"two"}]"#,
        r#"[{"host":"db","password":"private-text","port":{}}]"#,
        "[]",
    ] {
        fs::write(&path, invalid)?;
        let error = preview(&path, &[], "ops").err().unwrap().to_string();
        assert!(!error.contains("private-text"));
    }
    fs::write(&path, format!("[{}]", vec!["{}"; LIMIT + 1].join(",")))?;
    assert_eq!(
        preview(&path, &[], "ops").err().unwrap().to_string(),
        rusterm_i18n::server_file_large()
    );
    Ok(())
}

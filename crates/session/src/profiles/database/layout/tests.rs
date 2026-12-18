use super::*;
use crate::{InputError, LoginKey, Profiles, Session};

fn example() -> Layout {
    let profile = Profile {
        host: "db.example".into(),
        port: 2222,
        user: "ops".into(),
        key: Some(LoginKey::File("private-path".into())),
    };
    Layout {
        tabs: vec![
            Tab::ssh(
                &profile,
                Some(91),
                View::Together,
                0.6,
                vec![crate::Hop {
                    host: "jump.example".into(),
                    port: 22,
                    user: "ops".into(),
                }],
                false,
            ),
            Tab::Local,
        ],
        pinned: 1,
        active: Some(1),
        groups: vec![Pane::Split {
            below: true,
            ratio: 0.35,
            first: Box::new(Pane::Tab(0)),
            second: Box::new(Pane::Tab(1)),
        }],
    }
}

#[test]
fn migration_preserves_pins_and_bad_layout_does_not_hide_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || Profiles::open_with_store(dir.path(), None);
    let account = Profile {
        host: "pinned".into(),
        port: 22,
        user: "user".into(),
        key: None,
    };
    {
        let mut writer = open()?.writer.unwrap();
        writer.trust(&account, "pinned-key")?;
        writer.remember_login(&account, "pinned-key", None)?;
        writer.db.execute_batch(
            "ALTER TABLE workspaces RENAME TO old_workspace;
             ALTER TABLE snippets RENAME TO newer_snippets;
             ALTER TABLE settings RENAME TO newer_settings;
             PRAGMA user_version=4",
        )?;
    }
    {
        let loaded = open()?;
        assert!(loaded.startup.is_none());
        let mut writer = loaded.writer.unwrap();
        writer.save_startup(Some(&example()))?;
        let bytes: Vec<u8> = writer
            .db
            .query_row("SELECT payload FROM workspaces", [], |row| row.get(0))?;
        let payload = String::from_utf8(bytes)?;
        for forbidden in [
            "private-path",
            "pinned-key",
            "password",
            "credential",
            "key",
            "command",
        ] {
            assert!(!payload.contains(forbidden));
        }
        let mut invalid = example();
        invalid.pinned = 3;
        assert!(writer.save_startup(Some(&invalid)).is_err());
    }
    {
        let loaded = open()?;
        assert_eq!(loaded.startup.unwrap()?, example());
        let writer = loaded.writer.unwrap();
        writer
            .db
            .execute("UPDATE workspaces SET payload=?1", [b"invalid".to_vec()])?;
    }
    {
        let mut loaded = open()?;
        assert!(loaded.startup.take().unwrap().is_err());
        assert_eq!(loaded.fingerprint(&account).as_deref(), Some("pinned-key"));
        assert_eq!(loaded.recent, [account]);
        loaded.writer.unwrap().save_startup(None)?;
    }
    assert!(open()?.startup.is_none());
    Ok(())
}

#[test]
fn reject_invalid_indices_duplicates_bad_ratios_and_unknown_fields() {
    let mut invalid = example();
    invalid.active = Some(2);
    assert!(invalid.check().is_err());
    invalid.active = None;
    invalid.tabs.extend((0..99).map(|_| Tab::Local));
    assert!(invalid.check().is_err());
    for (second, ratio) in [(0, 0.5), (2, 0.5), (1, 0.), (1, f32::NAN)] {
        let mut invalid = example();
        invalid.groups = vec![Pane::Split {
            below: false,
            ratio,
            first: Box::new(Pane::Tab(0)),
            second: Box::new(Pane::Tab(second)),
        }];
        assert!(invalid.check().is_err());
    }
    let mut extra = serde_json::to_value(example()).unwrap();
    extra["tabs"][0]["Ssh"]["command"] = "unexpected".into();
    assert!(serde_json::from_value::<Layout>(extra).is_err());
    let mut deep = example();
    let mut tree = Pane::Tab(0);
    for id in 1..=17 {
        deep.tabs.push(Tab::Local);
        tree = Pane::Split {
            below: false,
            ratio: 0.5,
            first: Box::new(tree),
            second: Box::new(Pane::Tab(id)),
        };
    }
    deep.groups = vec![tree];
    assert!(deep.check().is_err());
}

#[test]
fn sftp_only_tabs_round_trip_but_cannot_join_terminal_splits() {
    let old = serde_json::to_value(example()).unwrap();
    assert!(old["tabs"][0]["Ssh"].get("file_only").is_none());
    let mut layout = serde_json::from_value::<Layout>(old).unwrap();
    let Tab::Ssh { file_only, .. } = &mut layout.tabs[0] else {
        panic!()
    };
    assert!(!*file_only);
    *file_only = true;
    assert!(layout.check().is_err());
    layout.groups.clear();
    layout.check().unwrap();
    let data = serde_json::to_vec(&layout).unwrap();
    assert_eq!(serde_json::from_slice::<Layout>(&data).unwrap(), layout);
}

#[test]
fn restored_session_cannot_queue_input_or_file_jobs() {
    let session = Session::dormant();
    assert_ne!(session.id, Session::dormant().id);
    assert_eq!(session.write(b"hello".to_vec()), Err(InputError::Closed));
    assert!(session.files.is_closed());
    assert!(session.folders.is_closed());
}

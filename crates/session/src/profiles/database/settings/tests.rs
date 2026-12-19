use super::*;
use crate::{Profile, Profiles, appearance::Cursor};
use tr::Language;

#[test]
fn old_shortcuts_keep_custom_assignments_when_adding_local_terminal() {
    let mut map = Keys::default().map();
    map.remove("local");
    let keys = Keys::from_map(&map).unwrap();
    assert_eq!(keys.lookup("l"), Some(Binding::Local));
    map.insert("commands".into(), "l".into());
    let migrated = Keys::from_map(&map).unwrap();
    assert_eq!(migrated.lookup("l"), Some(Binding::Commands));
    assert_ne!(
        migrated.label(Binding::Local),
        migrated.label(Binding::Commands)
    );
    assert_eq!(Keys::from_map(&migrated.map()), Some(migrated));
    map.remove("new");
    assert!(Keys::from_map(&map).is_none());
}

fn example() -> Settings {
    let mut shortcuts = Keys::default();
    shortcuts.assign(Binding::Commands, "g").unwrap();
    Settings {
        language: Preference::Fixed(Language::English),
        shortcuts,
        appearance: Appearance {
            palette: Palette::from_values([1, 2, 3, 4, 5, 6]),
            typography: Typography {
                family: "Test Mono".into(),
                size: 17,
                gap: 3,
                cursor: Cursor::Underline,
            },
        },
    }
}

#[test]
fn export_is_a_complete_bounded_snapshot_without_profile_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("settings.json");
    let mut writer = Profiles::open(temp.path())?.writer.unwrap();
    let profile = Profile {
        host: "mail.example".into(),
        port: 22,
        user: "deploy".into(),
        key: None,
    };
    writer.trust(&profile, "private-pin")?;
    let settings = example();
    writer.save_settings(&settings)?;
    let saved = Profiles::open(temp.path())?;
    assert_eq!(saved.fingerprint(&profile).as_deref(), Some("private-pin"));
    let loaded = saved.settings.unwrap()?;
    assert_eq!(loaded, settings);
    loaded.export(&path)?;
    assert!(settings.export(&path).is_err());
    assert_eq!(Settings::import(&path)?, settings);
    let text = std::fs::read_to_string(&path)?;
    for s in ["mail.example", "private-pin", "deploy"] {
        assert!(!text.contains(s));
    }
    let mut bad = settings.clone();
    bad.appearance.typography.gap = 254;
    assert!(writer.save_settings(&bad).is_err());
    assert_eq!(Profiles::open(temp.path())?.settings.unwrap()?, settings);
    writer.db.execute("UPDATE settings SET payload=X'00'", [])?;
    let broken = Profiles::open(temp.path())?;
    assert!(broken.settings.as_ref().unwrap().is_err());
    assert_eq!(broken.fingerprint(&profile).as_deref(), Some("private-pin"));
    Ok(())
}

#[test]
fn no_partial_settings_or_ambiguous_bindings() -> Result<()> {
    let valid = String::from_utf8(example().encode()?)?;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("prefs");
    for invalid in [
        valid.replace("\"format\": 1", "\"format\": 2"),
        valid.replace("\"en\"", "\"other\""),
        valid.replace("\"text\": 3", "\"text\": 2"),
        valid.replace("\"size\": 17,", ""),
        valid.replace("\"g\"", "\"v\""),
        valid.replace("\"g\"", "\"k\""),
        valid.replace("\"g\"", "\"p\", \"commands\": \"g\""),
        valid.replace("Test Mono", "wrong\u{202e}name"),
        valid.replace("\"size\": 17", "\"file\": \"x\", \"size\": 17"),
        valid.replace("commands", "not-known"),
        valid.replace("\"format\"", "\"profiles\": [], \"format\""),
        format!("{valid}{}", " ".repeat(LIMIT)),
    ] {
        assert_ne!(invalid, valid);
        std::fs::write(&path, invalid)?;
        assert!(Settings::import(&path).is_err());
    }
    Ok(())
}

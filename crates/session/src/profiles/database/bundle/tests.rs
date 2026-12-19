use super::*;
use crate::{
    LoginKey, Profile, ServerChange,
    appearance::{Appearance, Palette},
    settings::{Keys, Settings},
};
fn example() -> Settings {
    Settings {
        language: Default::default(),
        appearance: Appearance {
            palette: Palette::from_values([1, 2, 3, 4, 5, 6]),
            typography: Default::default(),
        },
        shortcuts: Keys::default(),
    }
}

fn server() -> Server {
    Server {
        profile: Profile {
            host: "ops.example".into(),
            port: 22,
            user: "lin".into(),
            key: Some(LoginKey::File("private-file".into())),
        },
        name: "Ops".into(),
        folder: "Prod".into(),
        favorite: true,
        options: Default::default(),
        tags: vec!["west".into()],
        color: None,
    }
}

#[test]
fn transfer_review_hides_login_data_preserves_local_keys_and_rejects_stale_choices() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut origin = Profiles::open(&temp.path().join("a"))?.writer.unwrap();
    let mut destination = Profiles::open(&temp.path().join("b"))?.writer.unwrap();
    let source = example();
    let mut other = source.clone();
    other.language = tr::Preference::Fixed(tr::Language::Russian);
    let server = server();
    origin.trust(&server.profile, "secret-pin")?;
    origin.edit(ServerChange::Save(None, server.clone()))?;
    origin.save_startup(Some(&layout::Layout {
        tabs: vec![layout::Tab::ssh(
            &server.profile,
            Some(12),
            layout::View::Terminal,
            0.5,
            vec![],
            false,
        )],
        groups: vec![],
        active: Some(0),
        pinned: 0,
    }))?;
    let cmd = snippets::Draft {
        name: "Date".into(),
        group: "Maintenance".into(),
        body: "date -u".into(),
    };
    origin.snippets(snippets::Change::Write(None, cmd.clone()))?;
    let export = Bundle::default().review(origin.bundle(&source)?)?;
    assert_eq!(export.len(), 4);
    let path = temp.path().join("library.json");
    export.save(&[true, true, true, false], &path)?;
    assert!(export.save(&[true; 4], &path).is_err());
    let json = std::fs::read_to_string(&path)?;
    for token in [
        "private-file",
        "secret-pin",
        "date -u",
        "recent",
        "password",
        "known_hosts",
    ] {
        assert!(!json.contains(token));
    }
    let mut local = server.clone();
    local.favorite = false;
    local.profile.key = Some(LoginKey::File("local-file".into()));
    destination.edit(ServerChange::Save(None, local.clone()))?;
    let plan = destination.bundle(&other)?.review(Bundle::read(&path)?)?;
    assert_eq!(plan.len(), 3);
    assert!(plan.replaces(0) && !plan.replaces(1) && plan.replaces(2));
    destination.snippets(snippets::Change::Write(
        None,
        snippets::Draft {
            body: "date".into(),
            ..cmd.clone()
        },
    ))?;
    assert!(destination.apply_bundle(&other, &plan, &[true; 3]).is_err());
    let plan = destination
        .bundle(&other)?
        .review(Bundle::decode(&export.encode(&[true; 4])?)?)?;
    assert!(plan.replaces(3));
    let out = destination.apply_bundle(&other, &plan, &[false, true, true, true])?;
    assert!(out.settings.is_none());
    assert!(out.startup);
    assert_eq!(out.profiles.saved.len(), 1);
    assert_eq!(out.profiles.saved[0].server.profile.key, local.profile.key);
    assert!(out.profiles.saved[0].server.favorite);
    assert_eq!(out.snippets[0].draft, cmd);
    let updated = destination
        .bundle(&other)?
        .review(origin.bundle(&source)?)?;
    assert_eq!(updated.len(), 1);
    assert_eq!(
        destination
            .apply_bundle(&other, &updated, &[true])?
            .settings,
        Some(source)
    );
    Ok(())
}

#[test]
fn reject_login_fields_bad_templates_and_oversize_documents() {
    for raw in [
        r#"{"rusterm_library":1,"entries":[{"Server":{"host":"h","user":"u","port":22,"name":"x","folder":"","tags":[],"favorite":false,"key":"file"}}]}"#,
        r#"{"rusterm_library":1,"entries":[{"Snippet":{"name":"x","group":"","body":"bad\u0000"}}]}"#,
        r#"{"rusterm_library":1,"entries":[{"Startup":{"tabs":[{"Ssh":{"host":"h","user":"u","port":22,"server":45,"files":"Terminal","width":0.5}}],"pinned":0,"groups":[]}}]}"#,
    ] {
        assert!(Bundle::decode(raw.as_bytes()).is_err());
    }
    assert!(Bundle::decode(&vec![0; MAX_BYTES + 1]).is_err());
}

use super::{Filter, Index, Item};
use crate::workspace::{Profile, Profiles, Workspace};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, px, size, test::TestWindowExt,
};
use rusterm_session::{
    LoginKey, SavedServer, Server, ServerChange,
    credentials::{CredentialData, CredentialId, CredentialStore},
};
use std::{
    io,
    sync::{Arc, Mutex},
};

fn sample(n: usize) -> SavedServer {
    SavedServer {
        id: n as i64 + 1,
        server: Server {
            options: Default::default(),
            name: format!("Database {n:05}"),
            folder: if n % 2 == 0 { "Production/SQL" } else { "Lab" }.into(),
            tags: vec!["реплика".into()],
            favorite: n % 2 == 0,
            color: Some(0xebbd82),
            profile: Profile {
                host: format!("host-{n}"),
                user: "ops".into(),
                port: 22,
                key: None,
            },
        },
    }
}

#[gpui_kit::test]
fn electerm_bookmarks_require_review_and_do_not_start_sessions(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bookmarks.json");
    std::fs::write(
        &path,
        r#"[
        {"type":"ssh","host":"database","username":"deploy"},
        {"type":"ssh","host":"database","username":"deploy"},
        {"type":"rdp","host":"desktop"}
    ]"#,
    )
    .unwrap();
    let (_runtime, view, handle) = workspace(cx, Profiles::open(dir.path()).unwrap());
    for first in [true, false] {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            assert!(w.find("import-electerm").visible());
            w.click("import-servers", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            if first {
                assert!(view.read(cx).profiles.saved.is_empty());
                assert!(w.find(("import-server", 0usize)).visible());
                assert!(w.find_all(("import-server", 1usize)).is_empty());
                w.click("confirm-import", cx);
            } else {
                let app = view.read(cx);
                assert!(app.form.library.review.is_none());
                assert_eq!(app.profiles.saved.len(), 1);
                assert_eq!(app.profiles.saved[0].server.folder, "Electerm");
                assert!(w.find(("saved-server", 1usize)).visible());
                assert!(app.tabs.is_empty());
                assert!(app.profiles.recent.is_empty());
            }
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle, |_, w, _| w.remove_window())
        .unwrap();
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn export_passwords_require_opt_in_and_can_update_existing_rows(cx: &mut TestAppContext) {
    use rusterm_session::credentials::{CredentialData, CredentialId, CredentialStore};
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Vault(Mutex<usize>);
    impl CredentialStore for Vault {
        fn get(&self, _: CredentialId) -> std::io::Result<Option<CredentialData>> {
            panic!()
        }
        fn save(&self, _: CredentialId, _: &[u8]) -> std::io::Result<()> {
            *self.0.lock().unwrap() += 1;
            Ok(())
        }
        fn remove(&self, _: CredentialId) -> std::io::Result<()> {
            panic!()
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.json");
    std::fs::write(
        &path,
        r#"{"bookmarks":[{"host":"db","username":"ops","password":"sample-password"}]}"#,
    )
    .unwrap();
    let vault = Arc::new(Vault::default());
    let profiles = Profiles::open_with_store(dir.path(), Some(vault.clone())).unwrap();
    let (_runtime, view, handle) = workspace(cx, profiles);
    for existing in [false, true] {
        if existing {
            cx.simulate_window_resize(handle, size(px(580.), px(530.)));
        }
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            if existing {
                w.click("show-servers", cx);
                w.render_frame(cx);
            }
            w.click("import-servers", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            assert!(w.find("import-passwords").visible());
            if existing {
                assert!(w.find("import-passwords").bounds().right() <= px(580.));
                assert!(w.find("confirm-import").bounds().right() <= px(580.));
            }
            assert!(
                !w.find(("import-server", 0usize))
                    .label()
                    .unwrap()
                    .contains("sample-password")
            );
            assert_eq!(w.find("confirm-import").disabled() == Some(true), existing);
            if existing {
                w.click("import-passwords", cx);
                w.render_frame(cx);
                assert_ne!(w.find("confirm-import").disabled(), Some(true));
            }
            w.click("confirm-import", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(*vault.0.lock().unwrap(), usize::from(existing));
        cx.update_window(handle, |_, w, cx| {
            let app = view.read(cx);
            assert_eq!(app.profiles.saved.len(), 1);
            assert_eq!(app.profiles.password_reference(1).is_some(), existing);
            assert!(app.tabs.is_empty());
            if existing {
                w.remove_window();
            }
        })
        .unwrap();
    }
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn import_review_and_export_stay_local_until_confirmed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let json = dir.path().join("servers.json");
    let data: String = (0..5000)
        .map(|i| format!("Host db-{i:04}\n User ops\n IdentityFile ~/.ssh/db\n"))
        .collect();
    std::fs::write(&config, data).unwrap();
    let (_runtime, view, handle) = workspace(cx, Profiles::open(dir.path()).unwrap());
    for accept in [false, true] {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click("import-servers", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![config.clone()]));
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            assert!(view.read(cx).profiles.saved.is_empty());
            assert!(w.find(("import-server", 0usize)).visible());
            assert!(w.find_all(("import-server", 4900usize)).is_empty());
            assert!(
                w.find(("import-server", 0usize))
                    .label()
                    .unwrap()
                    .contains("IdentityFile")
            );
            if !accept {
                w.click("select-servers", cx);
                w.press("ctrl-f", cx);
                w.render_frame(cx);
                w.input("db-4900", cx);
                let review = view.read(cx).form.library.review.as_ref().unwrap();
                assert_eq!(review.search.read(cx).value(), "db-4900");
            }
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            if !accept {
                assert!(w.find(("import-server", 4900usize)).visible());
                assert!(w.find_all(("import-server", 0usize)).is_empty());
                w.click("select-servers", cx);
                w.render_frame(cx);
                let review = view.read(cx).form.library.review.as_ref().unwrap();
                assert_eq!(review.count, 1);
                w.press("escape", cx);
                assert!(view.read(cx).form.library.review.is_none());
                return;
            }
            w.click("select-servers", cx);
            w.render_frame(cx);
            w.click(("import-server", 1usize), cx);
            w.click("servers", cx);
            w.render_frame(cx);
            for _ in 0..15 {
                w.press("down", cx);
            }
            w.press("space", cx);
            w.render_frame(cx);
            assert!(w.find(("import-server", 16usize)).visible());
            w.click("confirm-import", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let saved = &view.read(cx).profiles.saved;
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].server.name, "db-0001");
        assert_eq!(saved[1].server.name, "db-0016");
        assert!(view.read(cx).profiles.recent.is_empty());
        assert!(view.read(cx).tabs.is_empty());
        w.click("export-servers", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!json.exists());
    cx.simulate_new_path_selection(|_| Some(json.clone()));
    cx.run_until_parked();
    let file = rusterm_session::server_file::preview(&json, &[], "").unwrap();
    assert_eq!(file.entries.len(), 2);
    assert_eq!(file.entries[1].profile.host, "db-0016");
    cx.update_window(handle, |_, w, _| w.remove_window())
        .unwrap();
    drop(view);
    cx.run_until_parked();
}

#[test]
fn folders_and_fuzzy_search_across_saved_fields() {
    let mut p = Profiles::default();
    p.saved = (0..100).map(sample).collect();
    let mut index = Index::new(&p);
    assert_eq!(
        index.rows,
        [
            Item::Folder("Lab".into(), 50),
            Item::Folder("Production".into(), 50)
        ]
    );
    index.folder = "Production".into();
    index.filter(&p, "");
    assert_eq!(index.rows, [Item::Folder("Production/SQL".into(), 50)]);
    index.folder = "Production/SQL".into();
    index.filter(&p, "");
    assert_eq!(index.rows.len(), 50);
    index.filter(&p, "db00071");
    assert_eq!(index.rows, [Item::Saved(71, 72)]);
    index.filter(&p, "РЕПЛИКА");
    assert_eq!(index.rows.len(), 100);
    index.filter = Filter::Favorites;
    index.filter(&p, "host-71");
    assert!(index.rows.is_empty());
    index.filter(&p, "host-72");
    assert_eq!(index.rows, [Item::Saved(72, 73)]);
    index.filter(&p, "prsql host-72");
    assert_eq!(index.rows, [Item::Saved(72, 73)]);
}

fn workspace(
    cx: &mut TestAppContext,
    profiles: Profiles,
) -> (tokio::runtime::Runtime, Entity<Workspace>, AnyWindowHandle) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::workspace::appearance::apply(crate::workspace::appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1140.), px(744.)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(profiles),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    (runtime, view.unwrap(), handle.into())
}

#[gpui_kit::test]
fn choose_certificate_after_the_key_and_clear_it_on_profile_change(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx, Profiles::default());
    let mut profile = sample(0).server.profile;
    let root = std::env::temp_dir();
    let key = root.join("id_ed25519");
    let certificate = root.join("id_ed25519-cert.pub");
    profile.key = Some(LoginKey::File(key.clone()));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.load_profile(&profile, w, cx));
        w.render_frame(cx);
        let key_row = w.find("key").bounds();
        let cert_row = w.find("certificate").bounds();
        assert_eq!(key_row.top(), cert_row.top());
        assert!(key_row.right() <= cert_row.left());
        w.click("pick-certificate", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![certificate.clone()]));
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        profile.key = Some(LoginKey::Certificate { key, certificate });
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), profile);
        view.update(cx, |v, cx| v.load_profile(&profile, w, cx));
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), profile);
        profile.key = None;
        view.update(cx, |v, cx| v.load_profile(&profile, w, cx));
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), profile);
        w.render_frame(cx);
        assert!(w.try_find("certificate").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn recent_result_keeps_its_address_when_another_login_finishes(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.recent.push(sample(7).server.profile);
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("previous", cx);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        w.input("host-7", cx);
        w.render_frame(cx);
        assert!(w.find(("command-recent", 0usize)).visible());
        view.update(cx, |v, cx| {
            let mut profiles = Profiles::default();
            profiles.recent = vec![sample(6).server.profile, sample(7).server.profile];
            v.show_profiles(profiles, cx);
            cx.notify();
        });
        w.render_frame(cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-7"));
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        assert!(view.read(cx).tabs.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn palette_filters_servers_and_opens_only_the_form(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.saved = (0..5000).map(sample).collect();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        w.input("реплика", cx);
        w.render_frame(cx);
        assert!(w.find(("command-server", 1usize)).visible());
        assert!(w.find_all(("command-server", 4901usize)).is_empty());
        let mounted = (1..=100usize)
            .filter(|id| !w.find_all(("command-server", *id)).is_empty())
            .count();
        assert!(mounted < 20, "mounted {mounted} rows");
        w.press("end", cx);
        w.press("up", cx);
        w.press("pagedown", cx);
        w.render_frame(cx);
        assert!(w.find(("command-server", 5000usize)).visible());
        view.update(cx, |v, cx| {
            let mut profiles = Profiles::default();
            profiles.saved = std::iter::once(sample(5000))
                .chain(v.profiles.saved.iter().cloned())
                .collect();
            v.show_profiles(profiles, cx);
            cx.notify();
        });
        w.render_frame(cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-4999"));
        let v = view.read(cx);
        assert!(v.commands.is_none());
        assert!(v.form.secret.read(cx).value().is_empty());
        assert!(v.tabs.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn thousands_of_servers_share_a_virtual_list_and_keyboard_selection(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.saved = (0..5000)
        .map(|i| {
            let mut item = sample(i);
            item.server.folder.clear();
            item
        })
        .collect();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find(("saved-server", 1usize)).visible());
        assert!(w.find_all(("saved-server", 4901usize)).is_empty());
        let mounted = (1..=100usize)
            .filter(|id| !w.find_all(("saved-server", *id)).is_empty())
            .count();
        assert!(mounted < 14, "mounted {mounted} rows");
        w.click("server-stars", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.library.index.rows.len(), 2500);
        w.click("server-search", cx);
        for _ in 0..15 {
            w.press("down", cx);
        }
        w.render_frame(cx);
        assert!(w.find(("saved-server", 31usize)).visible());
        assert!(w.find_all(("saved-server", 1usize)).is_empty());
        let before = view
            .read(cx)
            .form
            .library
            .scroll
            .0
            .borrow()
            .base_handle
            .offset()
            .y;
        view.update(cx, |this, cx| {
            let mut profiles = Profiles::default();
            let mut added = sample(5000);
            added.server.name = "AAA".into();
            added.server.folder.clear();
            profiles.saved = std::iter::once(added)
                .chain(this.profiles.saved.iter().cloned())
                .collect();
            this.show_profiles(profiles, cx);
            cx.notify();
        });
        w.render_frame(cx);
        let list = &view.read(cx).form.library;
        assert_eq!(list.cursor, 16);
        assert_eq!(
            list.scroll.0.borrow().base_handle.offset().y,
            before - px(super::ROW_HEIGHT)
        );
        assert!(w.find(("saved-server", 31usize)).visible());
        w.input("host-4998", cx);
        assert_eq!(
            view.read(cx).form.library.search.read(cx).value(),
            "host-4998"
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.library.index.rows.len(), 1);
        assert!(w.find(("saved-server", 4999usize)).visible());
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-4998"));
        assert!(view.read(cx).tabs.is_empty());
    })
    .unwrap();
    cx.simulate_window_resize(handle, size(px(580.), px(530.)));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find_all("server-search").is_empty());
        w.click("show-servers", cx);
        w.render_frame(cx);
        assert!(w.find("server-search").visible());
        assert!(w.find("server-recent").bounds().right() <= px(580.));
        w.click("server-all", cx);
        w.render_frame(cx);
        assert!(w.find(("saved-server", 5001usize)).visible());
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-0"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn servers_button_focuses_the_library_beside_the_navigation_rail(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.saved = (0..5).map(sample).collect();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.simulate_window_resize(handle, size(px(822.), px(610.)));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("show-servers").visible());
        w.click("local", cx);
        w.render_frame(cx);
        w.click("servers", cx);
        w.render_frame(cx);
        assert!(w.find("server-search").visible());
        w.input("host-3", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find(("saved-server", 4usize)).visible());
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-3"));
        assert_eq!(view.read(cx).tabs.len(), 1);
    })
    .unwrap();
}

#[cfg(windows)]
#[gpui_kit::test]
fn prompts_clear_the_manual_password_and_disable_account_actions(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx, Profiles::default());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("this entry belongs to another login", cx);
        w.click("remember-password", cx);
        assert!(view.read(cx).form.remember);
        w.click("login-interactive", cx);
        w.render_frame(cx);
        let form = &view.read(cx).form;
        assert!(form.secret.read(cx).value().is_empty());
        assert!(!form.remember);
        assert!(!form.account_password_allowed(cx));
        for id in [
            "remember-password",
            "use-account-password",
            "forget-account-password",
        ] {
            assert!(w.find_all(id).is_empty());
        }
        w.click("login-manual", cx);
        w.render_frame(cx);
        assert!(!view.read(cx).form.remember);
        assert!(w.find("remember-password").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn duplicating_a_tab_clears_the_previous_password_without_starting_ssh(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx, Profiles::default());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(crate::workspace::Target::Local, w, cx);
            v.current_mut().unwrap().profile = Some(sample(2).server.profile);
            v.switch(None, w, cx);
        });
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("old entry", cx);
        assert!(!view.read(cx).form.secret.read(cx).value().is_empty());
        w.right_click(("tab", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.within("popup-menu").click(1usize, cx);
        w.render_frame(cx);
        assert!(view.read(cx).active.is_none());
        assert_eq!(view.read(cx).tabs.len(), 1);
        assert_eq!(w.find("host").value(), Some("host-2"));
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn double_click_does_not_reuse_the_previous_password(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    let mut file = sample(0);
    file.server.profile.key = Some(LoginKey::File("key".into()));
    file.server.folder.clear();
    let mut password = sample(1);
    password.server.folder.clear();
    profiles.saved = vec![file, password].into();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("old entry", cx);
        w.double_click(("saved-server", 2usize), cx);
        w.render_frame(cx);
        assert!(view.read(cx).tabs.is_empty());
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        assert_eq!(w.find("host").value(), Some("host-1"));
        w.double_click(("saved-server", 1usize), cx);
        assert_eq!(view.read(cx).tabs.len(), 1);
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .profile
                .as_ref()
                .unwrap()
                .host,
            "host-0"
        );
    })
    .unwrap();
}

#[derive(Default)]
struct Vault(Mutex<Option<CredentialData>>);

impl CredentialStore for Vault {
    fn get(&self, _: CredentialId) -> io::Result<Option<CredentialData>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, _: CredentialId, data: &[u8]) -> io::Result<()> {
        *self.0.lock().unwrap() = Some(data.to_vec().into());
        Ok(())
    }
    fn remove(&self, _: CredentialId) -> io::Result<()> {
        self.0.lock().unwrap().take();
        Ok(())
    }
}

fn saved_password_profile() -> (tempfile::TempDir, Profiles, Profile) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let mut writer = Profiles::open_with_store(dir.path(), Some(vault))
        .unwrap()
        .writer
        .unwrap();
    let mut server = sample(0).server;
    server.folder.clear();
    let profile = server.profile.clone();
    writer.trust(&profile, "verified").unwrap();
    let (profiles, _) = writer.edit(ServerChange::Save(None, server)).unwrap();
    let save = profiles.save_on_login(1, &profile, "local sample").unwrap();
    let profiles = writer
        .remember_login(&profile, "verified", Some(save))
        .unwrap();
    (dir, profiles, profile)
}

#[gpui_kit::test]
fn hidden_ssh_survives_and_reconnects_without_replaying_input(cx: &mut TestAppContext) {
    use crate::workspace::tests::ssh::{first, hop, wait};
    use gpui_kit::{ClipboardItem, WindowVisibility};
    use std::time::Duration;

    let _language = crate::workspace::tests::lock_language();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(hop(None, 2));
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone())).unwrap();
    let mut writer = open().writer.unwrap();
    let mut server = sample(0).server;
    server.folder.clear();
    server.profile.host = "127.0.0.1".into();
    server.profile.port = port;
    server.options.keepalive = 1;
    writer.trust(&server.profile, &pin).unwrap();
    writer.edit(ServerChange::Save(None, server)).unwrap();
    drop(writer);

    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("local sample", cx);
        w.render_frame(cx);
        w.click("save-password", cx);
    })
    .unwrap();
    let ready = |v: &Workspace| v.current().is_some_and(|t| t.shell_ready() && !t.saving);
    wait(cx, &rt, &view, ready);
    let initial = cx.update(|cx| view.read(cx).current().unwrap().session.id);
    for text in ["first", "second"] {
        cx.simulate_window_visibility_change(handle, WindowVisibility::Hidden);
        cx.run_until_parked();
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(1150)).await });
        cx.simulate_window_visibility_change(handle, WindowVisibility::Visible);
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(view.read(cx).current().unwrap().session.id, initial);
            w.press("ctrl-shift-v", cx);
        })
        .unwrap();
        wait(cx, &rt, &view, |v| {
            v.current()
                .unwrap()
                .screen
                .runs(false)
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>()
                .contains(text)
        });
    }

    cx.update(|cx| {
        let tab = view.read(cx).current().unwrap();
        tab.session.write(b"disconnect".to_vec()).unwrap();
    });
    wait(cx, &rt, &view, |v| v.current().unwrap().state.closed());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let app = view.read(cx);
        let tab = app.current().unwrap();
        assert!(app.can_reconnect(tab));
        assert_eq!(tab.session.loss_detail(), Some(rusterm_i18n::lost_peer()));
        assert!(
            tab.error
                .as_deref()
                .unwrap()
                .contains(rusterm_i18n::lost_shell())
        );
        w.click("retry", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, ready);
    cx.update(|cx| {
        let app = view.read(cx);
        assert_eq!(app.tabs.len(), 1);
        let tab = app.current().unwrap();
        assert_ne!(tab.session.id, initial);
        assert!(tab.retry_login.is_some() && tab.retry_login == app.profiles.password_reference(1));
        assert_eq!(tab.session.input_stats().batches, 0);
        assert!(tab.error.is_none());
        tab.session.disconnect();
    });
}

#[gpui_kit::test]
fn recent_and_saved_share_only_the_matching_verified_password(cx: &mut TestAppContext) {
    let (_dir, profiles, profile) = saved_password_profile();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("server-recent", cx);
        w.render_frame(cx);
        w.click(("recent-host", 1usize), cx);
        w.render_frame(cx);
        assert!(w.find("use-password").visible());
        assert_eq!(view.read(cx).form.library.selected_id(), Some(1));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("copy-password").visible());
        assert_eq!(w.find("secret").role(), Some(gpui_kit::Role::PasswordInput));
        assert_eq!(w.find("secret").value(), None);
        w.within("secret").click("toggle-mask", cx);
        w.render_frame(cx);
        assert_eq!(w.find("secret").value(), None);
        w.within("secret").click("toggle-mask", cx);
        w.render_frame(cx);
        w.click("copy-password", cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
            Some("local sample")
        );
        w.click("override-password", cx);
        w.render_frame(cx);
        w.input("another", cx);
        w.render_frame(cx);
        assert!(w.find_all("use-password").is_empty());
        assert_eq!(
            view.read(cx).form.secret.read(cx).value().as_ref(),
            "another"
        );
        w.click("server-all", cx);
        w.render_frame(cx);
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_window_resize(handle, size(px(580.), px(530.)));
    cx.update_window(handle, |_, w, cx| {
        crate::workspace::appearance::apply(
            rusterm_session::appearance::Palette::from_values([
                0xf1f3f5, 0xffffff, 0x1c2936, 0x245d9c, 0xf9fafc, 0x182b3e,
            ]),
            cx,
        );
        w.render_frame(cx);
        assert!(w.find("copy-password").visible());
        let copy = w.find("copy-password").bounds();
        let clear = w.find("override-password").bounds();
        assert!(copy.right() <= clear.left() && clear.right() <= px(580.));
        assert!(copy.bottom() <= px(530.));
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        w.click("host", cx);
        w.input("other", cx);
        w.render_frame(cx);
        assert!(w.find_all("copy-password").is_empty());
        assert!(view.read(cx).form.autofill.is_none());
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
    })
    .unwrap();
    view.update(cx, |v, _| {
        assert_eq!(v.recent_server(&profile), Some(1));
        let mut other = profile.clone();
        other.port += 1;
        assert_eq!(v.recent_server(&other), None);
        other = profile.clone();
        other.user.push('x');
        assert_eq!(v.recent_server(&other), None);
        let mut rows = v.profiles.saved.to_vec();
        let mut duplicate = rows[0].clone();
        duplicate.id += 1;
        rows.push(duplicate);
        v.profiles.saved = rows.into();
        assert_eq!(v.recent_server(&profile), None);
    });
}

#[gpui_kit::test]
fn terminal_password_copy_requires_the_original_active_session(cx: &mut TestAppContext) {
    let (_dir, profiles, profile) = saved_password_profile();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(crate::workspace::Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.profile = Some(profile.clone());
            tab.state = rusterm_session::SessionState::Ready;
            tab.server_id = Some(1);
        });
        w.render_frame(cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
        w.press("shift-f10", cx);
    })
    .unwrap();
    for key in ["up", "enter"] {
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.press(key, cx);
        })
        .unwrap();
    }
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        assert_eq!(
            cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
            Some("local sample")
        );
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .pending_bytes,
            0
        );
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("new".into()));
        view.update(cx, |v, cx| {
            v.copy_terminal_password(w, cx);
            v.switch(None, w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
            Some("new")
        )
    });
}

#[gpui_kit::test]
fn password_save_is_explicit_and_forget_requires_confirmation(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    use crate::workspace::tests::ssh::{first, hop, wait};
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Vault::default());
    let open = || Profiles::open_with_store(dir.path(), Some(vault.clone())).unwrap();
    let mut server = sample(0).server;
    server.folder.clear();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = runtime.block_on(hop(None, 5));
    server.profile.host = "127.0.0.1".into();
    server.profile.port = port;
    let mut writer = open().writer.unwrap();
    writer.trust(&server.profile, &pin).unwrap();
    writer.edit(ServerChange::Save(None, server)).unwrap();
    drop(writer);
    let (view, handle) = first(cx, open(), &runtime);
    #[cfg(windows)]
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("remember-password").visible());
        assert!(w.find_all("save-password").is_empty());
        w.click("host", cx);
        w.input("127.0.0.1", cx);
        w.click("port", cx);
        w.press("ctrl-a", cx);
        w.input(&port.to_string(), cx);
        w.click("user", cx);
        w.input("ops", cx);
        w.click("secret", cx);
        w.input("manual sample", cx);
        w.render_frame(cx);
        w.click("remember-password", cx);
        w.render_frame(cx);
        assert!(view.read(cx).form.remember);
        w.click("connect", cx);
        assert!(view.read(cx).current().unwrap().save_password.is_some());
        assert!(vault.0.lock().unwrap().is_none());
        view.update(cx, |v, cx| v.remove(v.tabs[0].id, w, cx));
        w.render_frame(cx);
        assert!(!view.read(cx).form.remember);
        w.click("login-sftp", cx);
        w.render_frame(cx);
        assert!(w.find_all("remember-password").is_empty());
        w.click("use-account-password", cx);
        let tab = view.read(cx).current().unwrap();
        assert!(tab.file_only);
        assert!(tab.save_password.is_none());
        view.update(cx, |v, cx| v.remove(v.tabs[0].id, w, cx));
    })
    .unwrap();
    for (button, remember, ready) in [
        ("connect", false, false),
        ("save-password", true, false),
        ("save-password", true, true),
    ] {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click(("saved-server", 1usize), cx);
            w.render_frame(cx);
            w.click("secret", cx);
            w.input("local sample", cx);
            w.render_frame(cx);
            w.click(button, cx);
            assert!(view.read(cx).form.secret.read(cx).value().is_empty());
            assert!(vault.0.lock().unwrap().is_none());
            assert_eq!(view.read(cx).tabs[0].save_password.is_some(), remember);
        })
        .unwrap();
        if ready {
            wait(cx, &runtime, &view, |v| {
                v.current().is_some_and(|t| t.state.ready() && !t.saving)
            });
        }
        cx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| v.remove(v.tabs[0].id, w, cx))
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(vault.0.lock().unwrap().is_some(), ready);
    }
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
        assert!(w.find("use-password").visible());
        assert!(w.find_all("remember-password").is_empty());
        assert!(w.find_all("use-account-password").is_empty());
        assert!(
            w.find("forget-password").bounds().bottom() <= w.find("use-password").bounds().top()
        );
        w.click("host", cx);
        w.input("changed", cx);
        w.render_frame(cx);
        assert!(w.find_all("use-password").is_empty());
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
        w.click("use-password", cx);
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        assert!(view.read(cx).current().unwrap().save_password.is_none());
        view.update(cx, |v, cx| v.remove(v.tabs[0].id, w, cx));
        w.render_frame(cx);
        w.double_click(("saved-server", 1usize), cx);
        assert_eq!(view.read(cx).tabs.len(), 1);
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        view.update(cx, |v, cx| v.remove(v.tabs[0].id, w, cx));
    })
    .unwrap();
    for answer in [rusterm_i18n::cancel(), rusterm_i18n::forget_password()] {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click("forget-password", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(vault.0.lock().unwrap().is_some());
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
    }
    assert!(vault.0.lock().unwrap().is_none());
    assert!(open().password_reference(1).is_none());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("save-password").visible());
        w.click("secret", cx);
        w.input("login sample", cx);
        w.click("save-server", cx);
        w.render_frame(cx);
        assert!(w.find("remember-server-secret").visible());
        w.click("save-and-connect", cx);
        assert!(view.read(cx).tabs.is_empty());
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        let app = view.read(cx);
        assert_eq!(app.profiles.saved.len(), 1);
        assert!(app.current().unwrap().save_password.is_some());
        assert!(app.form.secret.read(cx).value().is_empty());
        assert!(vault.0.lock().unwrap().is_none());
        w.remove_window();
    })
    .unwrap();
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn session_options_follow_only_the_selected_saved_login(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    use crate::workspace::appearance;
    use rusterm_session::{DisconnectReason, ServerOptions, SessionState, appearance::Cursor};

    let tmp = tempfile::tempdir().unwrap();
    let (_runtime, view, handle) = workspace(cx, Profiles::open(tmp.path()).unwrap());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        for (field, text) in [("host", "mail.example"), ("user", "ops"), ("key", "id_rsa")] {
            w.click(field, cx);
            w.input(text, cx);
        }
        w.click("save-server", cx);
        w.render_frame(cx);
        w.click("server-options", cx);
        w.render_frame(cx);
        assert_eq!(w.find("server-keepalive").value(), Some("20"));
        w.click("server-keepalive", cx);
        w.press("ctrl-a", cx);
        w.input("65536", cx);
        w.click("commit-server", cx);
        w.render_frame(cx);
        assert_eq!(
            view.read(cx).form.error.as_deref(),
            Some(rusterm_i18n::invalid_keepalive())
        );
        assert!(view.read(cx).profiles.saved.is_empty());
        w.click("server-keepalive", cx);
        w.press("ctrl-a", cx);
        w.input("0", cx);
        w.click("server-tmux", cx);
        w.input("not valid", cx);
        w.click("commit-server", cx);
        w.render_frame(cx);
        assert_eq!(
            view.read(cx).form.error.as_deref(),
            Some(rusterm_i18n::tmux_invalid())
        );
        w.click("server-tmux", cx);
        w.press("ctrl-a", cx);
        w.input("mail_1", cx);
        w.click("server-font-custom", cx);
        w.render_frame(cx);
        w.click(("increase", 1usize), cx);
        w.click("cursor-beam", cx);
        w.click("server-font-default", cx);
        w.render_frame(cx);
        assert!(w.find_all("cursor-beam").is_empty());
        w.click("server-font-custom", cx);
        w.render_frame(cx);
        w.click("server-general", cx);
        w.render_frame(cx);
        w.click("commit-server", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let reopened = Profiles::open(tmp.path()).unwrap();
    let settings = &reopened.saved[0].server.options;
    assert_eq!(settings.keepalive, 0);
    assert_eq!(settings.tmux.as_ref().unwrap().name(), "mail_1");
    let font = settings.typography.as_ref().unwrap();
    assert_eq!((font.size, font.cursor), (17, Cursor::Beam));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.double_click(("saved-server", 1usize), cx);
        view.update(cx, |this, cx| {
            this.current_mut().unwrap().state = SessionState::Ready;
            cx.notify();
        });
        w.render_frame(cx);
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.options, *settings);
        assert_eq!(tab.server_id, Some(1));
        assert_eq!(appearance::typography(cx).size, 16);
        assert!(
            tab.screen
                .runs(true)
                .iter()
                .any(|r| r.style.cursor == Some(rusterm_terminal::CursorShape::Beam))
        );
        view.update(cx, |this, cx| {
            this.current_mut().unwrap().state = SessionState::Disconnected(DisconnectReason::User);
            cx.notify();
        });
        w.render_frame(cx);
        w.click("retry", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.library.selected, Some(1));
        w.click("host", cx);
        w.press("ctrl-a", cx);
        w.input("other.example", cx);
        w.click("connect", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).tabs.len(), 2);
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.server_id, None);
        assert_eq!(tab.options, ServerOptions::default());
        w.remove_window();
    })
    .unwrap();
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn editor_writes_only_saved_fields_and_requires_delete_confirmation(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (_runtime, view, handle) = workspace(cx, Profiles::open(tmp.path()).unwrap());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("host", cx);
        w.input("db.example", cx);
        w.click("user", cx);
        w.input("ops", cx);
        w.click("secret", cx);
        w.input("local-only", cx);
        w.click("save-server", cx);
        w.render_frame(cx);
        assert!(w.find_all("secret").is_empty());
        assert_eq!(w.find("server-name").value(), Some("ops@db.example"));
        assert!(w.find("save-and-connect").visible());
        w.click("server-folder", cx);
        w.input("Production/SQL", cx);
        w.click("server-tags", cx);
        w.input("nightly, reports", cx);
        w.click("server-favorite", cx);
        w.click(("server-color", 2usize), cx);
        w.click("commit-server", cx);
        assert!(view.read(cx).form.library.busy);
    })
    .unwrap();
    cx.run_until_parked();
    let reopened = Profiles::open(tmp.path()).unwrap();
    assert_eq!(reopened.saved.len(), 1);
    let s = &reopened.saved[0].server;
    assert_eq!(
        s.profile,
        Profile {
            host: "db.example".into(),
            port: 22,
            user: "ops".into(),
            key: None
        }
    );
    assert_eq!(s.color, Some(0x74c59a));
    assert!(s.favorite);
    assert_eq!(s.tags, ["nightly", "reports"]);
    assert_eq!(s.folder, "Production/SQL");
    assert!(reopened.recent.is_empty());
    assert!(reopened.fingerprint(&s.profile).is_none());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find(("saved-server", 1usize)).visible());
        w.click("server-up", cx);
        w.render_frame(cx);
        w.click("group-Production/SQL", cx);
        w.render_frame(cx);
        w.click(("saved-server", 1usize), cx);
        w.render_frame(cx);
        w.click("save-server", cx);
        w.render_frame(cx);
        assert!(w.find("copy-server").bounds().right() <= w.find("commit-server").bounds().left());
        w.click("copy-server", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(view.read(cx).profiles.saved.len(), 2);
        w.click("save-server", cx);
        w.render_frame(cx);
        w.click("remove-server", cx);
        w.render_frame(cx);
        w.click("cancel-removal", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).profiles.saved.len(), 2);
        w.click("remove-server", cx);
        w.render_frame(cx);
        w.click("confirm-removal", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        let saved = &view.read(cx).profiles.saved;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, 1);
        w.remove_window();
    })
    .unwrap();
    drop(view);
    cx.run_until_parked();
    drop(reopened);
    for entry in std::fs::read_dir(tmp.path()).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.windows(10).any(|s| s == b"local-only"));
    }
}

#[gpui_kit::test]
fn quick_search_limits_favorites_and_omits_duplicate_recent_logins(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.saved = (0..100).map(sample).collect();
    profiles.recent.push(sample(0).server.profile);
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        let v = view.read(cx);
        assert_eq!(v.matching_servers(""), [0, 2, 4, 6, 8]);
        assert_eq!(v.matching_servers("реплика").len(), 32);
        assert!(w.find(("command-server", 1usize)).visible());
        assert!(w.try_find(("command-recent", 0usize)).is_none());
        w.input("реплика", cx);
        w.press("end", cx);
        w.render_frame(cx);
        assert!(w.find(("command-server", 63usize)).visible());
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("host-62"));
        assert!(view.read(cx).tabs.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn command_palette_restores_saved_identity_without_connecting(cx: &mut TestAppContext) {
    let mut profiles = Profiles::default();
    profiles.saved = (0..100).map(sample).collect();
    let (_runtime, view, handle) = workspace(cx, profiles);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("not-saved", cx);
        w.press("ctrl-k", cx);
        w.input("РЕПЛИКА host-38", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("enter", cx);
        w.render_frame(cx);
        let v = view.read(cx);
        assert!(v.tabs.is_empty());
        assert_eq!(v.form.library.selected, Some(39));
        assert_eq!(w.find("host").value(), Some("host-38"));
        assert!(v.form.secret.read(cx).value().is_empty());
    })
    .unwrap();
}

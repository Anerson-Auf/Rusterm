use super::{Language, Picker, Preference, Profiles, Workspace, read_preference};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};

#[test]
fn legacy_language_is_bounded_and_separate_from_profiles() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("language");
    assert_eq!(read_preference(&path), None);
    for value in [
        Preference::Fixed(Language::English),
        Preference::Fixed(Language::Russian),
        Preference::System,
    ] {
        std::fs::write(&path, value.code())?;
        assert_eq!(read_preference(&path), Some(value));
    }
    std::fs::write(&path, b"en                       ")?;
    assert_eq!(read_preference(&path), None);
    std::fs::write(&path, [0xff])?;
    assert_eq!(read_preference(&path), None);
    assert!(!path.with_file_name("profiles.json").exists());
    Ok(())
}

#[gpui_kit::test]
fn language_changes_refresh_search_in_another_window(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    let dir = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (source, handle) =
        crate::workspace::tests::ssh::first(cx, Profiles::open(dir.path()).unwrap(), &rt);
    let choose = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click("language", cx);
            w.render_frame(cx);
            w.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    choose(cx, "lang-en");
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| v.new_window(false, w, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let peer = cx.update(|cx| source.read(cx).windows.others().pop().unwrap());
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        w.input("Оформление", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("command-query").visible());
    })
    .unwrap();

    choose(cx, "lang-ru");
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("command-query").value(), Some("Оформление"));
        assert_eq!(
            w.find("command-query").placeholder(),
            Some("Найти команду, вкладку или сервер")
        );
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("save-colors").visible());
        w.press("escape", cx);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        w.input("snippets", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        w.click("snippet-query", cx);
        w.input("журнал", cx);
    })
    .unwrap();
    choose(cx, "lang-en");
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find("snippet-query").placeholder(),
            Some("Find a name, group or command")
        );
        w.input("ы", cx);
        w.render_frame(cx);
        assert_eq!(w.find("snippet-query").value(), Some("журналы"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn language_switch_preserves_input_and_refreshes_open_views(cx: &mut TestAppContext) {
    use crate::workspace::appearance;
    let _language = crate::workspace::tests::lock_language();
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(530.)), |w, cx| {
        let picker = Picker::default();
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Profiles::open(dir.path()),
                picker,
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("host", cx);
        w.input("node-01.example", cx);
    })
    .unwrap();
    for (id, language, host, user, palette) in [
        (
            "lang-en",
            Language::English,
            "Server",
            "SSH username",
            "Graphite",
        ),
        (
            "lang-ru",
            Language::Russian,
            "Сервер",
            "Логин SSH",
            "Графит",
        ),
    ] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.click("language", cx);
            w.render_frame(cx);
            assert!(w.find("close-language").bounds().right() <= px(580.));
            w.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            Profiles::open(dir.path())
                .unwrap()
                .settings
                .unwrap()
                .unwrap()
                .language,
            Preference::Fixed(language)
        );
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(Language::current(), language);
            assert_eq!(&*gpui_kit::component::locale(), language.code());
            assert_eq!(w.find("host").label(), Some(host));
            assert_eq!(w.find("host").value(), Some("node-01.example"));
            w.click("equipment", cx);
            w.render_frame(cx);
            assert_eq!(w.find("equipment-user").label(), Some(user));
            assert_eq!(w.find("equipment-user").placeholder(), Some(user));
            w.press("escape", cx);
            w.click("colors", cx);
            w.render_frame(cx);
            assert_eq!(w.find(("preset", 0usize)).label(), Some(palette));
            w.press("escape", cx);
        })
        .unwrap();
    }
    let session_id = cx
        .update_window(handle.into(), |_, w, cx| {
            view.update(cx, |this, cx| {
                this.start(rusterm_session::Target::Local, w, cx);
                let tab = this.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.profile = Some(rusterm_session::Profile {
                    host: "node-01.example".into(),
                    port: 22,
                    user: "ops".into(),
                    key: None,
                });
                tab.files.layout = crate::workspace::files::Layout::Files;
                tab.files.loaded(rusterm_sftp_engine::Listing {
                    path: "/var/log".into(),
                    entries: vec![],
                    skipped: 0,
                });
                tab.session.id
            })
        })
        .unwrap();
    for (id, label, name) in [
        ("lang-en", "Back", "Folder name"),
        ("lang-ru", "Назад", "Имя папки"),
    ] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click("language", cx);
            w.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(w.find("local-back").label(), Some(label));
            assert_eq!(w.find("remote-back").label(), Some(label));
            let tab = view.read(cx).current().unwrap();
            assert_eq!(tab.session.id, session_id);
            assert_eq!(tab.files.list.as_ref().unwrap().path, "/var/log");
            w.click("mkdir", cx);
            w.render_frame(cx);
            assert_eq!(w.find("folder-name").placeholder(), Some(name));
            w.press("escape", cx);
        })
        .unwrap();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("new", cx);
        view.update(cx, |this, cx| {
            this.store = crate::workspace::store::Store::new(None, this.windows.clone(), cx);
        });
        w.click("language", cx);
        w.click("lang-en", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).language.error.is_some());
        assert_eq!(Language::current(), Language::Russian);
        assert_eq!(w.find("host").value(), Some("node-01.example"));
        w.press("escape", cx);
        assert!(!view.read(cx).language.open);
    })
    .unwrap();
}

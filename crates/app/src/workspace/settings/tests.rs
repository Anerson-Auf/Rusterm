use super::{
    Binding, Cursor, Hint, Keys, Language, Preference, Profiles, Settings, Workspace, appearance,
    init, language, load,
};
use gpui_kit::{AppContext, px, size};
use gpui_kit::{TestAppContext, base::Root, test::TestWindowExt};

#[gpui_kit::test]
fn import_previews_and_commits_all_settings_once(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("portable.json");
    let copy = temp.path().join("saved.json");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let before = Settings {
        language: Preference::Fixed(Language::English),
        appearance: appearance::default_palette().into(),
        shortcuts: Keys::default(),
    };
    let mut next = before.clone();
    next.language = Preference::Fixed(Language::Russian);
    next.shortcuts.assign(Binding::Commands, "g").unwrap();
    next.appearance.palette.accent = 0x9aca8a;
    next.appearance.typography.size = 21;
    next.appearance.typography.cursor = Cursor::Beam;
    next.export(&path).unwrap();
    let language = language::Picker::new(before.language);
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(before.clone(), cx);
    });
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(430.)), |w, cx| {
        let v = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Profiles::open(temp.path()),
                language,
                w,
                cx,
            )
        });
        view = Some(v.clone());
        Root::new(v, w, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("host", cx);
        w.input("typed.example", cx);
        w.press("ctrl-shift-p", cx);
        w.input("settings import", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("import-settings").visible());
    })
    .unwrap();
    for confirm in [false, true] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click("import-settings", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.find("apply-settings").bounds().right() <= px(580.));
            assert_eq!(view.read(cx).active_settings(cx), before);
            assert!(Profiles::open(temp.path()).unwrap().settings.is_none());
            if confirm {
                w.click("apply-settings", cx);
            } else {
                w.press("escape", cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(load(&Profiles::open(temp.path())), next);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(view.read(cx).active_settings(cx), next);
        assert_eq!(Language::current(), Language::Russian);
        assert_eq!(Binding::Commands.hint(cx), "Ctrl+Shift+G");
        w.click("export-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    assert_eq!(Settings::import(&copy).unwrap(), next);
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("escape", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("typed.example"));
        w.press("ctrl-shift-g", cx);
        assert!(view.read(cx).commands.is_some());
        w.press("escape", cx);
        assert!(view.read(cx).commands.is_none());
        w.press("ctrl-k", cx);
        assert!(view.read(cx).commands.is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_save_in_another_window_invalidates_an_older_preview(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (source, handle) =
        crate::workspace::tests::ssh::first(cx, Profiles::open(temp.path()).unwrap(), &runtime);
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| v.new_window(false, w, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let second = cx.update(|cx| source.read(cx).windows.others().pop().unwrap());
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| {
            let before = v.active_settings(cx);
            let mut next = before.clone();
            next.shortcuts.assign(Binding::Find, "g").unwrap();
            v.open_settings(w, cx);
            v.settings.as_mut().unwrap().pending = Some((before, next));
        });
    })
    .unwrap();
    cx.update_window(second.window, |_, w, cx| {
        w.render_frame(cx);
        w.click("colors", cx);
        w.render_frame(cx);
        w.click(("preset", 1usize), cx);
        w.render_frame(cx);
        w.click("save-colors", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = Profiles::open(temp.path())
        .unwrap()
        .settings
        .unwrap()
        .unwrap();
    assert_ne!(saved.appearance.palette, appearance::default_palette());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(source.read(cx).active_settings(cx), saved);
        w.click("apply-settings", cx);
        assert!(matches!(
            source.read(cx).settings.as_ref().unwrap().message,
            Some(Err(_))
        ));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        Profiles::open(temp.path())
            .unwrap()
            .settings
            .unwrap()
            .unwrap(),
        saved
    );
}

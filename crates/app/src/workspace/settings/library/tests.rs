use super::{
    Binding, Cursor, Keys, Language, Preference, Profiles, Settings, Workspace, appearance, init,
    language,
};
use gpui_kit::{AppContext, px, size};
use gpui_kit::{TestAppContext, base::Root, test::TestWindowExt};

#[gpui_kit::test]
fn library_shows_changes_before_install_and_exports_only_checked_items(cx: &mut TestAppContext) {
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
    let mut source = Profiles::open(&temp.path().join("source"))
        .unwrap()
        .writer
        .unwrap();
    source
        .snippets(rusterm_session::snippets::Change::Write(
            None,
            rusterm_session::snippets::Draft {
                name: "Date".into(),
                group: "Tools".into(),
                body: "date -u".into(),
            },
        ))
        .unwrap();
    let snapshot = source.bundle(&next).unwrap();
    rusterm_session::bundle::Bundle::default()
        .review(snapshot)
        .unwrap()
        .save(&[true, true], &path)
        .unwrap();
    let language = language::Picker::new(before.language);
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(before.clone(), cx);
    });
    let mut view = None;
    let handle = cx.open_window(size(px(860.), px(580.)), |w, cx| {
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
        w.click("library-dav", cx);
        w.render_frame(cx);
        w.input("http://invalid.example/lib.json", cx);
        w.click("dav-user", cx);
        w.input("local", cx);
        w.click("dav-pass", cx);
        w.input("sample", cx);
        w.render_frame(cx);
        assert_eq!(
            view.read(cx)
                .settings
                .as_ref()
                .unwrap()
                .dav
                .as_ref()
                .unwrap()
                .password
                .read(cx)
                .value()
                .len(),
            6
        );
        w.click("dav-write", cx);
        w.render_frame(cx);
        let r = view.read(cx).settings.as_ref().unwrap();
        assert!(matches!(r.message, Some(Err(_))));
        assert!(!r.busy && r.library.is_none());
        assert!(r.dav.as_ref().unwrap().password.read(cx).value().is_empty());
        w.press("escape", cx);
        w.render_frame(cx);
        w.click("library-import", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(view.read(cx).active_settings(cx), before);
        let r = view.read(cx).settings.as_ref().unwrap();
        assert!(r.library.is_some(), "{:?}", r.message);
        w.press("space", cx);
        assert!(
            view.read(cx)
                .settings
                .as_ref()
                .unwrap()
                .library
                .as_ref()
                .unwrap()
                .choices[0],
            "toggle"
        );
        w.render_frame(cx);
        w.click("library-apply", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let r = view.read(cx).settings.as_ref().unwrap();
        assert!(r.library.is_none(), "busy {} {:?}", r.busy, r.message);
        assert_eq!(view.read(cx).active_settings(cx), next);
        w.click("library-export", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("library-new", cx);
        w.render_frame(cx);
        w.click("library-apply", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    let data = std::fs::read_to_string(copy).unwrap();
    assert!(data.contains("Settings"));
    assert!(!data.contains("date -u"));
}

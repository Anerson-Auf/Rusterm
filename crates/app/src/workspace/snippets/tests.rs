use super::super::tests::ssh::{echo, first, wait};
use super::{Change, Draft, Page, Profile, Profiles, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};

fn idle(view: &Workspace) -> bool {
    view.snippets
        .as_ref()
        .is_some_and(|s| !s.busy && s.error.is_none() && matches!(s.page, Page::Browse))
}

#[gpui_kit::test]
fn edit_then_preview_expanded_text_before_pasting(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let profiles = Profiles::open_with_store(dir.path(), None).unwrap();
    let (port, pin) = rt.block_on(echo());
    let (view, handle) = first(cx, profiles, &rt);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "ops".into(),
                key: None,
            },
            secret: String::new(),
            pin: Some(pin),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        w.input("snippets", cx);
        w.press("enter", cx);
        assert!(view.read(cx).snippets.is_some());
    })
    .unwrap();
    wait(cx, &rt, &view, idle);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("new-snippet", cx);
        w.render_frame(cx);
        w.input("Service", cx);
        w.click("snippet-group", cx);
        w.input("Первая", cx);
        let Page::Edit { body, .. } = &view.read(cx).snippets.as_ref().unwrap().page else {
            panic!()
        };
        body.clone().update(cx, |field, cx| field.focus(w, cx));
        w.input("show {{host}} {{host}}", cx);
        w.click("save-snippet", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, idle);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let library = view.read(cx).snippets.as_ref().unwrap();
        let entry = library.selected().unwrap();
        assert_eq!(entry.draft.group, "Первая");
        assert_eq!(entry.draft.name, "Service");
        w.click("edit-snippet", cx);
        w.render_frame(cx);
        w.press("escape", cx);
        w.render_frame(cx);
        w.click("preview-snippet", cx);
        w.render_frame(cx);
        assert!(w.find(("snippet-parameter", 0usize)).visible());
        w.input("bad value", cx);
        w.click("expand-snippet", cx);
        assert!(view.read(cx).snippets.as_ref().unwrap().error.is_some());
        w.press("escape", cx);
        w.render_frame(cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.input("loopback", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_some());
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .batches,
            0
        );
        w.click("paste-confirm", cx);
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
            .contains("show loopback loopback")
    });
    cx.update(|cx| view.read(cx).current().unwrap().session.disconnect());
    let mut writer = Profiles::open_with_store(dir.path(), None)
        .unwrap()
        .writer
        .unwrap();
    let saved = writer.snippets(Change::Load).unwrap();
    assert_eq!(saved[0].draft.body, "show {{host}} {{host}}");
}

#[gpui_kit::test]
fn browse_without_a_tab_and_confirm_deletion(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut profiles = Profiles::open_with_store(dir.path(), None).unwrap();
    let writer = profiles.writer.as_mut().unwrap();
    for i in 1..=100 {
        writer
            .snippets(Change::Write(
                None,
                Draft {
                    name: format!("Service {i:03}"),
                    group: "Network".to_owned(),
                    body: "status".into(),
                },
            ))
            .unwrap();
    }
    let (view, handle) = first(cx, profiles, &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.open_snippets(w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, idle);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let mounted = (1..=100usize)
            .filter(|i| !w.find_all(("snippet", *i)).is_empty())
            .count();
        assert!((1..20).contains(&mounted), "mounted {mounted} rows");
        w.press("end", cx);
        w.render_frame(cx);
        assert!(w.find(("snippet", 100usize)).visible());
        w.press("enter", cx);
        assert!(view.read(cx).paste.is_none());
        w.input("work 042", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let library = view.read(cx).snippets.as_ref().unwrap();
        assert_eq!(library.rows.len(), 1);
        assert_eq!(library.selected().unwrap().version.id, 42);
        w.click("delete-snippet", cx);
        w.render_frame(cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).snippets.as_ref().unwrap().items.len(), 100);
        w.click("delete-snippet", cx);
        w.render_frame(cx);
        w.click("confirm-snippet-delete", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, idle);
    cx.update_window(handle, |_, w, cx| {
        assert_eq!(view.read(cx).snippets.as_ref().unwrap().items.len(), 99);
        w.render_frame(cx);
        w.press("escape", cx);
        assert!(view.read(cx).snippets.is_none());
    })
    .unwrap();
}

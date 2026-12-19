use super::{Change, Layout, Owner, Profile, Profiles, Target, Workspace};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{
    AppContext, ScrollStrategy, SharedString, TestAppContext, px, size, test::TestWindowExt,
};

#[gpui_kit::test]
fn bookmarks_open_by_keyboard_and_keep_local_and_remote_paths_apart(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, key) = rt.block_on(serve(None, 1, Some(Disk::new(false))));
    let profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "ops".into(),
        key: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let open = || Profiles::open_with_store(dir.path(), None).unwrap();
    let owner = Owner::remote(&profile, &[], &key);
    let mut writer = open().writer.unwrap();
    writer.trust(&profile, &key).unwrap();
    for i in 0..120 {
        writer
            .bookmarks(owner.clone(), Change::Add(format!("/logs/{i:03}")))
            .unwrap();
    }
    drop(writer);
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(
                Target::Ssh {
                    profile,
                    secret: String::new(),
                    pin: Some(key),
                },
                w,
                cx,
            );
            v.current_mut().unwrap().files.local.path = Some(dir.path().into());
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.shell_ready() && !t.saving)
    });
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.set_layout(Layout::Files, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().unwrap().files.list.is_some()
    });
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click(id, cx);
        })
        .unwrap()
    };
    let loaded = |v: &Workspace| {
        v.current()
            .unwrap()
            .files
            .bookmarks
            .as_ref()
            .is_some_and(|p| p.pending.is_none() && p.error.is_none())
    };
    click(cx, "local-bookmarks");
    wait(cx, &rt, &view, loaded);
    click(cx, "bookmark-current");
    wait(cx, &rt, &view, loaded);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        assert_eq!(
            files.bookmarks.as_ref().unwrap().entries,
            [dir.path().to_str().unwrap()]
        );
        w.press("escape", cx);
    })
    .unwrap();
    cx.simulate_window_resize(handle, size(px(580.), px(600.)));
    click(cx, "remote-bookmarks");
    wait(cx, &rt, &view, loaded);
    click(cx, "bookmark-current");
    wait(cx, &rt, &view, loaded);
    let last = SharedString::from("bookmark-/logs/119");
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        let panel = files.bookmarks.as_ref().unwrap();
        assert_eq!(panel.entries.len(), 121);
        assert_eq!(panel.entries[panel.cursor], "/logs/000");
        assert!(w.try_find(last.clone()).is_none());
        panel.scroll.scroll_to_item(120, ScrollStrategy::Bottom);
        w.render_frame(cx);
        assert!(w.find(last).visible());
        w.press("up", cx);
        w.press("down", cx);
        w.render_frame(cx);
        assert!(w.find("bookmark-/logs/000").visible());
        w.press("enter", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        let files = &v.current().unwrap().files;
        files.path() == "/logs/000" && !files.busy()
    });
    click(cx, "remote-bookmarks");
    wait(cx, &rt, &view, loaded);
    click(cx, "bookmark-current");
    wait(cx, &rt, &view, loaded);
    cx.update(|cx| {
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.files.local.path.as_deref(), Some(dir.path()));
        assert_eq!(tab.files.path(), "/logs/000");
        let list = &tab.files.bookmarks.as_ref().unwrap().entries;
        assert_eq!(list.len(), 120);
        assert_eq!(list[1], "/logs/001");
        tab.session.disconnect();
    });
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

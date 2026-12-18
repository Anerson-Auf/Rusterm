use super::super::{
    Layout, Listing, Navigation, Profile, Profiles, SessionState, Target, Workspace, tests::init,
};
use super::{Side, ancestors, leaf};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};

#[test]
fn remote_ancestors_do_not_use_windows_path_rules() {
    let path = "/srv/новая папка/день/1";
    assert_eq!(leaf(Side::Remote, path), "1");
    assert_eq!(
        ancestors(Side::Remote, path).collect::<Vec<_>>(),
        ["/srv/новая папка/день", "/srv/новая папка", "/srv", "/"]
    );
    assert_eq!(ancestors(Side::Remote, "/").count(), 0);
    assert_eq!(ancestors(Side::Remote, "folder").count(), 0);
    assert_eq!(ancestors(Side::Remote, "/etc\n/test").count(), 0);
}

#[cfg(windows)]
#[test]
fn drive_root_is_the_last_local_ancestor() {
    assert_eq!(
        ancestors(Side::Local, r"D:\Build\релиз 3\bin").collect::<Vec<_>>(),
        [r"D:\Build\релиз 3", r"D:\Build", r"D:\"]
    );
    assert_eq!(ancestors(Side::Local, r"\\server\share\dir").count(), 0);
}

#[gpui_kit::test]
fn jumps_record_one_visit_and_keep_the_other_pane(cx: &mut TestAppContext) {
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1140.), px(690.)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(Profiles::default()),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    let view = view.unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let local = root.join("src").join("workspace").join("files");
    let (tx, jobs) = gpui_kit::base::async_util::unbounded();
    let start = "/opt/релизы/2026/bin";
    let listing = |path: &str| Listing {
        path: path.into(),
        entries: vec![],
        skipped: 0,
    };
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |this, cx| {
            this.start(Target::Local, w, cx);
            let tab = this.current_mut().unwrap();
            tab.state = SessionState::Ready;
            tab.profile = Some(Profile {
                host: "node-01".into(),
                user: "ops".into(),
                port: 22,
                key: None,
            });
            tab.session.files = tx;
            tab.files.layout = Layout::Files;
            tab.files.local.path = Some(local.clone());
            tab.files.loaded(listing("/opt"));
            tab.files.loaded(listing(start));
        });
        w.render_frame(cx);
        w.click(("remote-crumb", "/opt".len()), cx);
        view.update(cx, |this, cx| {
            let f = &mut this.current_mut().unwrap().files;
            assert_eq!(jobs.try_recv().unwrap().directory, "/opt");
            assert_eq!(f.displayed().unwrap().path, "/opt");
            assert_eq!(f.path(), start);
            f.loaded(listing("/opt"));
            assert_eq!(f.history.target(Navigation::Back).unwrap(), start);
            cx.notify();
        });
        w.render_frame(cx);
        w.click("remote-back", cx);
        view.update(cx, |this, cx| {
            let f = &mut this.current_mut().unwrap().files;
            assert_eq!(jobs.try_recv().unwrap().directory, start);
            assert_eq!(f.displayed().unwrap().path, start);
            f.loaded(listing(start));
            assert_eq!(f.history.target(Navigation::Forward).unwrap(), "/opt");
            cx.notify();
        });
        w.render_frame(cx);
        w.click("local-path", cx);
        w.click(("local-ancestor", root.to_str().unwrap().len()), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_window_resize(handle.into(), size(px(580.), px(480.)));
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        assert_eq!(files.local.path.as_deref(), Some(root));
        assert_eq!(files.local.history.target(Navigation::Back), Some(&local));
        assert_eq!(files.path(), start);
        assert!(w.find("remote-path").bounds().size.width >= px(48.));
        assert!(w.find("refresh").bounds().right() <= px(580.));
        w.click("remote-path", cx);
        assert_eq!(w.find("location-input").value(), Some(start));
        w.click(("remote-ancestor", 1usize), cx);
        let files = &view.read(cx).current().unwrap().files;
        assert_eq!(jobs.try_recv().unwrap().directory, "/");
        assert!(files.pending.is_some());
        assert!(files.location.is_none());
        let deep = "/x".repeat(1_000);
        view.update(cx, |this, cx| {
            this.current_mut().unwrap().files.loaded(listing(&deep));
            cx.notify();
        });
        w.render_frame(cx);
        w.click("remote-path", cx);
        let near = ("remote-ancestor", deep.len() - 2);
        let root = ("remote-ancestor", 1usize);
        assert!(w.find(near).visible());
        assert!(w.find_all(root).is_empty());
        w.scroll(
            near,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-30_000.))),
            cx,
        );
        assert!(w.find(root).visible());
        assert!(w.find_all(near).is_empty());
        w.press("escape", cx);
        assert!(!view.read(cx).current().unwrap().files.editing());
    })
    .unwrap();
}

use super::{Layout, Listing, Profile, Profiles, SessionState, Side, Target, Workspace};
use crate::workspace::files::tests::init;
use gpui_kit::{
    AppContext, SharedString, TestAppContext, base::Root, px, size, test::TestWindowExt,
};

#[gpui_kit::test]
fn overview_scrolls_between_queues_without_restarting_transfers(cx: &mut TestAppContext) {
    init(cx);
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(500.)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                rt.handle().clone(),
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
    let (tx, jobs) = gpui_kit::base::async_util::unbounded();
    cx.update_window(handle.into(), |_, w, cx| {
        let (first, last) = view.update(cx, |v, cx| {
            for (i, count) in [1000, 2].into_iter().enumerate() {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.session.files = tx.clone();
                tab.state = SessionState::Ready;
                tab.profile = Some(Profile {
                    host: format!("server-{i}"),
                    port: 22,
                    user: "ops".into(),
                    key: None,
                });
                tab.files.layout = Layout::Files;
                tab.files.local.path = Some("D:\\Releases".into());
                tab.files.loaded(Listing {
                    path: "/var".into(),
                    entries: vec![],
                    skipped: 0,
                });
                tab.files.selected_remote = (0..count).map(|n| format!("log-{n:03}")).collect();
                tab.start_copy(Side::Remote, None, None);
            }
            (
                SharedString::from(format!("queue-{}-log-000", v.tabs[0].session.id.0)),
                SharedString::from(format!("queue-{}-log-001", v.tabs[1].session.id.0)),
            )
        });
        w.render_frame(cx);
        w.click("show-transfers", cx);
        w.render_frame(cx);
        assert!(w.find(first.clone()).visible());
        assert!(w.find_all(last.clone()).is_empty());
        w.press("end", cx);
        w.render_frame(cx);
        assert!(w.find(last).visible());
        assert!(w.find_all(first.clone()).is_empty());
        w.press("enter", cx);
        w.render_frame(cx);
        view.update(cx, |v, _| {
            assert_eq!(v.active, Some(v.tabs[1].id));
            assert!(v.overview.is_none());
        });
        w.click("show-transfers", cx);
        w.render_frame(cx);
        w.press("escape", cx);
        w.render_frame(cx);
        view.update(cx, |v, _| {
            assert_eq!(v.active, Some(v.tabs[1].id));
            assert!(v.overview.is_none());
        });
        w.click("show-transfers", cx);
        w.render_frame(cx);
        w.click(first, cx);
        w.render_frame(cx);
        view.update(cx, |v, _| {
            assert_eq!(v.active, Some(v.tabs[0].id));
            assert!(v.overview.is_none());
            assert_eq!(v.tabs[0].files.remaining(), 999);
        });
        assert!(!jobs.try_recv().unwrap().cancel.is_cancelled());
        assert!(!jobs.try_recv().unwrap().cancel.is_cancelled());
        assert!(jobs.try_recv().is_err());
    })
    .unwrap();
}

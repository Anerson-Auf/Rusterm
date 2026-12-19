use super::{Profile, Profiles, SessionState, Target, Workspace, appearance, files};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, point, px, size,
    test::TestWindowExt,
};
use rusterm_session::layout;
use std::path::Path;

fn window(
    cx: &mut TestAppContext,
    root: &Path,
    runtime: &tokio::runtime::Runtime,
) -> (Entity<Workspace>, AnyWindowHandle) {
    let profiles = Profiles::open_with_store(root, None).unwrap();
    let mut entity = None;
    let handle = cx.open_window(size(px(1140.), px(744.)), |w, cx| {
        let view = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(profiles),
                Default::default(),
                w,
                cx,
            )
        });
        entity = Some(view.clone());
        Root::new(view, w, cx)
    });
    (entity.unwrap(), handle.into())
}

#[gpui_kit::test]
fn startup_preserves_split_ratios_after_pinning_and_never_opens_sessions(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (first, handle) = window(cx, dir.path(), &runtime);
    let expected = cx
        .update_window(handle, |_, w, cx| {
            first.update(cx, |v, cx| {
                for _ in 0..3 {
                    v.start(Target::Local, w, cx);
                    let t = v.current_mut().unwrap();
                    t.state = SessionState::Ready;
                }
                let t = v.current_mut().unwrap();
                t.profile = Some(Profile {
                    host: "node.example".into(),
                    port: 2222,
                    user: "ops".into(),
                    key: Some(rusterm_session::LoginKey::File("private".into())),
                });
                t.server_id = Some(99);
                t.screen.feed(b"unsaved-output");
                v.file_layout.set_split(0.65);
                let layout = v.capture_layout().unwrap();
                assert!(matches!(layout.tabs[2], layout::Tab::Ssh { width, .. } if width == 0.65));
                let t = v.current_mut().unwrap();
                t.files.restored_split = Some(0.6);
                let layout = v.capture_layout().unwrap();
                assert!(matches!(layout.tabs[2], layout::Tab::Ssh { width, .. } if width == 0.6));
                v.current_mut().unwrap().restore_files = Some((files::Layout::Together, 0.65));
            });
            w.render_frame(cx);
            w.click(("tab", 0usize), cx);
            w.click("split-right", cx);
            w.click(("tab", 1usize), cx);
            w.render_frame(cx);
            let divider = w.find(("pane-divider", 0usize)).bounds().center();
            w.drag(divider, point(divider.x - px(90.), divider.y), cx);
            w.click("split-below", cx);
            w.click(("tab", 2usize), cx);
            w.press("ctrl-shift-d", cx);
            w.press("ctrl-shift-p", cx);
            w.input("save layout", cx);
            w.press("enter", cx);
            w.render_frame(cx);
            w.click("confirm-layout", cx);
            first.read(cx).capture_layout().unwrap()
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, _, cx| assert!(first.read(cx).startup.present))
        .unwrap();
    assert_eq!(expected.active, Some(0));
    assert_eq!(expected.pinned, 1);
    assert!(matches!(expected.groups[0],layout::Pane::Split{ratio,..} if ratio<0.49));
    let (reopened, handle) = window(cx, dir.path(), &runtime);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let v = reopened.read(cx);
        assert_eq!(v.manager.active(), 0);
        assert!(!v.has_sessions());
        assert_eq!(v.tabs.len(), 3);
        assert_eq!(v.active, Some(0));
        assert!(
            v.tabs
                .iter()
                .all(|tab| matches!(tab.state, SessionState::Restored))
        );
        assert!(v.tabs[0].profile.as_ref().unwrap().key.is_none());
        assert_eq!(v.tabs[0].server_id, None);
        assert_eq!(
            v.tabs[0].restore_files,
            Some((files::Layout::Together, 0.65))
        );
        assert!(v.tabs[0].files.list.is_none());
        let again = v.capture_layout().unwrap();
        assert_eq!(again.groups, expected.groups);
        assert_eq!(again.pinned, 1);
        assert!(
            w.find(("terminal", 1usize)).bounds().right()
                <= w.find(("terminal", 2usize)).bounds().left()
        );
        assert!(
            w.find(("terminal", 2usize)).bounds().bottom()
                <= w.find(("terminal", 0usize)).bounds().top()
        );
        w.click("retry", cx);
        w.render_frame(cx);
        assert_eq!(w.find("host").value(), Some("node.example"));
        assert_eq!(reopened.read(cx).manager.active(), 0);
        w.press("ctrl-shift-p", cx);
        w.input("forget layout", cx);
        w.press("enter", cx);
        w.click("dismiss-layout", cx);
        assert!(reopened.read(cx).startup.present);
        w.press("ctrl-shift-p", cx);
        w.input("forget layout", cx);
        w.press("enter", cx);
        w.click("confirm-layout", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        Profiles::open_with_store(dir.path(), None)
            .unwrap()
            .startup
            .is_none()
    );
    cx.update_window(handle, |_, _, cx| {
        assert_eq!(reopened.read(cx).tabs.len(), 3)
    })
    .unwrap();
}

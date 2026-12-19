use super::{FileAction, Layout, Profile, Profiles, Target, Workspace};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{AppContext, SharedString, TestAppContext, test::TestWindowExt};

fn settled(v: &Workspace) -> bool {
    v.current()
        .and_then(|t| t.files.draft.as_ref())
        .and_then(|d| d.properties.as_ref())
        .is_some_and(|s| s.request.is_none())
}

#[gpui_kit::test]
fn permissions_preview_and_verify_handles_without_following_replacements(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let disk = Disk::new(false);
    disk.0
        .lock()
        .unwrap()
        .files
        .insert("/dir".into(), (vec![], 0o40750));
    let (port, key) = rt.block_on(serve(None, 1, Some(disk.clone())));
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(
                Target::Ssh {
                    profile: Profile {
                        host: "127.0.0.1".into(),
                        port,
                        user: "ops".into(),
                        key: None,
                    },
                    secret: String::new(),
                    pin: Some(key),
                },
                w,
                cx,
            )
        })
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.shell_ready())
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            let tab = v.current_mut().unwrap();
            tab.files.layout = Layout::Files;
            tab.request(".".into(), FileAction::List);
            cx.notify();
        })
    });
    wait(cx, &rt, &view, |v| {
        v.current().unwrap().files.list.is_some()
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let id = view.read(cx).current().unwrap().session.id.0;
        w.right_click(SharedString::from(format!("{id}-remote-app.txt")), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.within("popup-menu").click(4usize, cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    let toggle = |cx: &mut TestAppContext, mask: usize| {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(w.find("apply-permissions").disabled(), Some(true));
            w.click(("permission", mask), cx);
            w.render_frame(cx);
            assert_ne!(w.find("apply-permissions").disabled(), Some(true));
        })
        .unwrap()
    };
    toggle(cx, 4);
    cx.update_window(handle, |_, w, cx| {
        let state = view
            .read(cx)
            .current()
            .unwrap()
            .files
            .draft
            .as_ref()
            .unwrap()
            .properties
            .as_ref()
            .unwrap();
        let original = state.original.unwrap();
        assert_eq!(
            (original.uid, original.gid, original.mode, state.bits),
            (Some(20), Some(30), 0o640, 0o644)
        );
        assert_eq!(disk.0.lock().unwrap().files["/app.txt"].1, 0o100640);
        w.click("apply-permissions", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    assert_eq!(
        disk.0.lock().unwrap().files["/app.txt"],
        (b"first\r\n".to_vec(), 0o100644)
    );
    toggle(cx, 2);
    disk.0.lock().unwrap().files.get_mut("/app.txt").unwrap().1 = 0o120777;
    cx.update_window(handle, |_, w, cx| w.click("apply-permissions", cx))
        .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let state = view
            .read(cx)
            .current()
            .unwrap()
            .files
            .draft
            .as_ref()
            .unwrap()
            .properties
            .as_ref()
            .unwrap();
        assert!(state.error.is_some() && state.original.is_none());
        assert_eq!(disk.0.lock().unwrap().files["/app.txt"].1, 0o120777);
        w.click("close-properties", cx);
        w.render_frame(cx);
        w.click(("remote-actions", 0usize), cx);
        w.render_frame(cx);
        w.click("properties", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    toggle(cx, 1);
    cx.update_window(handle, |_, w, cx| w.click("apply-permissions", cx))
        .unwrap();
    wait(cx, &rt, &view, settled);
    assert_eq!(disk.0.lock().unwrap().files["/dir"].1, 0o40751);
    cx.update(|cx| {
        let tab = view.read(cx).current().unwrap();
        assert!(
            tab.files
                .draft
                .as_ref()
                .unwrap()
                .properties
                .as_ref()
                .unwrap()
                .saved
        );
        tab.session.disconnect();
    });
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

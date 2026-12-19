use super::super::{Listing, Profile, Profiles, Target};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{AppContext, SharedString, TestAppContext, px, size, test::TestWindowExt};

#[gpui_kit::test]
fn choose_a_live_destination_then_copy_only_on_confirmation(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dest = Disk::default();
    dest.0
        .lock()
        .unwrap()
        .files
        .insert("/other.txt".into(), (vec![7], 0o100640));
    let source = Disk::new(false);
    {
        let mut disk = source.0.lock().unwrap();
        disk.files.insert("/other.txt".into(), (vec![8], 0o100640));
        disk.files.insert("/second.txt".into(), (vec![9], 0o100640));
    }
    let (view, handle) = first(cx, Profiles::default(), &rt);
    let dir = tempfile::tempdir().unwrap();
    for disk in [&dest, &source] {
        let (port, pin) = rt.block_on(serve(None, 1, Some(disk.clone())));
        cx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.form.file_only = true;
                v.start(
                    Target::Ssh {
                        profile: Profile {
                            host: "127.0.0.1".into(),
                            port,
                            user: "ops".into(),
                            key: None,
                        },
                        pin: Some(pin),
                        secret: "sample".into(),
                    },
                    w,
                    cx,
                );
                v.current_mut().unwrap().files.local.path = Some(dir.path().into());
            });
        })
        .unwrap();
        wait(cx, &rt, &view, |v| {
            v.current()
                .is_some_and(|t| t.state.ready() && t.files.list.is_some() && !t.files.busy())
        });
    }
    cx.simulate_window_resize(handle, size(px(920.), px(580.)));
    view.update(cx, |v, _| {
        let files = &mut v.current_mut().unwrap().files;
        files.conflict = rusterm_sftp_engine::Conflict::Skip;
        files.selected_remote = ["app.txt", "other.txt", "second.txt"]
            .map(String::from)
            .into();
    });
    let open = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, w, cx| {
            let id = view.read(cx).current().unwrap().session.id.0;
            w.render_frame(cx);
            w.right_click(SharedString::from(format!("{id}-remote-app.txt")), cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.within("popup-menu").click(3usize, cx);
            w.render_frame(cx);
            assert!(w.find("relay-source").visible());
            assert!(w.find(("relay-destination", 0usize)).visible());
        })
        .unwrap();
    };
    open(cx);
    cx.update_window(handle, |_, w, cx| {
        w.press("down", cx);
        w.render_frame(cx);
        assert!(w.find("relay-path").visible());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find_all("relay-source").is_empty());
    })
    .unwrap();
    open(cx);
    cx.update_window(handle, |_, w, cx| {
        w.click(("relay-destination", 0usize), cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            let original = v.tabs[0].files.list.replace(std::sync::Arc::new(Listing {
                path: "/other".into(),
                entries: vec![],
                skipped: 0,
            }));
            assert!(v.finish_relay(true, w, cx));
            assert!(!v.current().unwrap().files.transferring());
            v.tabs[0].files.list = original;
        });
    })
    .unwrap();
    assert!(!dest.0.lock().unwrap().files.contains_key("/app.txt"));
    open(cx);
    cx.update_window(handle, |_, w, cx| {
        w.click(("relay-destination", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find("relay-to").visible());
        let review = view
            .read(cx)
            .current()
            .unwrap()
            .files
            .relay
            .as_ref()
            .unwrap();
        assert_eq!(review.items.len(), 3);
        assert!(review.conflicts.contains("other.txt"));
        assert!(w.find(("relay-item", 1usize)).visible());
        assert!(!dest.0.lock().unwrap().files.contains_key("/app.txt"));
        w.click("confirm-relay", cx);
        assert!(view.read(cx).current().unwrap().files.transferring());
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        !v.tabs[1].files.busy()
            && v.tabs[0]
                .files
                .list
                .as_ref()
                .is_some_and(|l| l.entries.iter().any(|e| e.name == "app.txt"))
    });
    let out = dest.0.lock().unwrap();
    assert_eq!(out.files.len(), 3);
    assert_eq!(out.files["/second.txt"].0, vec![9]);
    assert_eq!(out.files["/other.txt"].0, vec![7]);
    assert_eq!(out.files["/app.txt"], (b"first\r\n".to_vec(), 0o100600));
    assert_eq!(out.shells, 0);
    assert_eq!(source.0.lock().unwrap().files["/app.txt"].1, 0o100640);
}

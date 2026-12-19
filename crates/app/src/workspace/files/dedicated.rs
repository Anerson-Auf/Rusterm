use super::{Layout, Profile, Profiles, SessionState, Target};
use crate::workspace::tests::ssh::{echo, first, serve, text::Disk, wait};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use rusterm_session::{Failure, InputError, layout};

fn profile(port: u16) -> Profile {
    Profile {
        host: "127.0.0.1".into(),
        port,
        user: "ops".into(),
        key: None,
    }
}

#[gpui_kit::test]
fn separate_transfer_uses_a_fresh_login_without_starting_another_shell(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let disk = Disk::new(false);
    let (port, pin) = rt.block_on(serve(None, 2, Some(disk.clone())));
    let dir = tempfile::tempdir().unwrap();
    let open = || Profiles::open_with_store(dir.path(), None).unwrap();
    let account = profile(port);
    open().writer.unwrap().trust(&account, &pin).unwrap();
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(
                Target::Ssh {
                    profile: account.clone(),
                    pin: Some(pin),
                    secret: "sample".into(),
                },
                w,
                cx,
            )
        })
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.shell_ready() && !t.saving)
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("dedicated", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).form.file_only);
        assert_eq!(view.read(cx).manager.active(), 1);
        assert_eq!(w.find("host").value(), Some("127.0.0.1"));
        assert!(w.find("secret").visible());
        w.click("connect", cx);
        view.update(cx, |v, _| {
            assert_eq!(v.tabs.len(), 2);
            v.tabs[1].files.local.path = Some(dir.path().into());
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current()
            .is_some_and(|t| t.state.ready() && t.files.list.is_some())
    });
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let v = view.read(cx);
        let t = v.current().unwrap();
        assert_eq!(t.files.layout, Layout::Files);
        assert!(t.file_only && !t.shell_ready());
        assert!(!v.can_pair(v.tabs[0].id));
        assert!(v.neighbor().is_none());
        assert_eq!(t.files.list.as_ref().unwrap().entries[0].name, "app.txt");
        assert_eq!(t.session.write(vec![13]), Err(InputError::Closed));
        let host_key = v.tabs[0].session.verified_fingerprint().unwrap();
        assert_eq!(t.session.verified_fingerprint(), Some(host_key));
        assert!(t.session.monitor_linux().is_none());
        assert!(t.session.gateway().is_none());
        assert!(
            w.find("status-connection")
                .label()
                .unwrap()
                .contains("SFTP")
        );
        for hidden in [
            "status-grid",
            "together",
            "terminal-only",
            "terminal-find",
            "split-right",
            "split-terminal",
        ] {
            assert!(w.find_all(hidden).is_empty(), "{hidden}");
        }
        let saved = v.capture_layout().unwrap();
        assert!(matches!(
            saved.tabs[1],
            layout::Tab::Ssh {
                file_only: true,
                ..
            }
        ));
        w.press("ctrl-shift-e", cx);
        assert!(view.read(cx).pair.is_none());
        w.press("escape", cx);
        assert_eq!(view.read(cx).current().unwrap().files.layout, Layout::Files);
        w.right_click(("tab", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.within("popup-menu").click(1usize, cx);
        w.render_frame(cx);
        assert!(view.read(cx).active.is_none());
        assert!(view.read(cx).form.file_only);
        assert_eq!(view.read(cx).manager.active(), 2);
        w.click(("tab", 1usize), cx);
        view.read(cx).tabs[1].session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.current().unwrap().state.closed());
    cx.update_window(handle, |_, w, cx| {
        let v = view.read(cx);
        assert!(v.tabs[0].shell_ready());
        assert_eq!(v.manager.active(), 1);
        w.render_frame(cx);
        w.click("retry", cx);
        assert!(view.read(cx).form.file_only);
        view.read(cx).tabs[0].session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
    let counts = disk.0.lock().unwrap();
    assert_eq!((counts.ptys, counts.shells), (1, 1));
    assert_eq!(counts.empty_password, [false, true]);
}

#[gpui_kit::test]
fn missing_sftp_is_reported_without_opening_a_shell(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
    let dir = tempfile::tempdir().unwrap();
    let open = || Profiles::open_with_store(dir.path(), None).unwrap();
    let account = profile(port);
    open().writer.unwrap().trust(&account, &pin).unwrap();
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.load_profile(&account, w, cx));
        w.render_frame(cx);
        w.click("login-sftp", cx);
        w.render_frame(cx);
        w.click("connect", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.closed())
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(
            matches!(&v.current().unwrap().state, SessionState::Failed(e) if e.kind==Failure::Sftp)
        );
        assert!(v.profiles.recent.is_empty());
        assert!(v.profiles.equipment_pin(&account).is_none());
    });
}

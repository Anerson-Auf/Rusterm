use super::{Layout, Profile, Profiles, Target, Workspace};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn shell_reports_drive_only_the_opted_in_remote_pane(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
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
    open().writer.unwrap().trust(&profile, &key).unwrap();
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
    let report = |cx: &mut TestAppContext, uri: &str| {
        cx.update(|cx| {
            view.read(cx)
                .current()
                .unwrap()
                .session
                .write(format!("\x1b]7;file://{uri}\x07").into_bytes())
                .unwrap()
        });
    };
    report(cx, "127.0.0.1/var/log");
    wait(cx, &rt, &view, |v| {
        v.current().unwrap().files.has_terminal_path()
    });
    cx.update_window(handle, |_, w, cx| {
        let files = &view.read(cx).current().unwrap().files;
        assert!(files.list.is_none() && !files.following());
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("osc7", cx);
        w.press("enter", cx);
    })
    .unwrap();
    let at = |v: &Workspace, path: &str| {
        let files = &v.current().unwrap().files;
        files.path() == path && !files.busy()
    };
    wait(cx, &rt, &view, |v| at(v, "/var/log"));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            view.read(cx).current().unwrap().files.layout,
            Layout::Together
        );
        w.click("follow-terminal", cx);
        assert!(view.read(cx).current().unwrap().files.following());
    })
    .unwrap();
    report(cx, "127.0.0.1/a%20b");
    wait(cx, &rt, &view, |v| at(v, "/a b"));
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("remote-back", cx);
        assert!(!view.read(cx).current().unwrap().files.following());
    })
    .unwrap();
    wait(cx, &rt, &view, |v| at(v, "/var/log"));
    report(cx, "127.0.0.1/srv");
    wait(cx, &rt, &view, |v| {
        v.current().unwrap().files.terminal.path.as_deref() == Some("/srv")
    });
    cx.update_window(handle, |_, w, cx| {
        assert!(at(view.read(cx), "/var/log"));
        w.render_frame(cx);
        w.click("follow-terminal", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| at(v, "/srv"));
    report(cx, "inner/home");
    wait(cx, &rt, &view, |v| {
        !v.current().unwrap().files.has_terminal_path()
    });
    cx.update(|cx| {
        let tab = view.read(cx).current().unwrap();
        assert!(!tab.files.following());
        assert_eq!(tab.files.path(), "/srv");
        assert_eq!(tab.files.local.path.as_deref(), Some(dir.path()));
        tab.session.disconnect();
    });
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

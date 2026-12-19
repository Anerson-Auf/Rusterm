use crate::workspace::{
    Profile, Profiles, Target,
    tests::ssh::{echo, first, wait},
};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn rejected_channel_leaves_no_download_or_terminal_input(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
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
                    pin: Some(pin),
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
    for protocol in ["zmodem", "trzsz"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local.bin");
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.press("ctrl-shift-p", cx);
            w.input(protocol, cx);
            w.press("enter", cx);
            w.render_frame(cx);
            w.click("modem-download", cx);
            w.render_frame(cx);
            w.click("modem-path", cx);
            w.input("/tmp/log.bin", cx);
            w.click("modem-file", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click("modem-send", cx);
        })
        .unwrap();
        wait(cx, &rt, &view, |v| {
            v.modem
                .as_ref()
                .is_some_and(|d| d.state == Some(super::Status::Failed))
        });
        assert!(!path.exists());
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.click("modem-back", cx);
            let t = view.read(cx).current().unwrap();
            assert_eq!(t.session.input_stats().batches, 0);
            assert!(t.shell_ready());
        })
        .unwrap();
    }
}

use crate::workspace::{
    Profile, Profiles, Target,
    tests::ssh::{echo, first, wait},
};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn record_only_confirmed_output_stop_and_export(cx: &mut TestAppContext) {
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
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.txt");
    for save in [true, false] {
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.press("ctrl-shift-p", cx);
            w.input("record output", cx);
            w.press("enter", cx);
            w.render_frame(cx);
            assert!(matches!(
                view.read(cx)
                    .current()
                    .unwrap()
                    .capture
                    .as_ref()
                    .unwrap()
                    .stage,
                super::Stage::Confirm
            ));
            w.click("record-begin", cx);
            view.read(cx)
                .current()
                .unwrap()
                .session
                .write(b"hello".to_vec())
                .unwrap();
        })
        .unwrap();
        wait(cx, &rt, &view, |v| {
            v.current()
                .unwrap()
                .capture
                .as_ref()
                .is_some_and(|c| c.data.bytes() >= 5)
        });
        if save {
            cx.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                w.click("record-stop", cx);
                w.render_frame(cx);
                w.click("record-save", cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.simulate_new_path_selection(|_| Some(path.clone()));
            cx.run_until_parked();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        } else {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(901));
            cx.run_until_parked();
        }
        cx.update(|cx| assert!(view.read(cx).current().unwrap().capture.is_none()));
    }
}

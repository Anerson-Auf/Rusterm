use super::{Matcher, Phase, parse};
use crate::workspace::{
    Profile, Profiles, Target,
    tests::ssh::{echo, first, wait},
};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[test]
fn rejects_hidden_input_and_limits_steps() {
    for bad in [
        r#"[]"#,
        r#"[{"command":"one\ntwo","wait_for":"ok"}]"#,
        r#"[{"command":"one","wait_for":""}]"#,
        r#"[{"command":"one","wait_for":"ok","timeout_seconds":0}]"#,
        r#"[{"command":"one","wait_for":"ok","auto":true}]"#,
    ] {
        assert!(parse(bad.as_bytes()).is_none());
    }
    let mut m = Matcher::new("ababд");
    assert!(!m.feed(b"ababab\xd0"));
    assert!(m.feed(b"\xb4"));
}

#[gpui_kit::test]
fn steps_wait_for_output_and_never_advance_without_a_click(cx: &mut TestAppContext) {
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
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("terminal-find", cx);
        w.render_frame(cx);
        w.input("first", cx);
        w.click("watch-start", cx);
        let tab = view.read(cx).current().unwrap();
        assert!(!tab.watch.as_ref().unwrap().hit);
        assert_eq!(tab.session.input_stats().batches, 0);
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("steps.json");
    std::fs::write(&path,r#"[{"command":"first","wait_for":"first"},{"command":"second","wait_for":"missing","timeout_seconds":1},{"command":"third","wait_for":"third"}]"#).unwrap();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("steps json", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    wait(cx, &rt, &view, |v| v.current().unwrap().steps.is_some());
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.session.input_stats().batches, 0);
        w.click("step-send", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current()
            .unwrap()
            .steps
            .as_ref()
            .is_some_and(|s| s.index == 1)
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.session.input_stats().batches, 1);
        assert!(tab.watch.as_ref().unwrap().hit);
        w.click("watch-show", cx);
        w.render_frame(cx);
        assert_eq!(w.find("terminal-query").value(), Some("first"));
        w.click("close-find", cx);
        w.render_frame(cx);
        w.click("watch-again", cx);
        assert!(!view.read(cx).current().unwrap().watch.as_ref().unwrap().hit);
        w.render_frame(cx);
        w.click("watch-stop", cx);
        assert!(view.read(cx).current().unwrap().watch.is_none());
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .batches,
            1
        );
        w.click("step-send", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current()
            .unwrap()
            .steps
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::TimedOut))
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("step-send").is_none());
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .batches,
            2
        );
        w.click("step-cancel", cx);
        assert!(view.read(cx).current().unwrap().steps.is_none());
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
}

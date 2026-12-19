use super::super::{
    Profile, Profiles, Target,
    tests::ssh::{echo, first, wait},
};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use rusterm_session::{Failure, LoginKey, SessionState};

fn login(cx: &mut TestAppContext, user: &str, interactive: bool) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = runtime.block_on(echo());
    let dir = tempfile::tempdir().unwrap();
    let mut profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: user.into(),
        key: None,
    };
    let mut profiles = Profiles::open_with_store(dir.path(), None).unwrap();
    let mut writer = profiles.writer.take().unwrap();
    profiles = writer.trust(&profile, &pin).unwrap();
    profiles.writer = Some(writer);
    let (view, handle) = first(cx, profiles, &runtime);
    cx.simulate_window_resize(handle, size(px(580.), px(670.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.load_profile(&profile, w, cx));
        w.render_frame(cx);
        w.click("secret", cx);
        w.input("test-input", cx);
        if interactive {
            w.click("login-interactive", cx);
            w.render_frame(cx);
            assert!(w.try_find("secret").is_none() && w.try_find("key").is_none());
            profile.key = Some(LoginKey::Interactive {
                keyboard_interactive: true,
            });
        }
        w.click("connect", cx);
    })
    .unwrap();
    wait(cx, &runtime, &view, |v| {
        v.current().is_some_and(|t| t.challenge.is_some())
    });
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    let first_id = cx
        .update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            let id = view
                .read(cx)
                .current()
                .unwrap()
                .challenge
                .as_ref()
                .unwrap()
                .id;
            assert!(w.try_find(("answer", 0usize)).is_none());
            assert!(w.find("login-continue").visible());
            w.click("login-continue", cx);
            id
        })
        .unwrap();
    wait(cx, &runtime, &view, |v| {
        v.current().is_some_and(|t| t.challenge.is_some())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        view.update(cx, |v, cx| v.answer(first_id, true, w, cx));
        let form = view.read(cx).current().unwrap().challenge.as_ref().unwrap();
        assert_ne!(form.id, first_id);
        assert_eq!(form.fields.len(), 2);
        assert!(
            !form.fields[0]
                .read(cx)
                .context_menu_capabilities()
                .is_masked()
        );
        assert!(
            form.fields[1]
                .read(cx)
                .context_menu_capabilities()
                .is_masked()
        );
        assert!(form.fields.iter().all(|f| f.read(cx).value().is_empty()));
        assert!(w.find("login-continue").bounds().right() <= px(580.));
        w.press("ctrl-shift-p", cx);
        assert!(view.read(cx).commands.is_none());
        w.input("test-account", cx);
        assert!(
            view.read(cx)
                .current()
                .unwrap()
                .challenge
                .as_ref()
                .unwrap()
                .fields[0]
                .read(cx)
                .value()
                == "test-account"
        );
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.input("test-code", cx);
        assert!(
            view.read(cx)
                .current()
                .unwrap()
                .challenge
                .as_ref()
                .unwrap()
                .fields[1]
                .read(cx)
                .value()
                == "test-code"
        );
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).current().unwrap().challenge.is_none()));
    wait(cx, &runtime, &view, |v| {
        v.current().is_some_and(|t| t.state.ready() && !t.saving)
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let v = view.read(cx);
        assert!(v.focus.is_focused(w));
        let tab = v.current().unwrap();
        assert!(tab.challenge.is_none());
        assert_eq!(tab.profile.as_ref(), Some(&profile));
        assert_eq!(v.profiles.recent, [profile.clone()]);
        assert!(
            tab.screen
                .runs(false)
                .iter()
                .all(|r| !r.text.contains("test-"))
        );
        assert_eq!(tab.session.input_stats().batches, 0);
        tab.session.disconnect();
    })
    .unwrap();
    wait(cx, &runtime, &view, |v| v.manager.active() == 0);
    assert_eq!(
        Profiles::open_with_store(dir.path(), None).unwrap().recent,
        [profile]
    );
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let data = std::fs::read(file.unwrap().path()).unwrap();
        for word in ["test-code", "test-account", "test-input"] {
            assert!(!data.windows(word.len()).any(|part| part == word.as_bytes()));
        }
    }
}

#[gpui_kit::test]
fn interactive_login_persists_only_the_method(cx: &mut TestAppContext) {
    login(cx, "interactive", true);
}

#[gpui_kit::test]
fn second_factor_after_partial_success(cx: &mut TestAppContext) {
    login(cx, "two-step", false);
}

#[gpui_kit::test]
fn reject_changed_pin_or_wrong_password_and_cancel_an_exchange(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (view, handle) = first(cx, Profiles::default(), &runtime);
    for (user, failure) in [
        ("changed", Some(Failure::HostKeyChanged)),
        ("reject", Some(Failure::Authentication)),
        ("two-step", None),
    ] {
        let (port, pin) = runtime.block_on(echo());
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: user.into(),
                key: None,
            },
            secret: String::new(),
            pin: Some(if user == "changed" {
                "wrong".into()
            } else {
                pin
            }),
        };
        cx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| v.start(target, w, cx))
        })
        .unwrap();
        wait(cx, &runtime, &view, |v| {
            v.current()
                .is_some_and(|t| t.challenge.is_some() || t.state.closed())
        });
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            let tab = view.read(cx).current().unwrap();
            if let Some(kind) = failure {
                assert!(tab.challenge.is_none());
                assert!(matches!(&tab.state, SessionState::Failed(e) if e.kind == kind));
            } else {
                assert!(tab.challenge.is_some());
                w.press("escape", cx);
                assert!(view.read(cx).tabs.iter().all(|t| t.challenge.is_none()));
            }
        })
        .unwrap();
        wait(cx, &runtime, &view, |v| v.manager.active() == 0);
    }
}

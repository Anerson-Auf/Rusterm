use super::{AgentKey, AgentProvider, LoginKey, Profiles, State, Uuid, Workspace, appearance};
use gpui_kit::{App, AppContext, Entity, SharedString, px, size};
use gpui_kit::{TestAppContext, base::Root, test::TestWindowExt};

fn key(index: usize) -> AgentKey {
    AgentKey {
        algorithm: "ssh-ed25519".into(),
        fingerprint: format!("SHA256:{index:043}"),
    }
}

fn request(view: &Entity<Workspace>, cx: &App) -> Uuid {
    match &view.read(cx).form.agent.as_ref().unwrap().state {
        State::Loading(id) => *id,
        _ => panic!("expected an outstanding request"),
    }
}

#[gpui_kit::test]
fn choose_a_key_and_ignore_stale_agent_responses(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    // The parked runtime cannot contact a system agent. Supply discovery results below.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(620.)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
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
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        for (field, text) in [
            ("host", "example.test"),
            ("user", "test"),
            ("secret", "temporary"),
        ] {
            w.click(field, cx);
            w.input(text, cx);
        }
        w.click("login-openssh", cx);
        w.render_frame(cx);
        assert!(w.try_find("secret").is_none());
        assert!(view.read(cx).form.secret.read(cx).value().is_empty());
        assert_eq!(w.find("connect").disabled(), Some(true));
        let stale = request(&view, cx);
        w.click("login-manual", cx);
        w.click("login-openssh", cx);
        let fresh = request(&view, cx);
        view.update(cx, |v, cx| {
            v.agent_loaded(stale, None, Some(vec![key(1)]), w, cx);
            assert!(v.form.profile(cx).is_err());
            v.agent_loaded(fresh, None, Some((0..2000).map(key).collect()), w, cx);
        });
        w.render_frame(cx);
        assert_eq!(w.find("connect").disabled(), Some(true));
        w.click("agent-keys", cx);
        w.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let mounted = (0..2000)
            .filter(|i| {
                w.try_find(SharedString::from(key(*i).fingerprint))
                    .is_some()
            })
            .count();
        assert!((1..40).contains(&mounted), "mounted {mounted} key rows");
        w.input("1999", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_ne!(w.find("connect").disabled(), Some(true));
        let profile = view.read(cx).form.profile(cx).unwrap();
        assert_eq!(
            profile.key,
            Some(LoginKey::Agent {
                agent: AgentProvider::OpenSsh,
                fingerprint: key(1999).fingerprint,
            })
        );
        w.click("login-manual", cx);
        assert!(view.read(cx).form.profile(cx).unwrap().key.is_none());
        view.update(cx, |v, cx| v.load_profile(&profile, w, cx));
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), profile);
        assert!(w.try_find("secret").is_none());
        w.click("refresh-agent", cx);
        let fresh = request(&view, cx);
        view.update(cx, |v, cx| {
            v.agent_loaded(
                fresh,
                Some(key(1999).fingerprint),
                Some(vec![key(1999), key(1)]),
                w,
                cx,
            );
        });
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), profile);
        w.click("refresh-agent", cx);
        let fresh = request(&view, cx);
        view.update(cx, |v, cx| {
            v.agent_loaded(
                fresh,
                Some(key(1999).fingerprint),
                Some(vec![key(1)]),
                w,
                cx,
            );
        });
        w.render_frame(cx);
        assert_eq!(w.find("connect").disabled(), Some(true));
        assert!(view.read(cx).form.profile(cx).is_err());
        for keys in [None, Some(Vec::new())] {
            w.click("refresh-agent", cx);
            let fresh = request(&view, cx);
            view.update(cx, |v, cx| v.agent_loaded(fresh, None, keys, w, cx));
            w.render_frame(cx);
            assert_eq!(w.find("connect").disabled(), Some(true));
            assert!(w.try_find("secret").is_none());
        }
        #[cfg(windows)]
        {
            w.click("login-pageant", cx);
            let fresh = request(&view, cx);
            view.update(cx, |v, cx| {
                v.agent_loaded(fresh, None, Some(vec![key(1)]), w, cx)
            });
            assert_eq!(
                view.read(cx).form.agent.as_ref().unwrap().provider,
                AgentProvider::Pageant
            );
            assert!(view.read(cx).form.profile(cx).is_err());
        }
    })
    .unwrap();
}

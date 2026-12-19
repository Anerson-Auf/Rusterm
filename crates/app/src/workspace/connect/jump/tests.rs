use super::{Hop, Profile, Profiles, Target, Workspace};
use crate::workspace::tests::ssh::{first, hop, wait};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, test::TestWindowExt};
use rusterm_session::{Failure, SessionState, layout};

fn profile(host: &str, port: u16) -> Profile {
    Profile {
        host: host.into(),
        port,
        user: "ops".into(),
        key: None,
    }
}

fn ready(v: &Workspace) -> bool {
    v.current()
        .is_some_and(|tab| tab.state.ready() && !tab.saving)
}

fn through(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    view: &Entity<Workspace>,
    dest: &Profile,
    depth: usize,
) {
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("proxyjump", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("jump-direct").visible());
        let form = &view.read(cx).form;
        assert_eq!(form.via.path.len(), depth);
        #[cfg(windows)]
        {
            assert!(!form.account_password_allowed(cx));
            assert!(w.find_all("use-account-password").is_empty());
            assert!(w.find_all("remember-password").is_empty());
        }
        assert!(form.secret.read(cx).value().is_empty());
        for (field, value) in [
            ("host", dest.host.clone()),
            ("port", dest.port.to_string()),
            ("user", dest.user.clone()),
        ] {
            w.click(field, cx);
            w.press("ctrl-a", cx);
            w.input(&value, cx);
        }
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.profile(cx).unwrap(), *dest);
        assert_ne!(w.find("connect").disabled(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn import_previews_each_hop_and_keeps_the_route_when_only_the_target_is_selected(
    cx: &mut TestAppContext,
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::write(
        &config,
        "Host app\n User db\n ProxyJump jump,ops@inner:2201\nHost jump\n User dev\n HostName entry.example\n",
    ).unwrap();
    let (view, handle) = first(
        cx,
        Profiles::open_with_store(dir.path(), None).unwrap(),
        &rt,
    );
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("import-servers", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![config.clone()]));
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let row = w.find(("import-server", 0usize));
        assert!(row.visible());
        assert_eq!(
            row.label(),
            Some("app, dev@[entry.example]:22 → ops@[inner]:2201 → db@[app]:22, OpenSSH")
        );
        assert!(view.read(cx).profiles.saved.is_empty());
        w.press("down", cx);
        w.press("space", cx);
        w.render_frame(cx);
        w.click("confirm-import", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.profiles.saved.len() == 1);
    cx.update_window(handle, |_, w, cx| {
        let v = view.read(cx);
        assert!(v.tabs.is_empty());
        assert!(v.profiles.recent.is_empty());
        let target = &v.profiles.saved[0].server;
        assert_eq!(target.name, "app");
        assert_eq!(target.options.via.len(), 2);
        w.remove_window();
    })
    .unwrap();
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn two_jumps_check_each_host_and_do_not_reconnect_directly(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (end, end_key) = rt.block_on(hop(None, 2));
    let (middle, middle_key) = rt.block_on(hop(Some(end), 1));
    let (entry, entry_key) = rt.block_on(hop(Some(middle), 1));
    let source = profile("127.0.0.1", entry);
    let proxy = profile("inside.test", middle);
    let target = profile("inside.test", end);
    let route = vec![Hop::from(&source), Hop::from(&proxy)];
    let dir = tempfile::tempdir().unwrap();
    let open = || Profiles::open_with_store(dir.path(), None).unwrap();
    let mut writer = open().writer.unwrap();
    writer.trust(&source, &entry_key).unwrap();
    writer.trust(&proxy, &middle_key).unwrap();
    drop(writer);
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: source.clone(),
            secret: String::new(),
            pin: Some(entry_key),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, ready);
    through(cx, handle, &view, &proxy, 1);
    cx.update_window(handle, |_, w, cx| w.click("connect", cx))
        .unwrap();
    wait(cx, &rt, &view, ready);
    through(cx, handle, &view, &target, 2);
    cx.update_window(handle, |_, w, cx| {
        w.click("save-server", cx);
        w.render_frame(cx);
        w.click("commit-server", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.profiles.saved.len() == 1);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(view.read(cx).profiles.saved[0].server.options.via, route);
        w.click("connect", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.trust.is_some())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            view.read(cx).current().unwrap().trust.as_ref().unwrap().0,
            end_key
        );
        w.click("trust", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, ready);
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.manager.active(), 3);
        assert_eq!(v.current().unwrap().options.via, route);
        assert_eq!(v.profiles.recent, [source]);
        assert!(v.profiles.equipment_pin(&target).is_none());
        let layout = v.capture_layout().unwrap();
        assert!(matches!(&layout.tabs[2],layout::Tab::Ssh{via,..} if via==&route));
        v.current()
            .unwrap()
            .session
            .write(b"nested-shell".to_vec())
            .unwrap();
    });
    wait(cx, &rt, &view, |v| {
        v.current()
            .unwrap()
            .screen
            .runs(false)
            .iter()
            .map(|r| r.text.as_str())
            .collect::<String>()
            .contains("nested-shell")
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.right_click(("tab", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.within("popup-menu").click(1usize, cx);
        w.render_frame(cx);
        let v = view.read(cx);
        assert!(v.active.is_none());
        assert_eq!(v.form.via.path, route);
        assert_eq!(v.form.profile(cx).unwrap(), target);
        assert!(v.form.secret.read(cx).value().is_empty());
        assert_eq!(v.manager.active(), 3);
        assert!(w.find_all("use-account-password").is_empty());
        assert!(w.find_all("use-password").is_empty());
        w.click(("tab", 2usize), cx);
    })
    .unwrap();
    cx.update(|cx| view.read(cx).tabs[0].session.disconnect());
    wait(cx, &rt, &view, |v| {
        v.manager.active() == 0 && v.tabs.iter().all(|t| t.state.closed())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("retry", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).form.via.path, route);
        assert_eq!(w.find("connect").disabled(), Some(true));
        w.press("enter", cx);
        assert_eq!(view.read(cx).manager.active(), 0);
        w.click("jump-direct", cx);
        w.render_frame(cx);
        assert!(view.read(cx).form.via.path.is_empty());
        assert_ne!(w.find("connect").disabled(), Some(true));
    })
    .unwrap();
    assert_eq!(open().saved[0].server.options.via, route);
}

#[gpui_kit::test]
fn changed_destination_key_does_not_close_the_jump_host(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (end, _) = rt.block_on(hop(None, 1));
    let (entry, pin) = rt.block_on(hop(Some(end), 1));
    let dest = profile("inside.test", end);
    let dir = tempfile::tempdir().unwrap();
    let open = || Profiles::open_with_store(dir.path(), None).unwrap();
    open().writer.unwrap().trust(&dest, "stale").unwrap();
    let (view, handle) = first(cx, open(), &rt);
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: profile("127.0.0.1", entry),
            secret: String::new(),
            pin: Some(pin),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, ready);
    through(cx, handle, &view, &dest, 1);
    cx.update_window(handle, |_, w, cx| w.click("connect", cx))
        .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|tab| tab.state.closed())
    });
    cx.update(|cx| {
        let v=view.read(cx);
        assert!(matches!(&v.current().unwrap().state,SessionState::Failed(e) if e.kind==Failure::HostKeyChanged));
        assert!(v.tabs[0].state.ready());
        assert_eq!(v.manager.active(),1);
        v.tabs[0].session.disconnect();
    });
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

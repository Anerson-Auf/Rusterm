use super::super::tests::ssh::{echo, first, wait};
use super::{Mode, Phase, Profile, Profiles, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Duration, timeout},
};

fn phase(view: &Workspace) -> Option<Phase> {
    view.current()?
        .tunnels
        .entries
        .first()
        .map(|t| t.tunnel.status().phase)
}

#[gpui_kit::test]
fn profile_rule_can_be_reviewed_and_forgotten_without_a_listener(cx: &mut TestAppContext) {
    use rusterm_session::{Server, ServerChange};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
    let profile = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "ops".into(),
        key: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut profiles = Profiles::open(dir.path()).unwrap();
    let (_, id) = profiles
        .writer
        .as_mut()
        .unwrap()
        .edit(ServerChange::Save(
            None,
            Server {
                name: "Test session".into(),
                profile: profile.clone(),
                folder: String::new(),
                color: None,
                favorite: false,
                tags: vec![],
                options: Default::default(),
            },
        ))
        .unwrap();
    drop(profiles);
    let (view, handle) = first(cx, Profiles::open(dir.path()).unwrap(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.restore_server(id, &profile);
            v.start(
                Target::Ssh {
                    profile,
                    secret: String::new(),
                    pin: Some(pin),
                },
                w,
                cx,
            );
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("tunnels", cx);
        w.render_frame(cx);
        w.click("tunnel-target", cx);
        w.input("5432", cx);
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        w.click("tunnel-save", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.profiles.saved[0].server.options.tunnels.len() == 1
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(phase(view.read(cx)).is_none());
        w.click("close-tunnels", cx);
        w.render_frame(cx);
        w.click("tunnels", cx);
        w.render_frame(cx);
        w.click(("profile-tunnel", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find("tunnel-start").visible());
        assert!(phase(view.read(cx)).is_none());
        w.click("tunnel-save", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.profiles.saved[0].server.options.tunnels.is_empty()
    });
    cx.update_window(handle, |_, w, cx| {
        w.click("tunnel-back", cx);
        w.render_frame(cx);
        assert!(w.try_find(("profile-tunnel", 0usize)).is_none());
        assert!(phase(view.read(cx)).is_none());
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.session.input_stats().batches, 0);
        tab.session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

#[gpui_kit::test]
fn review_and_stop_a_tunnel_without_sending_terminal_input(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "ops".into(),
                key: None,
            },
            secret: String::new(),
            pin: Some(pin),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("tunnels").bounds().right() <= px(580.));
        w.click("tunnels", cx);
        w.render_frame(cx);
        w.click("tunnel-review", cx);
        assert!(view.read(cx).forwarding.as_ref().unwrap().error.is_some());
        w.click("tunnel-target", cx);
        w.input("1234", cx);
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        assert!(w.find("tunnel-start").visible());
        assert_eq!(phase(view.read(cx)), None);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("tunnel-start").is_none());
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        w.click("tunnel-start", cx);
        w.render_frame(cx);
        w.click("close-tunnels", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        matches!(phase(v), Some(Phase::Listening(_)))
    });
    let Some(Phase::Listening(listen)) = cx.update(|cx| phase(view.read(cx))) else {
        panic!()
    };
    let mut socket = rt.block_on(async {
        timeout(Duration::from_secs(3), async {
            let mut socket = TcpStream::connect(("127.0.0.1", listen)).await.unwrap();
            socket.write_all(b"echo").await.unwrap();
            let mut buf = [0; 4];
            socket.read_exact(&mut buf).await.unwrap();
            assert_eq!(buf, *b"echo");
            socket
        })
        .await
        .unwrap()
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("socks5", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).forwarding.is_some());
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.session.input_stats().batches, 0);
        assert_eq!(tab.tunnels.active(), 1);
        assert_eq!(tab.tunnels.entries[0].tunnel.status().active, 1);
        assert!(w.find(("tunnel-stop", 1usize)).bounds().right() <= px(580.));
        w.click(("tunnel-stop", 1usize), cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| phase(v) == Some(Phase::Stopped));
    rt.block_on(async {
        assert!(
            timeout(Duration::from_secs(2), socket.read_u8())
                .await
                .unwrap()
                .is_err()
        );
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click(("tunnel-stop", 1usize), cx);
        assert_eq!(phase(view.read(cx)), None);
        view.update(cx, |v, _| {
            let list = &mut v.current_mut().unwrap().tunnels;
            list.restore(super::Rule {
                listen: 0,
                mode: Mode::Socks5,
            });
            list.clear();
            assert_eq!(list.active(), 0);
        });
        w.render_frame(cx);
        w.click(("tunnel-preset", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find("tunnel-start").visible());
        assert_eq!(phase(view.read(cx)), None);
        w.click("tunnel-back", cx);
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        w.click("tunnel-start", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        matches!(phase(v), Some(Phase::Listening(_)))
    });
    let listen = cx
        .update_window(handle, |_, w, cx| {
            let Some(Phase::Listening(port)) = phase(view.read(cx)) else {
                panic!()
            };
            w.render_frame(cx);
            assert_eq!(
                view.read(cx).current().unwrap().tunnels.entries[0]
                    .rule
                    .mode,
                Mode::Socks5
            );
            view.update(cx, |v, cx| {
                let file = v.workspace_snapshot(false, w, cx).unwrap();
                assert_eq!(file.windows[0].tunnels.len(), 1);
                assert_eq!(file.windows[0].tunnels[0].rule.mode, Mode::Socks5);
            });
            w.press("escape", cx);
            view.read(cx)
                .current()
                .unwrap()
                .session
                .write(b"disconnect".to_vec())
                .unwrap();
            port
        })
        .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().unwrap().state.closed() && v.manager.active() == 0
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("tunnels").is_none());
        assert_eq!(phase(view.read(cx)), None);
    })
    .unwrap();
    rt.block_on(async {
        tokio::net::TcpListener::bind(("127.0.0.1", listen))
            .await
            .unwrap();
    });
}

#[gpui_kit::test]
fn reverse_forward_requires_review_and_reports_a_server_refusal(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "ops".into(),
                key: None,
            },
            secret: String::new(),
            pin: Some(pin),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("tunnels", cx);
        w.render_frame(cx);
        w.click("tunnel-remote", cx);
        w.render_frame(cx);
        assert!(w.try_find("tunnel-host").is_none());
        w.input("4444", cx);
        w.click("tunnel-target", cx);
        w.input("3000", cx);
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        let panel = view.read(cx).forwarding.as_ref().unwrap();
        let session = panel.session;
        let rule = panel.review.clone().unwrap();
        assert_eq!(rule.listen, 4444);
        assert_eq!(rule.mode, Mode::Remote { port: 3000 });
        w.click("tunnel-back", cx);
        view.update(cx, |v, cx| v.start_tunnel(session, &rule, cx));
        assert_eq!(phase(view.read(cx)), None);
        w.render_frame(cx);
        w.click("tunnel-review", cx);
        w.render_frame(cx);
        w.click("tunnel-start", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        phase(v) == Some(Phase::Failed(super::Error::RemoteDenied))
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let tab = view.read(cx).current().unwrap();
        assert_eq!(tab.tunnels.active(), 0);
        assert!(tab.state.ready());
        w.click(("tunnel-stop", 1usize), cx);
        assert_eq!(phase(view.read(cx)), None);
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

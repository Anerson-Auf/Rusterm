use super::super::tests::ssh::{echo, first, wait};
use super::{Profile, Profiles, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use rusterm_session::{Server, ServerChange};

#[gpui_kit::test]
fn live_ssh_moves_between_windows_and_survives_closing_its_first_window(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = runtime.block_on(echo());
    let dir = tempfile::tempdir().unwrap();
    let profiles = Profiles::open_with_store(dir.path(), None).unwrap();
    let (source, handle) = first(cx, profiles, &runtime);
    let account = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "ops".into(),
        key: None,
    };
    let attempt = cx
        .update_window(handle, |_, w, cx| {
            source.update(cx, |v, cx| {
                v.start(
                    Target::Ssh {
                        profile: account.clone(),
                        pin: Some(pin),
                        secret: String::new(),
                    },
                    w,
                    cx,
                );
                v.current().unwrap().session.id
            })
        })
        .unwrap();
    wait(cx, &runtime, &source, |v| {
        v.current()
            .is_some_and(|tab| tab.state.ready() && !tab.saving)
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-d", cx);
        source
            .read(cx)
            .current()
            .unwrap()
            .session
            .write(b"before".to_vec())
            .unwrap();
        w.press("ctrl-shift-p", cx);
        w.input("detach", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let peer = cx.update(|cx| {
        let v = source.read(cx);
        assert!(v.tabs.is_empty());
        v.windows.others().pop().unwrap()
    });
    let target = peer.view.upgrade().unwrap();
    let contains = |v: &Workspace, text: &str| {
        v.current()
            .unwrap()
            .screen
            .runs(false)
            .iter()
            .map(|r| r.text.as_str())
            .collect::<String>()
            .contains(text)
    };
    wait(cx, &runtime, &target, |v| {
        contains(v, "before") && v.current().unwrap().session.latency().is_some()
    });
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("status-count").visible());
        assert_eq!(
            w.find("status-count").label().as_deref(),
            Some(rusterm_i18n::online_count(1, 1).as_str())
        );
    })
    .unwrap();
    cx.simulate_window_resize(peer.window, size(px(580.), px(430.)));
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        let v = target.read(cx);
        assert_eq!(v.current().unwrap().session.id, attempt);
        assert_eq!(v.strip.pinned, 1);
        assert!(w.find("status-connection").label().unwrap().contains("SSH"));
        assert!(w.find("status-rtt").visible());
        assert!(w.find_all("status-count").is_empty());
        assert!(w.find("status-rtt").bounds().right() <= px(580.));
        assert!(w.find("status-grid").bounds().right() < w.find("status-rtt").bounds().left());
        assert_eq!(v.manager.active(), 1);
        let server = Server {
            profile: account.clone(),
            name: "loopback".into(),
            folder: String::new(),
            tags: vec![],
            color: None,
            favorite: false,
            options: Default::default(),
        };
        assert!(v.store.edit(ServerChange::Save(None, server)));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        assert_eq!(source.read(cx).profiles.saved.len(), 1);
        assert_eq!(target.read(cx).profiles.saved.len(), 1);
        source.update(cx, |v, cx| v.close_window(w, cx));
    })
    .unwrap();
    drop(source);
    cx.run_until_parked();
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        let v = target.read(cx);
        assert!(v.windows.alone());
        let mut copied = v.profiles.saved[0].server.clone();
        copied.name = "after move".into();
        assert!(v.store.edit(ServerChange::Save(None, copied)));
        v.current()
            .unwrap()
            .session
            .write(b"-after".to_vec())
            .unwrap();
    })
    .unwrap();
    wait(cx, &runtime, &target, |v| {
        contains(v, "before-after") && v.profiles.saved.len() == 2
    });
    assert_eq!(
        Profiles::open_with_store(dir.path(), None)
            .unwrap()
            .saved
            .len(),
        2
    );
    cx.update(|cx| {
        target
            .read(cx)
            .current()
            .unwrap()
            .session
            .write(b"disconnect".to_vec())
            .unwrap()
    });
    wait(cx, &runtime, &target, |v| {
        v.current().unwrap().state.closed() && v.manager.active() == 0
    });
    cx.update_window(peer.window, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find_all("status-rtt").is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn opening_a_workspace_keeps_existing_sessions_and_restores_inactive_windows(
    cx: &mut TestAppContext,
) {
    use rusterm_session::layout::{Layout, SavedWindow, Tab, WorkspaceFile};
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (source, handle) = first(cx, Profiles::default(), &rt);
    let make = |n: usize| SavedWindow {
        folders: Default::default(),
        tunnels: vec![],
        bounds: [-20_000., 50., 830., 610.],
        layout: Layout {
            tabs: (0..n).map(|_| Tab::Local).collect(),
            active: Some(0),
            pinned: 1,
            groups: vec![],
        },
    };
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            v.open_windows(false, [make(2), make(3)].into(), w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| {
            assert_eq!(v.tabs.len(), 1);
            let others = v.windows.others();
            assert_eq!(others.len(), 2);
            for (peer, n) in others.into_iter().zip([2, 3]) {
                let view = peer.view.upgrade().unwrap();
                let restored = view.read(cx);
                assert_eq!(restored.tabs.len(), n);
                assert_eq!(restored.strip.pinned, 1);
                assert!(
                    restored
                        .tabs
                        .iter()
                        .all(|t| matches!(t.state, rusterm_session::SessionState::Restored))
                );
            }
            let file = v.workspace_snapshot(false, w, cx).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("night.json");
            file.export(&path).unwrap();
            assert_eq!(WorkspaceFile::import(&path).unwrap().windows.len(), 3);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn moving_one_terminal_out_of_a_pair_focuses_its_partner(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (source, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        source.update(cx, |v, cx| {
            for _ in 0..3 {
                v.start(Target::Local, w, cx);
                v.current_mut().unwrap().state = rusterm_session::SessionState::Ready;
            }
            v.pair_with(0, w, cx);
            assert_eq!(v.beside(), Some(0));
            v.new_window(true, w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let source = source.read(cx);
        assert!(source.pair.is_none());
        assert_eq!(source.active, Some(0));
        assert_eq!(source.tabs.len(), 2);
        let target = source
            .windows
            .others()
            .pop()
            .unwrap()
            .view
            .upgrade()
            .unwrap();
        assert_eq!(target.read(cx).tabs.len(), 1);
        assert!(target.read(cx).pair.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn busy_window_declines_a_move_and_then_accepts_without_losing_the_tab(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (source, handle) = first(cx, Profiles::default(), &runtime);
    cx.update_window(handle, |_, w, cx| {
        source.read(cx).file_layout.set_split(0.7);
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("new window", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let peer = cx.update(|cx| source.read(cx).windows.others().pop().unwrap());
    let target = peer.view.upgrade().unwrap();
    cx.update_window(peer.window, |_, w, cx| {
        assert_eq!(target.read(cx).file_layout.split(), 0.7);
        target.read(cx).file_layout.set_collapsed(true);
        assert!(source.read(cx).file_layout.collapsed());
        w.render_frame(cx);
        w.press("ctrl-shift-k", cx);
    })
    .unwrap();
    let attempt = cx
        .update_window(handle, |_, w, cx| {
            let id = source.update(cx, |v, cx| {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.session.id
            });
            w.render_frame(cx);
            w.press("ctrl-shift-p", cx);
            w.input("window 2", cx);
            w.press("enter", cx);
            assert!(source.read(cx).window_notice.is_some());
            assert_eq!(source.read(cx).current().unwrap().session.id, id);
            assert!(target.read(cx).tabs.is_empty());
            id
        })
        .unwrap();
    cx.update_window(peer.window, |_, w, cx| w.press("escape", cx))
        .unwrap();
    cx.update_window(handle, |_, w, cx| {
        w.click("dismiss-window", cx);
        w.press("ctrl-shift-p", cx);
        w.input("window 2", cx);
        w.render_frame(cx);
        w.click(("command-window", 2usize), cx);
        assert!(source.read(cx).tabs.is_empty());
        assert_eq!(target.read(cx).current().unwrap().session.id, attempt);
    })
    .unwrap();
    cx.update_window(peer.window, |_, w, cx| {
        w.press("ctrl-shift-p", cx);
        w.input("window 1", cx);
        w.press("enter", cx);
        assert!(target.read(cx).tabs.is_empty());
        assert_eq!(source.read(cx).current().unwrap().session.id, attempt);
        assert_eq!(source.read(cx).active, Some(1));
    })
    .unwrap();
}

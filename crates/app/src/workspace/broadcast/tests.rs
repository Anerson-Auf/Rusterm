use super::super::tests::ssh::{first, hop, wait};
use super::{Profile, Profiles, Step, Target};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};

#[gpui_kit::test]
fn language_change_keeps_the_selected_route_and_translates_its_label(cx: &mut TestAppContext) {
    use rusterm_i18n::{Language, Preference};
    use rusterm_session::{Hop, Session, SessionState};

    let _language = crate::workspace::tests::lock_language();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        Language::English.activate();
        view.update(cx, |v, cx| {
            let profile = Profile {
                host: "db.example".into(),
                user: "ops".into(),
                port: 22,
                key: None,
            };
            let mut tab = super::Tab::new(
                1,
                Some(profile),
                Session::dormant(),
                SessionState::Ready,
                w,
                cx,
            );
            tab.options.via.push(Hop {
                host: "entry.example".into(),
                user: "admin".into(),
                port: 2222,
            });
            v.tabs.push(tab);
            v.open_broadcast(w, cx);
        });
        w.render_frame(cx);
        let row = ("broadcast-tab", 1usize);
        let before = w.find(row).label().unwrap().to_owned();
        w.click(row, cx);
        Language::Russian.activate();
        view.update(cx, |v, cx| {
            v.refresh_text(Preference::Fixed(Language::Russian), w, cx);
            cx.notify();
        });
        w.render_frame(cx);
        let after = w.find(row).label().unwrap().to_owned();
        assert_eq!(
            before,
            "#1   ops@[db.example]:22   Jump hosts admin@[entry.example]:2222"
        );
        assert_eq!(
            after,
            "#1   ops@[db.example]:22   Промежуточные серверы admin@[entry.example]:2222"
        );
        let v = view.read(cx);
        let recipient = &v.broadcast.as_ref().unwrap().tabs[0];
        assert!(recipient.selected);
        assert_eq!(recipient.id, v.tabs[0].session.id);
    })
    .unwrap();
}

#[gpui_kit::test]
fn only_reviewed_ssh_sessions_receive_the_line_once(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(hop(None, 4));
    let target = |user: &str| Target::Ssh {
        profile: Profile {
            host: "127.0.0.1".into(),
            port,
            user: user.into(),
            key: None,
        },
        secret: String::new(),
        pin: Some(pin.clone()),
    };
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for user in ["one", "two", "three"] {
                v.start(target(user), w, cx)
            }
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.tabs.len() == 3 && v.tabs.iter().all(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        w.input("broadcast", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("broadcast-count").visible());
        assert_eq!(view.read(cx).broadcast.as_ref().unwrap().count(), 0);
        let id = view.read(cx).tabs[0].id;
        w.click(("broadcast-tab", id), cx);
        w.press("end", cx);
        w.press("space", cx);
        assert_eq!(view.read(cx).broadcast.as_ref().unwrap().count(), 2);
        w.press("enter", cx);
        w.input("check-status", cx);
        w.click("broadcast-review", cx);
        w.render_frame(cx);
        let form = view.read(cx).broadcast.as_ref().unwrap();
        let Step::Review {
            line, recipients, ..
        } = &form.step
        else {
            panic!()
        };
        assert_eq!(recipients, &[0, 2]);
        assert_eq!(line.line(), "check-status");
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("broadcast-send").is_none());
        w.click("broadcast-review", cx);
        w.render_frame(cx);
        w.press("enter", cx);
        assert!(
            view.read(cx)
                .tabs
                .iter()
                .all(|t| t.session.input_stats().peak_bytes == 0)
        );
        assert!(w.find("broadcast-send").bounds().right() <= px(580.));
        w.click("broadcast-send", cx);
        view.update(cx, |v, cx| v.send_broadcast(w, cx));
        w.render_frame(cx);
        assert!(w.find("broadcast-again").visible());
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        [0, 2].into_iter().all(|i| {
            v.tabs[i]
                .screen
                .runs(false)
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>()
                .contains("check-status")
        })
    });
    cx.update_window(handle, |_, w, cx| {
        let tabs = &view.read(cx).tabs;
        for i in [0, 2] {
            let stats = tabs[i].session.input_stats();
            assert_eq!(stats.batches, 1);
            assert_eq!(stats.peak_bytes, b"check-status\r".len());
        }
        assert_eq!(tabs[1].session.input_stats().peak_bytes, 0);
        w.click("broadcast-again", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).broadcast.as_ref().unwrap().count(), 0);
        w.press("space", cx);
        w.press("down", cx);
        w.press("space", cx);
        w.press("enter", cx);
        w.input("second", cx);
        w.click("broadcast-review", cx);
        w.render_frame(cx);
        assert!(w.find("broadcast-send").visible());
        view.read(cx).tabs[1].session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.tabs[1].state.closed());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            let id = v.tabs[1].id;
            let old = v.tabs[1].session.id;
            v.retry = Some(id);
            v.start(target("two"), w, cx);
            assert_eq!(v.tabs[1].id, id);
            assert_ne!(v.tabs[1].session.id, old);
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.tabs[1].state.ready());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.send_broadcast(w, cx);
            assert!(v.broadcast.as_ref().unwrap().message.is_some());
            assert_eq!(v.tabs[0].session.input_stats().batches, 1);
            assert_eq!(v.tabs[0].session.input_stats().pending_bytes, 0);
            assert_eq!(v.tabs[1].session.input_stats().peak_bytes, 0);
            for tab in &v.tabs {
                tab.session.disconnect();
            }
        });
        w.render_frame(cx);
        w.click("broadcast-exit", cx);
        w.render_frame(cx);
        assert!(view.read(cx).broadcast.is_none());
    })
    .unwrap();
}

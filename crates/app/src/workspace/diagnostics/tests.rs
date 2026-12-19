use super::{Profile, Profiles, SessionState, Target, Timings, tr};
use crate::workspace::tests::ssh::{echo, first, wait};
use gpui_kit::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use std::time::Duration;

#[test]
fn percentile_keeps_only_the_last_120_values() {
    let mut timings = Timings::default();
    assert_eq!(timings.p95(), None);
    for n in 1..=120 {
        timings.record(Duration::from_micros(n));
    }
    assert_eq!(timings.p95(), Some(114));
    for _ in 0..120 {
        timings.record(Duration::ZERO);
    }
    assert_eq!(timings.p95(), Some(0));
    assert_eq!(timings.micros.len(), 120);
}

#[gpui_kit::test]
fn diagnostics_mount_visible_tabs_and_never_forward_navigation(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for _ in 0..100 {
                v.start(Target::Local, w, cx);
                v.current_mut().unwrap().state = SessionState::Ready;
            }
            v.current()
                .unwrap()
                .session
                .write(b"content".to_vec())
                .unwrap();
        });
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        assert!(view.read(cx).pane_visible(99));
        w.input("diagnostics", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find(("diagnostic-tab", 99usize)).visible());
        assert!(w.find_all(("diagnostic-tab", 0usize)).is_empty());
        assert!(w.find_all("linux-monitor").is_empty());
        assert_eq!(
            w.find("diagnostic-pending").label(),
            Some(format!("{} {}", tr::diag_pending(), tr::bytes(7)).as_str())
        );
        assert!(w.find("activate-diagnostic-tab").bounds().right() <= px(580.));
        assert!(!view.read(cx).pane_visible(99));
        w.press("home", cx);
        w.render_frame(cx);
        assert!(w.find(("diagnostic-tab", 0usize)).visible());
        assert!(w.find_all(("diagnostic-tab", 99usize)).is_empty());
        w.press("down", cx);
        w.press("enter", cx);
        let v = view.read(cx);
        assert_eq!(v.active, Some(1));
        assert!(v.diagnostics.is_none());
        assert_eq!(v.tabs[99].session.input_stats().pending_bytes, 7);
        assert_eq!(v.current().unwrap().session.input_stats().pending_bytes, 0);
    })
    .unwrap();
}

#[gpui_kit::test]
fn loopback_metrics_do_not_disclose_shell_text_or_host(cx: &mut TestAppContext) {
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
                        user: "private-user".into(),
                        key: None,
                    },
                    secret: String::new(),
                    pin: Some(pin),
                },
                w,
                cx,
            )
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        view.read(cx)
            .current()
            .unwrap()
            .session
            .write(b"private-input".to_vec())
            .unwrap();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current()
            .is_some_and(|t| t.metrics.output >= 13 && t.session.latency().is_some())
    });
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.open_diagnostics(w, cx));
        w.render_frame(cx);
        for id in [
            "diagnostic-wait",
            "diagnostic-output",
            "diagnostic-parse",
            "diagnostic-rtt",
            "diagnostic-paint",
        ] {
            let label = w.find(id).label().unwrap().to_string();
            assert!(!label.contains(tr::diag_no_sample()), "{label}");
            assert!(!label.contains("private") && !label.contains("127.0.0.1"));
        }
        let label = w
            .find(("diagnostic-tab", 0usize))
            .label()
            .unwrap()
            .to_string();
        assert!(!label.contains("private") && !label.contains("127.0.0.1"));
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_none()
        );
        w.click("linux-monitor", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.diagnostics
            .as_ref()
            .and_then(|d| d.monitor.as_ref())
            .is_some_and(|m| matches!(m.reading(), rusterm_session::monitor::Reading::Live(_)))
    });
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        let ram = w.find("monitor-ram").label().unwrap().to_string();
        let disk = w.find("monitor-disk").label().unwrap().to_string();
        assert!(
            w.find("monitor-ram-history")
                .label()
                .unwrap()
                .contains("93%")
        );
        assert!(
            !w.find("monitor-cpu-history")
                .label()
                .unwrap()
                .contains("0%")
        );
        assert!(
            ram.contains("93%") && ram.contains(tr::monitor_high()),
            "{ram}"
        );
        assert!(disk.contains("50%") && !disk.contains("private"), "{disk}");
        assert!(
            w.find("monitor-uptime")
                .label()
                .unwrap()
                .contains("01:01:01")
        );
        assert!(w.try_find("monitor-device-private-interface").is_none());
        w.click("monitor-devices", cx);
        w.render_frame(cx);
        assert!(
            w.find("monitor-device-/data")
                .label()
                .unwrap()
                .contains("50%")
        );
        assert!(w.find("monitor-device-private-interface").label().is_some());
        assert!(w.try_find(("monitor-process", 123usize)).is_none());
        w.click("monitor-processes", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.diagnostics.as_ref().and_then(|d| d.monitor.as_ref()).is_some_and(|m| matches!(m.reading(), rusterm_session::monitor::Reading::Live(ref s) if !s.processes.is_empty()))
    });
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        assert!(
            w.find(("monitor-process", 123usize))
                .label()
                .unwrap()
                .contains("worker")
        );
        assert_eq!(view.read(cx).current().unwrap().metrics.output, 13);
        w.click("linux-monitor", cx);
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_none()
        );
        w.render_frame(cx);
        w.click("linux-monitor", cx);
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_some()
        );
    })
    .unwrap();
    cx.simulate_window_visibility_change(handle, gpui_kit::WindowVisibility::Hidden);
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_none()
        )
    });
    cx.simulate_window_visibility_change(handle, gpui_kit::WindowVisibility::Visible);
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_none()
        );
        w.click("linux-monitor", cx);
        assert!(
            view.read(cx)
                .diagnostics
                .as_ref()
                .unwrap()
                .monitor
                .is_some()
        );
        w.press("escape", cx);
        assert!(view.read(cx).diagnostics.is_none());
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
}

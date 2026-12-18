use super::{Profiles, SessionState, Target, Workspace, appearance};
use gpui_kit::{App, AppContext, TestAppContext, px, size};
use gpui_kit::{base::Root, test::TestWindowExt};

#[gpui_kit::test]
fn pin_drag_and_shortcuts_preserve_active_session_and_order(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1400.), px(744.)), |w, cx| {
        let v = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(Profiles::default()),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(v.clone());
        Root::new(v, w, cx)
    });
    let view = view.unwrap();
    let order = |cx: &App| view.read(cx).tabs.iter().map(|t| t.id).collect::<Vec<_>>();
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |v, cx| {
            for _ in 0..4 {
                v.start(Target::Local, w, cx);
                v.current_mut().unwrap().state = SessionState::Ready;
            }
        });
        w.render_frame(cx);
        let id = view.read(cx).current().unwrap().session.id;
        w.drag_to(("tab", 0usize), ("tab", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [1, 2, 0, 3]);
        assert_eq!(view.read(cx).current().unwrap().session.id, id);
        w.click(("pin-tab", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [0, 1, 2, 3]);
        assert_eq!(view.read(cx).strip.pinned, 1);
        assert!(w.find(("unpin", 0usize)).visible());
        assert!(w.find_all(("close", 0usize)).is_empty());
        assert_eq!(view.read(cx).current().unwrap().session.id, id);
        w.press("ctrl-shift-pageup", cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [0, 1, 3, 2]);
        w.press("ctrl-shift-d", cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [0, 3, 1, 2]);
        assert_eq!(view.read(cx).strip.pinned, 2);
        w.drag_to(("tab", 3usize), ("tab", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [3, 0, 1, 2]);
        w.drag_to(("tab", 3usize), ("tab", 1usize), cx);
        assert_eq!(order(cx), [3, 0, 1, 2]);
        w.press("ctrl-shift-d", cx);
        w.render_frame(cx);
        assert_eq!(order(cx), [0, 3, 1, 2]);
        assert_eq!(view.read(cx).current().unwrap().session.id, id);
        view.update(cx, |v, cx| {
            for _ in 0..96 {
                v.start(Target::Local, w, cx);
            }
        });
        w.render_frame(cx);
        assert!(w.find(("tab", 0usize)).visible());
        assert!(w.find(("tab", 99usize)).visible());
        assert!(w.find_all(("tab", 50usize)).is_empty());
        view.update(cx, |v, cx| {
            v.remove(0, w, cx);
        });
        w.render_frame(cx);
        assert_eq!(view.read(cx).strip.pinned, 0);
        assert_eq!(view.read(cx).active, Some(99));
        assert!(w.find(("tab", 99usize)).visible());
        view.update(cx, |v, cx| {
            for id in 1..=50 {
                v.pin_tab(id, cx);
            }
            v.switch(Some(50), w, cx);
        });
        w.render_frame(cx);
        assert!(w.find(("tab", 50usize)).visible());
        let mounted = (1..100usize)
            .filter(|i| !w.find_all(("tab", *i)).is_empty())
            .count();
        assert!(mounted < 16, "mounted {mounted} tab buttons");
    })
    .unwrap();
    cx.simulate_window_resize(handle.into(), size(px(580.), px(480.)));
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find(("tab", 50usize)).visible());
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(51));
        assert!(w.find(("tab", 51usize)).visible());
        assert!(w.find(("close", 51usize)).bounds().right() <= w.find("language").bounds().left());
    })
    .unwrap();
}

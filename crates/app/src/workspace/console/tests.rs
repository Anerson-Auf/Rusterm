use super::{Profiles, tr};
use gpui_kit::AppContext;
use gpui_kit::{TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn serial_action_checks_the_port_and_never_opens_a_shell_on_invalid_input(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (view, handle) = crate::workspace::tests::ssh::first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("uart", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.input("not/a/device", cx);
        w.click("serial-mode", cx);
        w.click("serial-flow", cx);
        w.click("serial-connect", cx);
        w.render_frame(cx);
        let v = view.read(cx);
        let form = v.console.as_ref().unwrap();
        assert_eq!((form.frame, form.flow), (1, 1));
        assert_eq!(form.notice, Some(tr::serial_invalid()));
        assert!(v.tabs.is_empty());
        w.press("escape", cx);
        assert!(view.read(cx).console.is_none());
    })
    .unwrap();
}

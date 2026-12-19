use crate::workspace::{
    Profile, Profiles, Target,
    tests::ssh::{echo, first, wait},
};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn picker_only_uses_the_matching_live_shell_and_never_connects_on_selection(
    cx: &mut TestAppContext,
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (port, pin) = rt.block_on(echo());
    let account = Profile {
        user: "ops".into(),
        host: "127.0.0.1".into(),
        port,
        key: None,
    };
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(
                Target::Ssh {
                    profile: account.clone(),
                    pin: Some(pin),
                    secret: "sample".into(),
                },
                w,
                cx,
            )
        });
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.shell_ready() && !t.saving)
    });
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            let other = Profile {
                user: "another".into(),
                ..account.clone()
            };
            v.load_profile(&other, w, cx);
            v.edit_server(w, cx);
        });
        w.render_frame(cx);
        w.click("server-options", cx);
        w.render_frame(cx);
        w.click("browse-tmux", cx);
        w.render_frame(cx);
        let picker = view
            .read(cx)
            .form
            .library
            .editor
            .as_ref()
            .unwrap()
            .picker
            .as_ref()
            .unwrap();
        assert!(picker.source.is_none() && picker.loading.is_none());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find("server-tmux").visible());
        view.update(cx, |v, cx| {
            v.load_profile(&account, w, cx);
            v.edit_server(w, cx);
        });
        w.render_frame(cx);
        w.click("server-options", cx);
        w.render_frame(cx);
        w.click("browse-tmux", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.form
            .library
            .editor
            .as_ref()
            .unwrap()
            .picker
            .as_ref()
            .is_some_and(|p| p.loading.is_none())
    });
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let picker = view
            .read(cx)
            .form
            .library
            .editor
            .as_ref()
            .unwrap()
            .picker
            .as_ref()
            .unwrap();
        assert_eq!(picker.names.len(), 101);
        assert_eq!(picker.names[0].name(), "build");
        assert!(w.find(("tmux-row", 0usize)).visible());
        assert!(w.find_all(("tmux-row", 100usize)).is_empty());
        w.press("end", cx);
        w.render_frame(cx);
        assert!(w.find(("tmux-row", 100usize)).visible());
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("server-tmux").value(), Some("job-99"));
        let v = view.read(cx);
        assert_eq!(v.manager.active(), 1);
        assert!(v.tabs[0].shell_ready());
        assert!(v.profiles.saved.is_empty());
    })
    .unwrap();
}

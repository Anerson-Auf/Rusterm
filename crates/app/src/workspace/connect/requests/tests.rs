use super::Request;
use crate::workspace::{Profile, Profiles, tests::ssh::first};
use gpui_kit::{AppContext, TestAppContext, test::TestWindowExt};
use rusterm_session::{SavedServer, Server};

fn saved(id: i64) -> SavedServer {
    SavedServer {
        id,
        server: Server {
            name: "Lab".into(),
            tags: vec![],
            folder: String::new(),
            favorite: false,
            color: None,
            options: Default::default(),
            profile: Profile {
                host: format!("node-{id}"),
                port: 2022,
                user: "ops".into(),
                key: None,
            },
        },
    }
}

#[gpui_kit::test]
fn existing_window_keeps_the_draft_until_review_and_requires_a_unique_name(
    cx: &mut TestAppContext,
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut profiles = Profiles::default();
    profiles.saved = vec![saved(1)].into();
    let (view, handle) = first(cx, profiles, &rt);
    let (tx, rx) = tokio::sync::mpsc::channel(2);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            let req = Request::parse(["ssh://dev@[::1]:2201"].map(Into::into)).unwrap();
            v.launch(req, w, cx);
            v.form
                .secret
                .update(cx, |input, cx| input.set_value("draft", w, cx));
            v.listen_for_launches(rx, cx);
        });
    })
    .unwrap();
    tx.try_send(Request::Saved("Lab".into())).unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("launch-review").visible());
        assert_eq!(view.read(cx).form.host.read(cx).value().as_ref(), "::1");
        w.click("launch-dismiss", cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            assert_eq!(v.form.secret.read(cx).value().as_ref(), "draft");
            assert!(v.pending_launch.is_none());
            assert_eq!(v.manager.active(), 0);
        });
    })
    .unwrap();
    tx.try_send(Request::Saved("Lab".into())).unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("launch-review", cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            assert_eq!(v.form.profile(cx).unwrap(), saved(1).server.profile);
            assert!(v.form.secret.read(cx).value().is_empty());
            assert_eq!(v.manager.active(), 0);
            v.profiles.saved = vec![saved(2), saved(3)].into();
            v.launch(Request::Saved("Lab".into()), w, cx);
            assert_eq!(v.window_notice, Some(rusterm_i18n::launch_duplicate()));
            assert_eq!(v.form.profile(cx).unwrap(), saved(1).server.profile);
            v.launch(Request::Saved("Removed".into()), w, cx);
            assert_eq!(v.window_notice, Some(rusterm_i18n::launch_missing()));
            assert!(v.tabs.is_empty());
        });
    })
    .unwrap();
}

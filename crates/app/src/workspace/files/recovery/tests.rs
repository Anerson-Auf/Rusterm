use super::{Inspection, Listing, Profile, Profiles, SessionState, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, base::Root, test::TestWindowExt};
use gpui_kit::{px, size};

#[gpui_kit::test]
fn interrupted_transfers_are_virtual_and_only_resume_after_review(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    super::super::tests::init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut entity = None;
    let handle = cx.open_window(size(px(720.), px(640.)), |w, cx| {
        let view = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(Profiles::default()),
                Default::default(),
                w,
                cx,
            )
        });
        entity = Some(view.clone());
        Root::new(view, w, cx)
    });
    let view = entity.unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |this, cx| {
            this.start(Target::Local, w, cx);
            let tab = this.current_mut().unwrap();
            tab.state = SessionState::Ready;
            tab.profile = Some(Profile {
                host: "server".into(),
                port: 22,
                user: "deploy".into(),
                key: None,
            });
            tab.files.loaded(Listing {
                path: "/other".into(),
                entries: vec![],
                skipped: 0,
            });
            tab.files.local.path = Some("D:\\target".into());
            let rows = (0..1000)
                .map(|i| {
                    serde_json::from_value(serde_json::json!({
                        "id":format!("row-{i}"), "upload":false, "remote":format!("/src/{i}"),
                        "local":format!("D:\\target\\{i}"),"total":500,
                        "modified":{"secs_since_epoch":1,"nanos_since_epoch":0}
                    }))
                    .unwrap()
                })
                .collect();
            tab.files.set_interrupted(rows);
        });
        w.render_frame(cx);
        w.click("files", cx);
        w.render_frame(cx);
        w.click("interrupted-transfers", cx);
        w.render_frame(cx);
        assert!(w.find("interrupted-row-0").visible());
        assert!(w.find_all("interrupted-row-900").is_empty());
        assert!(w.find("forget-row-0").bounds().right() <= px(720.));
        assert!(!view.read(cx).current().unwrap().files.busy());
        view.update(cx, |this, cx| {
            let files = &mut this.current_mut().unwrap().files;
            files.recovery.checked = Some((
                "row-0".into(),
                Inspection {
                    partial: Some(400),
                    destination: None,
                    source_matches: true,
                },
            ));
            cx.notify();
        });
        w.render_frame(cx);
        w.click("review-row-0", cx);
        let files = &view.read(cx).current().unwrap().files;
        assert!(files.transferring());
        assert!(files.refresh_local);
        assert_eq!(files.path(), "/other");
        assert!(!files.recovery.visible);
        w.remove_window();
    })
    .unwrap();
}

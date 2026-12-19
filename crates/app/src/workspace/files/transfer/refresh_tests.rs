#[gpui_kit::test]
fn refreshes_the_visible_directory_once_after_many_uploads(cx: &mut gpui_kit::TestAppContext) {
    use super::super::{FileAction, Notice, UploadSource};
    use super::Queue;
    use crate::workspace::files::{Listing, tests::init};
    use crate::workspace::{Profiles, SessionState, Target, Workspace};
    use gpui_kit::{AppContext, base::Root, px, size};
    use rusterm_sftp_engine::CopyOutcome;
    init(cx);
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(940.), px(610.)), |w, cx| {
        let v = cx.new(|cx| {
            Workspace::with_profiles(
                rt.handle().clone(),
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
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            let (tx, rx) = gpui_kit::base::async_util::unbounded();
            tab.session.files = tx;
            tab.state = SessionState::Ready;
            tab.files.loaded(Listing {
                path: "/var".into(),
                entries: vec![],
                skipped: 0,
            });
            for cancel in [false, true] {
                tab.files.queue = Queue::uploads(
                    (0..100).map(|i| {
                        (
                            format!("f{i}"),
                            UploadSource::chosen(format!("f{i}").into()),
                        )
                    }),
                    None,
                );
                tab.next_copy();
                for i in 0..100 {
                    assert!(matches!(
                        rx.try_recv().unwrap().action,
                        FileAction::Upload(_)
                    ));
                    assert!(rx.is_empty());
                    if cancel && i == 2 {
                        tab.stop_copy(None);
                        break;
                    }
                    tab.finish_copy(CopyOutcome::Copied);
                }
                let refresh = rx.try_recv().unwrap();
                assert!(matches!(refresh.action, FileAction::Refresh));
                assert_eq!(refresh.directory, "/var");
                tab.stop_copy(Some("denied".into()));
                if cancel {
                    assert!(matches!(tab.files.status, Some(Notice::Stopped)));
                } else {
                    assert!(matches!(tab.files.status, Some(Notice::RefreshNeeded(_))));
                }
                assert!(rx.is_empty());
            }
        });
    })
    .unwrap();
}

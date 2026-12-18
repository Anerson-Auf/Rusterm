use super::super::super::{
    Entry, FileAction, Layout, Listing, Profile, Profiles, SessionState, Target, Workspace,
    tests::init,
};
use super::inspect;
use gpui_kit::{
    AppContext, ExternalPaths, FileDropEvent, PlatformInput, SharedString, TestAppContext,
    base::Root, px, size, test::TestWindowExt,
};

#[test]
fn rejects_duplicate_names_and_non_files_as_a_batch() -> anyhow::Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let left = a.path().join("test");
    let right = b.path().join("test");
    std::fs::write(&left, b"first")?;
    std::fs::write(&right, b"second")?;
    assert!(inspect([left.clone(), right]).is_err());
    assert!(inspect([left, b.path().into()]).is_err());
    Ok(())
}

#[gpui_kit::test]
fn platform_drop_waits_for_review_and_keeps_each_original_source(cx: &mut TestAppContext) {
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(480.)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(Profiles::default()),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    let view = view.unwrap();

    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let paths = [a.path().join("файл.txt"), b.path().join("other.bin")];
    let removed = b.path().join("skip.txt");
    std::fs::write(&removed, b"skip").unwrap();
    for path in &paths {
        std::fs::write(path, b"sample").unwrap();
    }
    let (tx, jobs) = gpui_kit::base::async_util::unbounded();
    let id = cx
        .update_window(handle.into(), |_, w, cx| {
            view.update(cx, |v, cx| {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.session.files = tx;
                tab.state = SessionState::Ready;
                tab.profile = Some(Profile {
                    host: "host".into(),
                    port: 22,
                    user: "ops".into(),
                    key: None,
                });
                tab.files.layout = Layout::Files;
                tab.files.conflict = rusterm_sftp_engine::Conflict::KeepBoth;
                tab.files.loaded(Listing {
                    path: "/var".into(),
                    entries: vec![Entry {
                        name: "log".into(),
                        directory: true,
                        size: 0,
                        hidden: false,
                        stamp: None,
                    }],
                    skipped: 0,
                });
                tab.session.id.0
            })
        })
        .unwrap();
    for confirm in [false, true] {
        let position = cx
            .update_window(handle.into(), |_, w, cx| {
                w.render_frame(cx);
                w.find(SharedString::from(format!("{id}-remote-log")))
                    .bounds()
                    .center()
            })
            .unwrap();
        for event in [
            FileDropEvent::Entered {
                position,
                paths: ExternalPaths(
                    vec![paths[0].clone(), removed.clone(), paths[1].clone()].into(),
                ),
            },
            FileDropEvent::Pending { position },
            FileDropEvent::Submit { position },
        ] {
            cx.update_window(handle.into(), |_, w, cx| {
                w.dispatch_event(PlatformInput::FileDrop(event), cx);
                w.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        if confirm {
            cx.simulate_window_resize(handle.into(), size(px(880.), px(750.)));
        }
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(view.read(cx).current().unwrap().files.drop_review.is_some());
            assert!(w.find(("drop-file", 1usize)).visible());
            assert!(jobs.is_empty());
            if !confirm {
                w.press("escape", cx);
                assert!(jobs.is_empty());
                return;
            }
            w.click("upload-drop", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).current().unwrap().files.remaining(), 2);
            w.click(
                SharedString::from(format!("remove-queued-{id}-skip.txt")),
                cx,
            );
            for (index, path) in paths.iter().enumerate() {
                let job = jobs.try_recv().unwrap();
                assert_eq!(job.directory, "/var/log");
                assert_eq!(job.conflict, rusterm_sftp_engine::Conflict::KeepBoth);
                let FileAction::Upload(source) = job.action else {
                    panic!("expected upload")
                };
                assert_eq!(source.path(), path);
                view.update(cx, |this, cx| {
                    let tab = this.current_mut().unwrap();
                    assert_eq!(tab.files.remaining(), 1 - index);
                    tab.files
                        .record_outcome(rusterm_sftp_engine::CopyOutcome::Renamed(format!(
                            "copy-{index}"
                        )));
                    tab.finish_file(Listing {
                        path: "/var/log".into(),
                        entries: vec![],
                        skipped: 0,
                    });
                    assert_eq!(tab.files.path(), "/var");
                    if index == 1 {
                        assert_eq!(
                            tab.files.status.as_ref().unwrap().text().as_ref(),
                            rusterm_i18n::copy_conflicts(0, 2)
                        );
                    }
                    cx.notify();
                });
            }
            assert!(jobs.is_empty());
        })
        .unwrap();
    }
}

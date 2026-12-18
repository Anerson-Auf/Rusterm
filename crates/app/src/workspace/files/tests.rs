use super::{Entry, Layout, Listing, Profile, Profiles, SessionState, Target, Workspace, local};
use gpui_kit::{AppContext, SharedString, TestAppContext, point, px, size};
use gpui_kit::{base::Root, test::TestWindowExt};

#[test]
fn local_listing_reads_file_lengths_and_orders_directories_first() -> anyhow::Result<()> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (_, items, _) = local::read(Some(path.clone()))?;
    let source = items
        .iter()
        .position(|e| e.name == "src" && e.directory)
        .unwrap();
    let cargo = items
        .iter()
        .position(|e| e.name == "Cargo.toml" && !e.directory)
        .unwrap();
    assert!(source < cargo);
    assert_eq!(
        items[cargo].size,
        std::fs::metadata(path.join("Cargo.toml"))?.len()
    );
    assert!(local::read(Some(path.join("Cargo.toml"))).is_err());
    Ok(())
}

#[gpui_kit::test]
fn paired_panes_keep_both_paths_and_dispatch_dragged_files(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::workspace::appearance::apply(crate::workspace::appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for (width, upload) in [(580., false), (1140., true), (1440., false)] {
        let mut view = None;
        let handle = cx.open_window(size(px(width), px(690.)), |window, cx| {
            let workspace = cx.new(|cx| {
                Workspace::with_profiles(
                    runtime.handle().clone(),
                    Ok(Profiles::default()),
                    window,
                    cx,
                )
            });
            view = Some(workspace.clone());
            Root::new(workspace, window, cx)
        });
        let view = view.unwrap();
        cx.update_window(handle.into(), |_, w, cx| {
            let id = view.update(cx, |this, cx| {
                this.start(Target::Local, w, cx);
                let tab = this.current_mut().unwrap();
                tab.state = SessionState::Ready;
                tab.profile = Some(Profile {
                    host: "node-01".into(),
                    port: 22,
                    user: "ops".into(),
                    key: None,
                });
                let entries = |kind: &str| {
                    (0..100_000)
                        .map(|i| Entry {
                            name: format!("{kind}-{i}"),
                            directory: i == 1,
                            size: 456,
                        })
                        .collect()
                };
                tab.files.loaded(Listing {
                    path: "/srv/agent".into(),
                    entries: entries("server"),
                    skipped: 0,
                });
                tab.files.local.path = Some("D:\\Releases".into());
                tab.files.local.entries = entries("local");
                tab.session.id.0
            });
            w.render_frame(cx);
            let wide = view.read(cx).current().unwrap().screen.size().cols;
            w.click("together", cx);
            w.render_frame(cx);
            assert!(view.read(cx).current().unwrap().screen.size().cols < wide);
            if width > 900. {
                let before = w.find("local-pane").bounds();
                let origin = w.find("files-divider").bounds().center();
                w.drag(origin, point(origin.x - px(90.), origin.y), cx);
                w.render_frame(cx);
                assert!(w.find("local-pane").bounds().left() < before.left());
            }
            w.click("files", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).current().unwrap().files.layout, Layout::Files);
            let local = w.find("local-pane").bounds();
            let remote = w.find("remote-pane").bounds();
            assert!(local.right() <= remote.left() && remote.right() <= px(width));
            w.click("terminal-only", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).current().unwrap().screen.size().cols, wide);
            w.click("files", cx);
            w.render_frame(cx);
            let local = SharedString::from(format!("{id}-local-local-0"));
            let remote = SharedString::from(format!("{id}-remote-server-0"));
            if upload {
                w.click(local.clone(), cx);
                w.click_with_modifiers(
                    SharedString::from(format!("{id}-local-local-2")),
                    gpui_kit::Modifiers {
                        control: true,
                        ..Default::default()
                    },
                    cx,
                );
                w.drag_to(
                    local,
                    SharedString::from(format!("{id}-remote-server-1")),
                    cx,
                );
            } else {
                w.drag_to(remote, local, cx);
            }
            w.render_frame(cx);
            let files = &view.read(cx).current().unwrap().files;
            assert_eq!(files.path(), "/srv/agent");
            assert_eq!(
                files.local.path.as_deref(),
                Some(std::path::Path::new("D:\\Releases"))
            );
            assert!(files.transferring(), "width {width}");
            assert_eq!(
                files.queue.current.as_deref(),
                Some(if upload { "local-0" } else { "server-0" })
            );
            assert_eq!(files.refresh_local, !upload);
            assert_eq!(files.remaining(), usize::from(upload));
            w.click("stop", cx);
            assert!(
                view.read(cx)
                    .current()
                    .unwrap()
                    .files
                    .pending
                    .as_ref()
                    .unwrap()
                    .is_cancelled()
            );
            if upload {
                view.update(cx, |this, _| {
                    let tab = this.current_mut().unwrap();
                    tab.finish_file(Listing {
                        path: "/srv/agent/server-1".into(),
                        entries: vec![],
                        skipped: 0,
                    });
                    assert_eq!(tab.files.path(), "/srv/agent");
                    assert_eq!(tab.files.remaining(), 0);
                    assert!(!tab.files.transferring());
                });
            }
        })
        .unwrap();
    }
}

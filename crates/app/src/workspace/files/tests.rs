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

pub(super) fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::workspace::appearance::apply(crate::workspace::appearance::default_palette(), cx);
    });
}

#[gpui_kit::test]
fn back_finds_the_same_row_after_directory_changes(cx: &mut TestAppContext) {
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1140.), px(690.)), |w, cx| {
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
    cx.update_window(handle.into(), |_, w, cx| {
        let entries = |start| {
            (start..=100_000)
                .map(|i| Entry {
                    hidden: false,
                    stamp: None,
                    name: format!("file-{i:06}"),
                    directory: false,
                    size: 123,
                })
                .collect()
        };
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
            tab.files.layout = Layout::Files;
            tab.files.local.path = Some("D:\\Releases".into());
            tab.files.local.entries = std::sync::Arc::new(entries(1));
            tab.files.loaded(Listing {
                path: "/var/log".into(),
                entries: entries(1),
                skipped: 0,
            });
            tab.session.id.0
        });
        let remote = SharedString::from(format!("{id}-remote-file-050002"));
        let local = SharedString::from(format!("{id}-local-file-000082"));
        w.render_frame(cx);
        assert!(w.find_all(remote.clone()).is_empty());
        let delta = |lines: f32| {
            gpui_kit::ScrollDelta::Pixels(point(
                px(0.),
                px(-lines * super::history::ROW_HEIGHT - 7.),
            ))
        };
        w.scroll("remote-pane", delta(50_000.), cx);
        w.scroll("local-pane", delta(80.), cx);
        let remote_top = w.find(remote.clone()).bounds().top();
        assert!(
            w.find_all(SharedString::from(format!("{id}-remote-file-000002")))
                .is_empty()
        );
        let local_top = w.find(local.clone()).bounds().top();
        view.update(cx, |this, cx| {
            let files = &mut this.current_mut().unwrap().files;
            files.loaded(Listing {
                path: "/srv/agent".into(),
                entries: vec![],
                skipped: 0,
            });
            cx.notify();
        });
        w.render_frame(cx);
        assert!(w.find_all(remote.clone()).is_empty());
        let start = std::time::Instant::now();
        w.click("remote-back", cx);
        w.render_frame(cx);
        let elapsed = start.elapsed();
        assert_eq!(w.find(remote.clone()).bounds().top(), remote_top);
        eprintln!("Cached folder, 100000 entries, click through GPUI frame: {elapsed:?}");
        w.click(remote.clone(), cx);
        w.scroll("remote-pane", delta(60.), cx);
        let remote = SharedString::from(format!("{id}-remote-file-050062"));
        let remote_top = w.find(remote.clone()).bounds().top();
        view.update(cx, |this, cx| {
            let files = &this.current().unwrap().files;
            assert_eq!(files.path(), "/srv/agent");
            assert_eq!(files.displayed().unwrap().path, "/var/log");
            assert_eq!(
                files.selection_label(super::Side::Remote),
                (super::tr::folder_items(100_000), false)
            );
            assert!(files.selected_remote.is_empty());
            assert!(files.history.target(super::Navigation::Forward).is_none());
            assert_eq!(
                files.history.target(super::Navigation::Back).unwrap(),
                "/var/log"
            );
            cx.notify();
        });
        view.update(cx, |this, cx| {
            let files = &mut this.current_mut().unwrap().files;
            assert!(files.pending.is_some());
            files.loaded(Listing {
                path: "/var/log".into(),
                entries: entries(0),
                skipped: 0,
            });
            assert_eq!(
                files.history.target(super::Navigation::Forward).unwrap(),
                "/srv/agent"
            );
            cx.notify();
        });
        w.render_frame(cx);
        assert_eq!(w.find(remote.clone()).bounds().top(), remote_top);
        assert_eq!(w.find(local.clone()).bounds().top(), local_top);
        view.update(cx, |this, cx| {
            let files = &mut this.current_mut().unwrap().files;
            files.prepare("/srv/agent", &super::FileAction::List);
            assert_eq!(files.displayed().unwrap().path, "/srv/agent");
            files.failed("Permission denied".into());
            assert_eq!(files.displayed().unwrap().path, "/var/log");
            assert!(files.cache.take("/srv/agent").is_none());
            assert_eq!(
                files.history.target(super::Navigation::Forward).unwrap(),
                "/srv/agent"
            );
            cx.notify();
        });
        w.click("terminal-only", cx);
        w.click("files", cx);
        w.render_frame(cx);
        assert_eq!(w.find(remote).bounds().top(), remote_top);
        assert_eq!(w.find(local).bounds().top(), local_top);
    })
    .unwrap();
}

#[gpui_kit::test]
fn streamed_page_is_read_only_and_cancel_keeps_the_last_confirmed_folder(cx: &mut TestAppContext) {
    use super::{FileAction, Navigation};
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(940.), px(610.)), |w, cx| {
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
    let page = |from: usize| Listing {
        path: "/logs".into(),
        entries: (from..from + 1000)
            .map(|i| Entry {
                hidden: false,
                stamp: None,
                name: format!("file-{i:06}"),
                directory: false,
                size: 32,
            })
            .collect(),
        skipped: 0,
    };
    cx.update_window(handle.into(), |_, w, cx| {
        let id = view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = SessionState::Ready;
            tab.profile = Some(Profile {
                host: "host".into(),
                port: 22,
                user: "ops".into(),
                key: None,
            });
            tab.files.layout = Layout::Files;
            tab.files.loaded(Listing {
                path: "/home".into(),
                entries: vec![],
                skipped: 0,
            });
            tab.request("/logs".into(), FileAction::List);
            tab.files.page(page(0));
            tab.session.id.0
        });
        let name = |i| SharedString::from(format!("{id}-remote-file-{i:06}"));
        w.render_frame(cx);
        assert!(w.find(name(0)).visible());
        assert!(w.find_all(("remote-actions", 0usize)).is_empty());
        assert!(w.find_all(("download", 0usize)).is_empty());
        assert!(w.find_all(name(900)).is_empty());
        w.click(name(0), cx);
        view.update(cx, |v, cx| {
            let files = &mut v.current_mut().unwrap().files;
            files.page(page(1000));
            assert_eq!(files.displayed().unwrap().entries.len(), 2000);
            assert!(files.selected_remote.is_empty());
            assert_eq!(files.path(), "/home");
            cx.notify();
        });
        w.render_frame(cx);
        w.scroll(
            "remote-pane",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-1500. * super::history::ROW_HEIGHT))),
            cx,
        );
        assert!(w.find(name(1501)).visible());
        w.click("stop-reading-folder", cx);
        view.update(cx, |v, cx| {
            let files = &mut v.current_mut().unwrap().files;
            assert!(files.pending.as_ref().unwrap().is_cancelled());
            files.page(page(2000));
            assert_eq!(files.displayed().unwrap().entries.len(), 2000);
            files.loaded(page(0));
            assert_eq!(files.displayed().unwrap().path, "/home");
            assert!(files.history.target(Navigation::Back).is_none());
            assert!(!files.busy());
            cx.notify();
        });
        w.render_frame(cx);
        assert!(w.find_all(name(1501)).is_empty());
        assert!(w.find_all("stop-reading-folder").is_empty());
        view.update(cx, |v, cx| {
            v.current_mut().unwrap().files.loaded(page(0));
            cx.notify();
        });
        w.render_frame(cx);
        assert!(w.find(("remote-actions", 0usize)).visible());
        assert!(w.find(("download", 0usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn remote_writes_invalidate_previews_even_if_refresh_fails(cx: &mut TestAppContext) {
    use super::{Browser, FileAction};
    init(cx);
    let session = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    cx.open_window(size(px(580.), px(530.)), |w, cx| {
        let view = cx.new(|cx| {
            let mut first = Browser::new(w, cx);
            let mut other = Browser::new(w, cx);
            let entry = || Listing {
                path: "/child".into(),
                entries: Vec::new(),
                skipped: 0,
            };
            for action in [
                FileAction::Upload(super::UploadSource::chosen("new.txt".into())),
                FileAction::Change(super::Change::NewFolder("new".into())),
            ] {
                first.loaded(Listing {
                    path: "/from".into(),
                    ..entry()
                });
                first.cache.remember(entry());
                other.prepare("/child", &FileAction::List);
                assert!(other.preview.is_none());
                first.prepare("/child", &action);
                first.failed("refresh failed".into());
                first.loaded(Listing {
                    path: "/to".into(),
                    ..entry()
                });
                assert!(first.cache.take("/from").is_none());
                first.prepare("/child", &FileAction::List);
                assert!(first.preview.is_none());
            }
            Workspace::with_profiles(
                session.handle().clone(),
                Ok(Profiles::default()),
                Default::default(),
                w,
                cx,
            )
        });
        Root::new(view, w, cx)
    });
}

#[gpui_kit::test]
fn paired_panes_keep_both_paths_and_dispatch_dragged_files(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    init(cx);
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
                    Default::default(),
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
                            hidden: false,
                            stamp: None,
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
                tab.files.local.entries = std::sync::Arc::new(entries("local"));
                tab.session.id.0
            });
            w.render_frame(cx);
            let wide = view.read(cx).current().unwrap().screen.size().cols;
            w.click("together", cx);
            w.render_frame(cx);
            assert!(view.read(cx).current().unwrap().screen.size().cols < wide);
            assert_eq!(
                view.read(cx).current().unwrap().files.conflict,
                super::Conflict::Stop
            );
            w.click("conflict-options", cx);
            w.render_frame(cx);
            assert!(w.find("conflict-both").bounds().right() <= px(width));
            w.click("conflict-both", cx);
            w.render_frame(cx);
            assert_eq!(
                view.read(cx).current().unwrap().files.conflict,
                super::Conflict::KeepBoth
            );
            assert!(w.find_all("conflict-both").is_empty());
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
            w.click("conflict-options", cx);
            w.render_frame(cx);
            w.click("conflict-skip", cx);
            w.render_frame(cx);
            assert_eq!(
                view.read(cx).current().unwrap().files.conflict,
                super::Conflict::Skip
            );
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
            for progress in [
                super::Progress::Waiting,
                super::Progress::Running {
                    done: 16_384,
                    total: 524_288,
                    bytes_per_second: Some(1024),
                },
            ] {
                view.update(cx, |this, cx| {
                    this.current_mut().unwrap().files.progress = Some(progress);
                    cx.notify();
                });
                w.render_frame(cx);
                assert!(w.find("stop").bounds().right() <= px(width));
                if progress == super::Progress::Waiting {
                    assert!(w.find_all("transfer-speed").is_empty());
                } else {
                    assert!(w.find("transfer-speed").visible());
                    assert!(w.find("transfer-speed").bounds().right() <= px(width));
                    let pause = view
                        .read(cx)
                        .current()
                        .unwrap()
                        .files
                        .pause
                        .clone()
                        .unwrap();
                    w.click("pause-transfer", cx);
                    assert!(pause.requested());
                    view.update(cx, |this, cx| {
                        this.current_mut().unwrap().files.progress =
                            Some(super::Progress::Paused {
                                done: 16_384,
                                total: 524_288,
                            });
                        cx.notify();
                    });
                    w.render_frame(cx);
                    assert!(w.find_all("transfer-speed").is_empty());
                    assert!(w.find("stop").bounds().right() <= px(width));
                    w.click("pause-transfer", cx);
                    assert!(!pause.requested());
                }
            }
            w.click("toggle-transfers", cx);
            w.render_frame(cx);
            assert!(view.read(cx).file_layout.collapsed());
            assert!(w.find("pause-transfer").bounds().right() <= w.find("stop").bounds().left());
            assert!(w.find("separate-transfer").bounds().right() <= px(width));
            w.click("separate-transfer", cx);
            w.render_frame(cx);
            assert!(view.read(cx).form.file_only);
            assert_eq!(view.read(cx).tabs.len(), 1);
            assert_eq!(w.find("host").value(), Some("node-01"));
            assert!(view.read(cx).tabs[0].files.transferring());
            w.click(("tab", 0usize), cx);
            w.render_frame(cx);
            assert!(view.read(cx).current().unwrap().files.transferring());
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
                    assert!(tab.files.has_transfers());
                });
                w.render_frame(cx);
                w.click("show-transfers", cx);
                w.render_frame(cx);
                let files = &view.read(cx).current().unwrap().files;
                assert!(!view.read(cx).file_layout.collapsed() && files.activity.history);
                assert_eq!(files.path(), "/srv/agent");
                view.update(cx, |this, cx| {
                    let activity = &mut this.current_mut().unwrap().files.activity;
                    for i in 0..110 {
                        let file = super::FileAction::Download(format!("file-{i}"), "out".into());
                        activity.begin("/var", &file);
                        activity.skipped();
                    }
                    activity.history = true;
                    cx.notify();
                });
                w.render_frame(cx);
                let key = |n: usize| SharedString::from(format!("transfer-{id}-{n}"));
                assert!(w.find(key(111)).visible());
                assert!(w.find_all(key(12)).is_empty());
                w.scroll(
                    key(111),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000.))),
                    cx,
                );
                w.render_frame(cx);
                assert!(w.find_all(key(111)).is_empty());
                assert!(w.find(key(12)).visible());
                assert!(w.find_all(key(11)).is_empty());
            } else {
                view.update(cx, |this, _| {
                    let files = &mut this.current_mut().unwrap().files;
                    files.cancelled();
                    assert!(matches!(files.status, Some(super::Notice::Stopped)));
                    assert!(!files.busy());
                    assert!(files.progress.is_none());
                });
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn path_suggestions_preserve_the_listing_until_enter(cx: &mut TestAppContext) {
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(580.), px(430.)), |w, cx| {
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
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = SessionState::Ready;
            tab.profile = Some(Profile {
                host: "node".into(),
                port: 22,
                user: "ops".into(),
                key: None,
            });
            tab.files.layout = Layout::Files;
            let entries = || {
                ["апрель", "архив логов", "файл"]
                    .into_iter()
                    .map(|name| Entry {
                        hidden: false,
                        stamp: None,
                        name: name.into(),
                        directory: name != "файл",
                        size: 0,
                    })
                    .collect()
            };
            tab.files.loaded(Listing {
                path: "/var/log".into(),
                entries: entries(),
                skipped: 0,
            });
            tab.files.local.path = Some(r"D:\logs".into());
            tab.files.local.entries = std::sync::Arc::new(entries());
            tab.saved_folders.remote = Some("/etc/service".into());
            assert!(
                v.workspace_snapshot(false, w, cx).unwrap().windows[0]
                    .folders
                    .is_empty()
            );
            #[cfg(windows)]
            assert_eq!(
                v.workspace_snapshot(true, w, cx).unwrap().windows[0].folders[&0]
                    .remote
                    .as_deref(),
                Some("/var/log")
            );
        });
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.input("workspace remote folder", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("location-input").value(), Some("/etc/service"));
        assert!(view.read(cx).current().unwrap().session.files.is_empty());
        w.press("escape", cx);
        w.click("remote-path", cx);
        w.input("/var/log/а", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("location-input").value(), Some("/var/log/а"));
        assert!(w.find(("folder-hint", 0usize)).visible());
        let hint = w.find(("folder-hint", 1usize)).bounds();
        assert!(
            hint.right() <= px(580.) && hint.bottom() <= px(430.) && hint.size.width > px(90.),
            "{hint:?}"
        );
        w.press("down", cx);
        w.press("down", cx);
        w.press("tab", cx);
        assert_eq!(
            w.find("location-input").value(),
            Some("/var/log/архив логов/")
        );
        assert!(view.read(cx).current().unwrap().session.files.is_empty());
        w.press("escape", cx);
        w.click("remote-path", cx);
        w.input("/var/log/ап", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("folder-hint", 0usize), cx);
        assert_eq!(w.find("location-input").value(), Some("/var/log/апрель/"));
        w.press("escape", cx);
        assert_eq!(view.read(cx).current().unwrap().files.path(), "/var/log");
        #[cfg(windows)]
        {
            w.click("local-path", cx);
            w.input(r"d:\logs\АР", cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        #[cfg(windows)]
        {
            w.press("tab", cx);
            assert_eq!(
                w.find("location-input").value(),
                Some(r"d:\logs\архив логов\")
            );
            w.press("escape", cx);
        }
        w.click("remote-path", cx);
        w.input("/var/log/ар", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("down", cx);
        w.press("enter", cx);
        let tab = view.read(cx).current().unwrap();
        assert!(!tab.files.editing());
        assert!(tab.session.files.is_full());
    })
    .unwrap();
}

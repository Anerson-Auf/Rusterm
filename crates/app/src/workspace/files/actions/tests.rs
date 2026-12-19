use super::super::{Change, Entry, local};
use super::local::apply;
use std::fs;

fn entry(root: &std::path::Path, name: &str) -> Entry {
    local::read(Some(root.into()))
        .unwrap()
        .1
        .into_iter()
        .find(|e| e.name == name)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn local_changes_use_exclusive_destinations_and_never_delete_a_tree() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, Change::NewFolder("архив".into()))?;
    apply(root, Change::NewFile("a.txt".into()))?;
    fs::write(root.join("a.txt"), b"first")?;
    fs::write(root.join("b.txt"), b"second")?;
    let src = entry(root, "a.txt");
    assert!(apply(root, Change::NewFile("b.txt".into())).is_err());
    assert!(apply(root, Change::Rename(src.clone(), "b.txt".into())).is_err());
    assert_eq!(fs::read(root.join("b.txt"))?, b"second");
    for name in ["..", r"..\other", "file:stream", "CON.txt", "nul", "x."] {
        assert!(apply(root, Change::NewFile(name.into())).is_err());
    }
    let folder = root.join("архив");
    let archive = folder.to_str().unwrap();
    apply(root, Change::Rename(src, "renamed".into()))?;
    apply(root, Change::Move(entry(root, "renamed"), archive.into()))?;
    assert_eq!(fs::read(folder.join("renamed"))?, b"first");
    assert!(apply(root, Change::Delete(entry(root, "архив"))).is_err());
    let old = entry(&folder, "renamed");
    fs::write(folder.join("renamed"), b"changed")?;
    assert!(apply(&folder, Change::Delete(old)).is_err());
    assert_eq!(fs::read(folder.join("renamed"))?, b"changed");
    apply(&folder, Change::Delete(entry(&folder, "renamed")))?;
    apply(root, Change::Delete(entry(root, "архив")))?;
    assert!(!folder.exists());
    Ok(())
}

#[gpui_kit::test]
fn actions_stay_with_the_confirmed_folder_and_delete_requires_an_explicit_click(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::super::{
        FileAction, Layout, Listing, Profile, Profiles, SessionState, Target, Workspace,
        tests::init,
    };
    use gpui_kit::{AppContext, base::Root, px, size, test::TestWindowExt};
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
    let temp = tempfile::tempdir().unwrap();
    let (sender, jobs) = gpui_kit::base::async_util::unbounded();
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.session.files = sender;
            tab.state = SessionState::Ready;
            tab.profile = Some(Profile {
                host: "host".into(),
                port: 22,
                user: "ops".into(),
                key: None,
            });
            tab.files.layout = Layout::Files;
            tab.files.local.path = Some(temp.path().into());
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
        });
        w.render_frame(cx);
        w.click("local-new", cx);
        w.click("create-file", cx);
        w.click("change-value", cx);
        w.input("данные", cx);
        w.click("save-change", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let open_menu = |cx: &mut gpui_kit::TestAppContext, row: &str, keyboard: bool| {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let id = view.read(cx).current().unwrap().session.id.0;
            let name = gpui_kit::SharedString::from(format!("{id}-{row}"));
            if keyboard {
                w.click(name, cx);
                w.press("shift-f10", cx);
            } else {
                w.right_click(name, cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    };
    open_menu(cx, "local-данные", false);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(temp.path().join("данные").is_file());
        assert_eq!(
            view.read(cx).current().unwrap().files.local.entries.len(),
            1
        );
        assert!(jobs.is_empty());
        assert!(w.find("popup-menu").visible());
        w.within("popup-menu").click(3usize, cx);
        w.render_frame(cx);
        assert_eq!(w.find("change-value").value(), Some("данные"));
        w.press("escape", cx);
    })
    .unwrap();
    for (index, confirm) in [(1usize, "confirm-folder-copy"), (8, "confirm-delete")] {
        open_menu(cx, "remote-log", false);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.within("popup-menu").click(index, cx);
            w.render_frame(cx);
            assert!(w.find(confirm).visible());
            w.press("enter", cx);
            assert!(jobs.is_empty());
            w.press("escape", cx);
        })
        .unwrap();
    }
    open_menu(cx, "local-данные", false);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        view.update(cx, |v, _| {
            let files = &mut v.current_mut().unwrap().files;
            std::sync::Arc::get_mut(files.list.as_mut().unwrap())
                .unwrap()
                .path = "/different".into();
        });
        w.within("popup-menu").click(0usize, cx);
        assert!(jobs.is_empty());
        view.update(cx, |v, cx| {
            let files = &mut v.current_mut().unwrap().files;
            std::sync::Arc::get_mut(files.list.as_mut().unwrap())
                .unwrap()
                .path = "/var".into();
            cx.notify();
        });
    })
    .unwrap();
    open_menu(cx, "local-данные", true);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(!w.find_all("popup-menu").is_empty(), "Shift+F10");
        w.within("popup-menu").click(0usize, cx);
        let upload = jobs.try_recv().unwrap();
        assert_eq!(upload.directory, "/var");
        let FileAction::Upload(source) = upload.action else {
            panic!("expected upload")
        };
        assert_eq!(source.path(), temp.path().join("данные"));
        view.update(cx, |v, cx| {
            v.current_mut().unwrap().files.cancelled();
            cx.notify();
        });
        w.render_frame(cx);
        let open = ("remote-actions", 0usize);
        w.click(open, cx);
        w.click("copy-folder", cx);
        w.render_frame(cx);
        assert!(w.find("confirm-folder-copy").visible());
        w.press("enter", cx);
        assert!(jobs.is_empty());
        w.press("escape", cx);
        assert!(jobs.is_empty());
        w.render_frame(cx);
        w.click(open, cx);
        w.click("copy-folder", cx);
        w.click("confirm-folder-copy", cx);
        let job = jobs.try_recv().unwrap();
        assert_eq!(job.directory, "/var");
        let FileAction::CopyFolder(copy) = job.action else {
            panic!("expected folder download")
        };
        assert_eq!(copy.direction, rusterm_sftp_engine::Direction::Download);
        assert_eq!(copy.item.name, "log");
        assert_eq!(copy.local, temp.path());
        view.update(cx, |v, cx| {
            let files = &mut v.current_mut().unwrap().files;
            assert!(files.was_downloading());
            files.cancelled();
            cx.notify();
        });
        w.render_frame(cx);
        w.click(open, cx);
        assert_eq!(w.find("change-value").value(), Some("log"));
        w.click("move-item", cx);
        assert_eq!(w.find("change-value").value(), Some("/var"));
        w.click("delete-item", cx);
        w.press("enter", cx);
        assert!(jobs.is_empty());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find_all("confirm-delete").is_empty());
        assert!(jobs.is_empty());
        w.click(open, cx);
        w.click("delete-item", cx);
        view.update(cx, |v, cx| {
            let f = &mut v.current_mut().unwrap().files;
            std::sync::Arc::get_mut(f.list.as_mut().unwrap())
                .unwrap()
                .path = "/changed".into();
            cx.notify();
        });
        w.click("confirm-delete", cx);
        assert!(jobs.is_empty());
        view.update(cx, |v, cx| {
            let f = &mut v.current_mut().unwrap().files;
            std::sync::Arc::get_mut(f.list.as_mut().unwrap())
                .unwrap()
                .path = "/var".into();
            cx.notify();
        });
        w.render_frame(cx);
        w.click(open, cx);
        w.click("delete-item", cx);
        w.click("confirm-delete", cx);
        let job = jobs.try_recv().unwrap();
        assert_eq!(job.directory, "/var");
        let FileAction::Change(Change::Delete(item)) = job.action else {
            panic!("expected a delete request");
        };
        assert_eq!(item.name, "log");
        assert!(item.directory);
        assert!(jobs.is_empty());
    })
    .unwrap();
}

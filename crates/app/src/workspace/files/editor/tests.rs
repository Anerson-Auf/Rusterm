use super::{
    AnyWindowHandle, AppContext, Entity, FileAction, Layout, Notice, Profile, Profiles, Target,
    Workspace, tr,
};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{TestAppContext, test::TestWindowExt};

fn settled(v: &Workspace) -> bool {
    v.text_editor.as_ref().is_some_and(|p| !p.busy)
}

fn open(
    cx: &mut TestAppContext,
    posix: bool,
    context_menu: bool,
) -> (
    tokio::runtime::Runtime,
    Disk,
    Entity<Workspace>,
    AnyWindowHandle,
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let disk = Disk::new(posix);
    let (port, pin) = rt.block_on(serve(None, 1, Some(disk.clone())));
    let (view, handle) = first(cx, Profiles::default(), &rt);
    cx.update_window(handle, |_, w, cx| {
        let target = Target::Ssh {
            profile: Profile {
                host: "127.0.0.1".into(),
                port,
                user: "ops".into(),
                key: None,
            },
            secret: String::new(),
            pin: Some(pin),
        };
        view.update(cx, |v, cx| v.start(target, w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.current().is_some_and(|t| t.state.ready())
    });
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            let tab = v.current_mut().unwrap();
            tab.files.layout = Layout::Files;
            tab.request(".".into(), FileAction::List);
            cx.notify();
        })
    });
    wait(cx, &rt, &view, |v| {
        let files = &v.current().unwrap().files;
        if let Some(Notice::Error(error)) = &files.status {
            panic!("{error}")
        }
        files.list.is_some()
    });
    cx.update_window(handle, |_, w, cx| {
        let files = &view.read(cx).current().unwrap().files;
        let list = files.list.as_ref().unwrap();
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].name, "app.txt");
        w.render_frame(cx);
        if context_menu {
            let id = view.read(cx).current().unwrap().session.id.0;
            let name = gpui_kit::SharedString::from(format!("{id}-remote-app.txt"));
            w.right_click(name, cx);
        } else {
            w.click(("remote-actions", 0usize), cx);
            w.render_frame(cx);
            w.click("remote-edit-text", cx);
        }
    })
    .unwrap();
    if context_menu {
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.within("popup-menu").click(2usize, cx);
        })
        .unwrap();
    }
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert!(panel.error.is_none(), "{:?}", panel.error);
        assert_eq!(panel.field.read(cx).value().as_ref(), "first\n");
        assert!(!panel.modified(cx));
        w.press("ctrl-a", cx);
        w.input("second", cx);
        w.press("enter", cx);
        w.input("третья", cx);
    })
    .unwrap();
    (rt, disk, view, handle)
}

#[gpui_kit::test]
fn external_edits_wait_for_import_and_server_conflict_checks(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, true, false);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("text-external", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    let path = cx.update(|cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        panel
            .external
            .as_ref()
            .unwrap()
            .dir
            .path()
            .join("draft.txt")
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second\nтретья");
    std::fs::write(&path, b"binary\0").unwrap();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("escape", cx);
        w.click("external-read", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    std::fs::write(&path, b"changed\r\n").unwrap();
    cx.update_window(handle, |_, w, cx| {
        let p = view.read(cx).text_editor.as_ref().unwrap();
        assert!(p.error.is_some());
        assert_eq!(p.field.read(cx).value().as_ref(), "second\nтретья");
        w.render_frame(cx);
        w.click("external-read", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    assert!(!path.exists());
    disk.0.lock().unwrap().race = Some(b"other\r\n".to_vec());
    cx.update_window(handle, |_, w, cx| {
        let p = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(p.field.read(cx).value().as_ref(), "changed\n");
        assert_eq!(disk.0.lock().unwrap().replaced, 0);
        w.render_frame(cx);
        w.click("text-save", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update(|cx| {
        let p = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(p.error.as_deref(), Some(tr::text_conflict()));
        assert_eq!(p.field.read(cx).value().as_ref(), "changed\n");
        assert_eq!(disk.0.lock().unwrap().replaced, 0);
        view.read(cx).current().unwrap().session.disconnect();
    });
}

#[gpui_kit::test]
fn local_comparison_keeps_both_files_and_the_open_draft(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, true, false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.txt");
    std::fs::write(&path, "local text\n").unwrap();
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            let f = &mut v.current_mut().unwrap().files;
            let (folder, entries, _) = super::local::read(Some(dir.path().to_owned())).unwrap();
            f.local.path = Some(folder);
            f.local.entries = entries.into();
            f.selected_local.insert("other.txt".into());
            cx.notify();
        });
        w.render_frame(cx);
        w.click("text-compare-local", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        let diff = panel.diff.as_ref().expect("local comparison");
        assert_eq!(diff.local.as_deref(), Some("other.txt"));
        assert_eq!(diff.line(0), "first\n");
        assert_eq!(diff.line(1), "local text\n");
        w.click("compare-back", cx);
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.field.read(cx).value().as_ref(), "second\nтретья");
        assert_eq!(disk.0.lock().unwrap().replaced, 0);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "local text\n");
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.manager.active() == 0);
}

#[gpui_kit::test]
fn edit_over_ssh_preserves_permissions_and_refreshes_the_folder(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, true, true);
    cx.update_window(handle, |_, w, cx| {
        assert!(view.read(cx).text_editor.as_ref().unwrap().modified(cx));
        w.press("escape", cx);
        w.render_frame(cx);
        w.click("text-cancel", cx);
        w.render_frame(cx);
        w.press("ctrl-s", cx);
        assert!(view.read(cx).text_editor.as_ref().unwrap().busy);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert!(panel.saved, "{:?}", panel.error);
        assert!(!panel.modified(cx));
        let state = disk.0.lock().unwrap();
        assert_eq!(state.replaced, 1);
        assert_eq!(state.files.len(), 2);
        assert_eq!(
            state.files["/app.txt"],
            ("second\r\nтретья".as_bytes().to_vec(), 0o100640)
        );
        w.render_frame(cx);
        w.click("text-close", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, |v| {
        v.text_editor.is_none() && !v.current().unwrap().files.busy()
    });
    cx.update(|cx| {
        let tab = view.read(cx).current().unwrap();
        assert_eq!(
            tab.files.list.as_ref().unwrap().entries[0].size,
            "second\r\nтретья".len() as u64
        );
        tab.session.disconnect();
    });
}

#[gpui_kit::test]
fn concurrent_same_size_write_keeps_the_draft_and_allows_save_as(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, true, false);
    disk.0.lock().unwrap().race = Some(b"other\r\n".to_vec());
    cx.update_window(handle, |_, w, cx| w.click("text-save", cx))
        .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.error.as_deref(), Some(tr::text_conflict()));
        assert!(panel.modified(cx));
        assert_eq!(disk.0.lock().unwrap().files.len(), 2);
        w.render_frame(cx);
        w.click("text-compare", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        let diff = panel.diff.as_ref().unwrap();
        assert_eq!(diff.line(0), "other\n");
        assert_eq!(diff.line(1), "second\n");
        assert_eq!(diff.line(2), "третья");
        assert!(w.find("compare-back").visible());
        w.press("ctrl-s", cx);
        w.press("escape", cx);
        w.render_frame(cx);
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.original.as_ref().unwrap().text(), "first\n");
        assert_eq!(panel.field.read(cx).value().as_ref(), "second\nтретья");
        assert!(panel.diff.is_none() && panel.modified(cx));
        w.click("text-copy", cx);
        w.render_frame(cx);
        w.input("link", cx);
        w.click("text-save-copy", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.error.as_deref(), Some(tr::file_exists()));
        assert!(panel.mode == super::Mode::Name);
        assert_eq!(panel.filename.read(cx).value().as_ref(), "link");
        w.render_frame(cx);
        w.press("ctrl-a", cx);
        w.input("copy.txt", cx);
        w.press("ctrl-s", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update(|cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert!(panel.saved, "{:?}", panel.error);
        assert_eq!(panel.name, "copy.txt");
        let s = disk.0.lock().unwrap();
        assert_eq!(s.replaced, 0);
        assert_eq!(s.files.len(), 3);
        assert_eq!(s.files["/app.txt"].0, b"other\r\n");
        assert_eq!(
            s.files["/copy.txt"],
            ("second\r\nтретья".as_bytes().to_vec(), 0o100600)
        );
        view.read(cx).current().unwrap().session.disconnect();
    });
}

#[gpui_kit::test]
fn language_change_preserves_the_filename_and_unsaved_text(cx: &mut TestAppContext) {
    let _language = crate::workspace::tests::lock_language();
    let (_rt, _disk, view, handle) = open(cx, true, false);
    let original = tr::Language::current();
    let next = match original {
        tr::Language::English => tr::Language::Russian,
        tr::Language::Russian => tr::Language::English,
    };
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.click("text-copy", cx);
        w.render_frame(cx);
        w.input("новый", cx);
        next.activate();
        view.update(cx, |v, cx| {
            v.refresh_text(tr::Preference::Fixed(next), w, cx)
        });
        w.render_frame(cx);
        assert_eq!(w.find("text-name").placeholder(), Some(tr::file_name()));
        w.input(".txt", cx);
        let editor = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(editor.filename.read(cx).value().as_ref(), "новый.txt");
        assert_eq!(editor.field.read(cx).value().as_ref(), "second\nтретья");
        assert!(editor.modified(cx));
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
}

#[gpui_kit::test]
fn saving_a_snapshot_does_not_replace_late_edits(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, true, false);
    cx.update_window(handle, |_, w, cx| {
        w.press("ctrl-s", cx);
        let field = view.read(cx).text_editor.as_ref().unwrap().field.clone();
        field.update(cx, |field, cx| field.set_value("late", w, cx));
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert!(panel.error.is_none());
        assert!(!panel.saved && panel.modified(cx));
        assert_eq!(panel.field.read(cx).value().as_ref(), "late");
        assert_eq!(disk.0.lock().unwrap().replaced, 1);
        w.render_frame(cx);
        w.click("text-reload", cx);
        w.render_frame(cx);
        w.click("text-discard", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update(|cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert!(!panel.modified(cx));
        assert_eq!(panel.field.read(cx).value().as_ref(), "second\nтретья");
        view.read(cx).current().unwrap().session.disconnect();
    });
}

#[gpui_kit::test]
fn unsupported_replace_and_disconnect_leave_edits_available(cx: &mut TestAppContext) {
    let (rt, disk, view, handle) = open(cx, false, false);
    cx.update_window(handle, |_, w, cx| w.click("text-save", cx))
        .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.error.as_deref(), Some(tr::text_save_copy()));
        assert!(panel.modified(cx));
        w.render_frame(cx);
        w.click("text-reload", cx);
        w.render_frame(cx);
        w.click("text-cancel", cx);
        view.read(cx).current().unwrap().session.disconnect();
    })
    .unwrap();
    wait(cx, &rt, &view, |v| v.current().unwrap().state.closed());
    cx.update_window(handle, |_, w, cx| {
        let panel = view.read(cx).text_editor.as_ref().unwrap();
        assert_eq!(panel.field.read(cx).value().as_ref(), "second\nтретья");
        assert!(view.read(cx).has_sessions());
        assert_eq!(disk.0.lock().unwrap().files["/app.txt"].0, b"first\r\n");
        assert_eq!(disk.0.lock().unwrap().files.len(), 2);
        w.render_frame(cx);
        w.click("text-close", cx);
        w.render_frame(cx);
        w.click("text-discard", cx);
        assert!(view.read(cx).text_editor.is_none());
    })
    .unwrap();
}

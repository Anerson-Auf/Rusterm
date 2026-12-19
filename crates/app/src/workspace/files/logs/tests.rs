use super::{AppContext, FileAction, Layout, Notice, Profile, Profiles, Target, Workspace, tr};
use crate::workspace::tests::ssh::{first, serve, text::Disk, wait};
use gpui_kit::{TestAppContext, test::TestWindowExt};

fn settled(v: &Workspace) -> bool {
    v.log_viewer.as_ref().is_some_and(|p| p.loading.is_none())
}

#[gpui_kit::test]
fn read_bounded_pages_over_ssh_and_keep_the_last_valid_block(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let disk = Disk::new(false);
    let text = format!("FIRST\n{}END\n", "строка\r\n".repeat(90_000));
    let size = text.len() as u64;
    disk.0.lock().unwrap().files.get_mut("/app.txt").unwrap().0 = text.into_bytes();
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

        w.click(("remote-actions", 0usize), cx);
        w.render_frame(cx);
        w.click("remote-edit-text", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    let block = |v: &Workspace| {
        let p = v.log_viewer.as_ref().unwrap();
        assert_eq!(p.error, None);
        p.block.clone().unwrap()
    };
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let b = block(view.read(cx));
        assert!(b.page.start > 0);
        assert_eq!(b.page.end, size);
        assert!(b.page.text.ends_with("END\n"));
        assert!(w.find(("log-row", b.lines.len() - 1)).visible());
        assert!(w.try_find(("log-row", 0usize)).is_none());
        assert!(disk.0.lock().unwrap().read_bytes <= 65540);
        w.press("ctrl-f", cx);
        w.render_frame(cx);
        w.input("END", cx);
        w.press("enter", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        let p = view.read(cx).log_viewer.as_ref().unwrap();
        assert_eq!(
            p.search.as_ref().unwrap().line,
            Some(p.block.as_ref().unwrap().lines.len() - 1)
        );
        w.render_frame(cx);
        w.press("escape", cx);
        assert!(view.read(cx).log_viewer.as_ref().unwrap().find.is_none());
        w.press("home", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    let end = cx
        .update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            let b = block(view.read(cx));
            assert!(w.find(("log-row", 0usize)).visible());
            assert!(b.page.text.starts_with("FIRST\nстрока\n"));
            assert_eq!(b.page.start, 0);
            w.click("log-after", cx);
            b.page.end
        })
        .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let b = block(view.read(cx));
        assert_eq!(b.page.start, end);
        assert!(b.page.text.contains("строка\n"));
        w.press("pageup", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(block(view.read(cx)).page.end, end);
        disk.0
            .lock()
            .unwrap()
            .files
            .get_mut("/app.txt")
            .unwrap()
            .0
            .extend_from_slice(b"NEW\n");
        w.press("f5", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(block(view.read(cx)).page.text.ends_with("END\nNEW\n"));
        w.click("log-follow", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    let read = disk.0.lock().unwrap().read_bytes;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    wait(cx, &rt, &view, settled);
    assert_eq!(disk.0.lock().unwrap().read_bytes - read, 32);
    disk.0
        .lock()
        .unwrap()
        .files
        .get_mut("/app.txt")
        .unwrap()
        .0
        .extend_from_slice(b"LAST\n");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    wait(cx, &rt, &view, settled);
    cx.update(|cx| {
        assert!(block(view.read(cx)).page.text.ends_with("LAST\n"));
        assert!(!view.read(cx).log_viewer.as_ref().unwrap().rotated);
    });
    disk.0.lock().unwrap().files.get_mut("/app.txt").unwrap().0 = b"reopened\n".to_vec();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).log_viewer.as_ref().unwrap().rotated);
        assert_eq!(block(view.read(cx)).page.text, "reopened\n");
        w.click("log-follow", cx);
    })
    .unwrap();
    let read = disk.0.lock().unwrap().read_bytes;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(10));
    cx.run_until_parked();
    assert_eq!(disk.0.lock().unwrap().read_bytes, read);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).log_viewer.as_ref().unwrap().follow.is_none());
        disk.0.lock().unwrap().files.get_mut("/app.txt").unwrap().0 = vec![0];
        w.click("log-tail", cx);
    })
    .unwrap();
    wait(cx, &rt, &view, settled);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let panel = view.read(cx).log_viewer.as_ref().unwrap();
        assert_eq!(panel.error.as_deref(), Some(tr::log_invalid()));
        assert!(
            panel
                .block
                .as_ref()
                .unwrap()
                .page
                .text
                .ends_with("reopened\n")
        );
        w.press("escape", cx);
        assert!(view.read(cx).log_viewer.is_none());
        assert!(view.read(cx).text_editor.is_none());
        assert_eq!(disk.0.lock().unwrap().replaced, 0);
    })
    .unwrap();
}

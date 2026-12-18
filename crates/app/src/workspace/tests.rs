use super::{Profile, Profiles, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, px, size};
use gpui_kit::{base::Root, test::TestWindowExt};

#[gpui_kit::test]
fn connection_form_and_terminal_layout(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::appearance::apply(super::appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for (width, height) in [(580., 430.), (1140., 744.)] {
        let mut view = None;
        let handle = cx.open_window(size(px(width), px(height)), |window, cx| {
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
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let host = window.find("host");
            assert!(host.visible());
            assert!(host.bounds().right() <= window.find("port").bounds().left());
            assert!(window.find("port").bounds().right() <= px(width));
            window.click("equipment", cx);
            window.render_frame(cx);
            assert!(window.find("equipment-password").bounds().right() <= px(width));
            assert!(
                window.find("equipment-user").bounds().right()
                    <= window.find("equipment-password").bounds().left()
            );
            view.update(cx, |workspace, cx| {
                workspace.equipment.rows = (0..1000)
                    .map(|_| {
                        (
                            rusterm_session::equipment::Device {
                                ip: "2001:db8::1".parse().unwrap(),
                                name: "a".repeat(200),
                            },
                            rusterm_session::equipment::Status::Untrusted,
                        )
                    })
                    .collect();
                cx.notify();
            });
            window.render_frame(cx);
            let action = window.find(("device-ssh", 0usize));
            assert!(
                action.visible() && action.bounds().right() <= px(width),
                "{width} {:?} visible {}",
                action.bounds(),
                action.visible()
            );
            window.press("escape", cx);
            window.render_frame(cx);
            window.click("host", cx);
            window.input(&"a".repeat(240), cx);
            assert_eq!(window.find("host").value(), Some("a".repeat(240).as_str()));
            assert_eq!(window.find("port").value(), Some("22"));
            if height > 600. {
                window.click("connect", cx);
                assert!(view.read(cx).tabs.is_empty());
            }
            view.update(cx, |workspace, cx| {
                workspace.start(Target::Local, window, cx);
                let tab = workspace.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.screen.feed(b"Welcome");
                tab.profile = Some(Profile {
                    host: "host".repeat(100),
                    port: 22,
                    user: "user".into(),
                    key: None,
                });
                tab.files.layout = super::files::Layout::Together;
                tab.files.loaded(rusterm_sftp_engine::Listing {
                    path: "/".into(),
                    entries: (0..1000)
                        .map(|i| rusterm_sftp_engine::Entry {
                            name: format!("{i}-{}", "x".repeat(240)),
                            directory: i % 2 == 1,
                            size: 45600000000,
                        })
                        .collect(),
                    skipped: 0,
                });
            });
            window.render_frame(cx);
            let cells = view.read(cx).current().unwrap().screen.size();
            assert!(cells.cols >= 25 && cells.rows >= 10, "{cells:?}");
            assert!(window.find("upload").bounds().right() <= px(width));
            assert!(window.find(("download", 0usize)).bounds().right() <= px(width));
            view.update(cx, |workspace, cx| {
                let files = &mut workspace.current_mut().unwrap().files;
                files.loaded(rusterm_sftp_engine::Listing {
                    path: "/var/log".into(),
                    entries: vec![],
                    skipped: 0,
                });
                cx.notify();
            });
            window.click("remote-back", cx);
            view.update(cx, |workspace, cx| {
                let files = &mut workspace.current_mut().unwrap().files;
                files.failed("Permission denied".into());
                assert_eq!(files.list.as_ref().unwrap().path, "/var/log");
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("remote-back").visible());
            window.click("terminal-only", cx);
            window.render_frame(cx);
            assert!(view.read(cx).current().unwrap().screen.size().cols > cells.cols);
            window.press("ctrl-shift-t", cx);
            assert!(window.find("host").visible());
        })
        .unwrap();
    }
}

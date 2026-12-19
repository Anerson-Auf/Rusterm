pub(super) mod ssh;
use super::{Profile, Profiles, Target, Workspace};
use gpui_kit::{AppContext, TestAppContext, px, size};
use gpui_kit::{base::Root, test::TestWindowExt};

pub(super) struct LanguageGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    language: rusterm_i18n::Language,
    locale: String,
}

impl Drop for LanguageGuard {
    fn drop(&mut self) {
        self.language.activate();
        gpui_kit::component::set_locale(&self.locale);
    }
}

// Both the session workers and GPUI read process-wide language settings.
pub(super) fn lock_language() -> LanguageGuard {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LanguageGuard {
        _lock: LOCK.lock().unwrap_or_else(|e| e.into_inner()),
        language: rusterm_i18n::Language::current(),
        locale: gpui_kit::component::locale().to_string(),
    }
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::appearance::apply(super::appearance::default_palette(), cx);
    });
}

#[gpui_kit::test]
fn local_folder_jumps_skip_failed_visits(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, NavigationDirection, test::ClickOptions};
    use std::path::Path;
    init(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(900.), px(610.)), |w, cx| {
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let first = root.join("src");
    let second = root.join("assets");
    cx.update_window(handle.into(), |_, w, cx| {
        view.update(cx, |this, cx| {
            this.start(Target::Local, w, cx);
            let tab = this.current_mut().unwrap();
            tab.profile = Some(Profile {
                host: "node-01".into(),
                port: 22,
                user: "ops".into(),
                key: None,
            });
            tab.state = rusterm_session::SessionState::Ready;
            tab.files.layout = super::files::Layout::Files;
        });
        w.render_frame(cx);
        w.click("local-path", cx);
        w.input(first.to_str().unwrap(), cx);
        w.press("enter", cx);
    })
    .unwrap();
    for (before, target) in [
        (first.as_path(), Some(second.as_path())),
        (second.as_path(), Some(root.join("Cargo.toml").as_path())),
        (second.as_path(), None),
    ] {
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click("local-path", cx);
            assert_eq!(w.find("location-input").value(), before.to_str());
            if let Some(path) = target {
                w.input(path.to_str().unwrap(), cx);
                w.click("location-open", cx);
            } else {
                w.press("escape", cx);
                assert_eq!(
                    view.read(cx).current().unwrap().files.layout,
                    super::files::Layout::Files
                );
                w.click("local-back", cx);
            }
        })
        .unwrap();
    }
    for (path, advance) in [(&first, true), (&second, false)] {
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click("local-path", cx);
            assert_eq!(w.find("location-input").value(), path.to_str());
            w.click("location-cancel", cx);
            if advance {
                w.click_with_options(
                    "local-pane",
                    ClickOptions::new()
                        .with_button(MouseButton::Navigate(NavigationDirection::Forward)),
                    cx,
                );
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn connection_form_and_terminal_layout(cx: &mut TestAppContext) {
    init(cx);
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
                    Default::default(),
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
                workspace.equipment.replace_devices((0..1000).map(|_| {
                    (
                        rusterm_session::equipment::Device {
                            ip: "2001:db8::1".parse().unwrap(),
                            name: "a".repeat(200),
                        },
                        rusterm_session::equipment::Status::Untrusted,
                    )
                }));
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
                            hidden: false,
                            stamp: None,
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
            window.render_frame(cx);
            assert!(window.find("remote-path").bounds().size.width >= px(48.));
            if width > 900. {
                window.click("local-path", cx);
                window.input("Downloads", cx);
                window.press("enter", cx);
                assert!(view.read(cx).current().unwrap().files.editing());
                window.press("escape", cx);
            }
            window.click("remote-path", cx);
            window.render_frame(cx);
            assert_eq!(window.find("location-input").value(), Some("/var/log"));
            assert!(window.find("location-input").bounds().size.width > px(100.));
            assert!(window.find("location-cancel").bounds().right() <= px(width));
            window.input("logs", cx);
            window.press("enter", cx);
            assert!(view.read(cx).current().unwrap().files.editing());
            window.press("escape", cx);
            assert!(!view.read(cx).current().unwrap().files.editing());
            if width > 900. {
                window.click_with_options(
                    "remote-pane",
                    gpui_kit::test::ClickOptions::new().with_button(
                        gpui_kit::MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    ),
                    cx,
                );
            } else {
                window.click("remote-path", cx);
                window.input("/srv/agent", cx);
                assert_eq!(window.find("location-input").value(), Some("/srv/agent"));
                window.press("enter", cx);
            }
            assert!(!view.read(cx).current().unwrap().files.editing());
            assert!(view.read(cx).current().unwrap().session.files.is_full());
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

#[gpui_kit::test]
fn local_tab_button_and_shortcut_bypass_the_connection_form(cx: &mut TestAppContext) {
    init(cx);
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
                    Default::default(),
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
            let local = window.find("new-local");
            assert!(local.visible());
            assert!(local.bounds().right() <= window.find("new").bounds().left());
            assert!(window.find("new").bounds().right() <= px(width));
            window.click("new-local", cx);
            window.render_frame(cx);
            let v = view.read(cx);
            assert_eq!(v.tabs.len(), 1);
            let tab = v.current().unwrap();
            assert!(tab.profile.is_none() && tab.session.serial.is_none());
            assert!(window.try_find("host").is_none());
            window.click("new", cx);
            window.render_frame(cx);
            assert!(window.find("host").visible());
            window.press("ctrl-shift-l", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).tabs.len(), 2);
            assert_eq!(view.read(cx).active, Some(1));
            window.press("ctrl-shift-t", cx);
            window.render_frame(cx);
            assert!(window.find("host").visible());
            assert_eq!(view.read(cx).tabs.len(), 2);
        })
        .unwrap();
    }
}

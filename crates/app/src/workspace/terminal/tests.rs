use super::super::{Hint, Profiles, Target, Workspace, appearance};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, px, size, test::TestWindowExt,
};
use std::time::Instant;

fn workspace(
    cx: &mut TestAppContext,
) -> (tokio::runtime::Runtime, Entity<Workspace>, AnyWindowHandle) {
    workspace_size(cx, 1140., 744., Profiles::default())
}

fn workspace_size(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    profiles: Profiles,
) -> (tokio::runtime::Runtime, Entity<Workspace>, AnyWindowHandle) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    // The runtime stays parked. Tests supply VT output directly.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(width), px(height)), |w, cx| {
        let workspace = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
                Ok(profiles),
                Default::default(),
                w,
                cx,
            )
        });
        view = Some(workspace.clone());
        Root::new(workspace, w, cx)
    });
    (runtime, view.unwrap(), handle.into())
}

#[gpui_kit::test]
fn split_terminals_resize_and_only_the_focused_pane_receives_input(cx: &mut TestAppContext) {
    use gpui_kit::point;
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for id in 0..4 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.screen.feed(format!("shell-{id}").as_bytes());
            }
        });
        w.render_frame(cx);
        w.click(("tab", 0usize), cx);
        w.render_frame(cx);
        let full = view.read(cx).tabs[0].screen.size();
        w.click("split-right", cx);
        w.render_frame(cx);
        assert!(w.find("cancel-split").visible());
        w.press("enter", cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find_all("cancel-split").is_empty());
        w.click("split-right", cx);
        w.render_frame(cx);
        w.click(("tab", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(1));
        assert!(view.read(cx).pane_visible(0));
        assert!(view.read(cx).pane_visible(1));
        assert!(!view.read(cx).pane_visible(2));
        assert!(!view.read(cx).can_pair(3));
        assert!(w.try_find("split-terminal").is_none());
        let left = w.find(("terminal", 0usize)).bounds();
        let right = w.find(("terminal", 1usize)).bounds();
        assert!(left.right() <= right.left());
        assert!(view.read(cx).tabs[0].screen.size().cols < full.cols);
        assert!(view.read(cx).tabs[1].screen.size().cols < full.cols);
        let divider = w.find(("pane-divider", 0usize)).bounds().center();
        w.drag(divider, point(divider.x - px(90.), divider.y), cx);
        w.render_frame(cx);
        let resized = w.find(("terminal", 0usize)).bounds();
        assert!(resized.size.width < left.size.width - px(75.));
        w.click("split-below", cx);
        w.render_frame(cx);
        w.click(("tab", 2usize), cx);
        w.render_frame(cx);
        let top = w.find(("terminal", 1usize)).bounds();
        let bottom = w.find(("terminal", 2usize)).bounds();
        assert!(top.bottom() <= bottom.top() && top.left() == bottom.left());
        assert_eq!(w.find(("terminal", 0usize)).bounds(), resized);
        let divider = w.find(("pane-divider", 1usize)).bounds().center();
        w.drag(divider, point(divider.x, divider.y + px(45.)), cx);
        w.render_frame(cx);
        assert!(w.find(("terminal", 1usize)).bounds().bottom() > top.bottom() + px(35.));
        assert_eq!(w.find(("terminal", 0usize)).bounds(), resized);
        w.click(("terminal", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(1));
        w.click("zoom-pane", cx);
        w.render_frame(cx);
        assert!(w.find_all(("terminal", 0usize)).is_empty());
        assert!(!view.read(cx).pane_visible(2));
        assert_eq!(view.read(cx).tabs[1].screen.size(), full);
        w.press("ctrl-shift-enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).pane_visible(0));
        assert_eq!(w.find(("terminal", 0usize)).bounds(), resized);
        w.click(("tab", 3usize), cx);
        w.render_frame(cx);
        assert!(w.find_all(("terminal", 1usize)).is_empty());
        w.click(("tab", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find(("terminal", 0usize)).bounds(), resized);
        w.click(("detach-pane", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).tabs.len(), 4);
        assert!(w.find_all(("terminal", 2usize)).is_empty());
        assert!(w.find(("terminal", 1usize)).visible());
        w.click(("terminal", 1usize), cx);
        w.render_frame(cx);
        assert!(view.read(cx).focus.is_focused(w));
        w.press("enter", cx);
        for tab in &view.read(cx).tabs {
            let room = tab.session.write(vec![0; 2 * 1024 * 1024]);
            assert_eq!(room.is_err(), tab.id == 1, "input for tab {}", tab.id);
        }
        view.update(cx, |v, cx| v.remove(1, w, cx));
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(0));
        assert_eq!(view.read(cx).tabs[0].screen.size(), full);
        assert!(w.find_all("zoom-pane").is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn narrow_ssh_split_restores_the_group_after_viewing_files(cx: &mut TestAppContext) {
    use super::super::files::Layout;
    let (_runtime, view, handle) = workspace(cx);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for id in 0..2 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.profile = Some(rusterm_session::Profile {
                    host: format!("node-{id}"),
                    port: 22,
                    user: "ops".into(),
                    key: None,
                });
            }
        });
        w.render_frame(cx);
        w.click("split-below", cx);
        w.render_frame(cx);
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        assert!(w.find("files").bounds().right() <= px(580.));
        view.update(cx, |v, cx| {
            v.current_mut().unwrap().files.layout = Layout::Together;
            cx.notify();
        });
        w.render_frame(cx);
        assert!(
            w.find(("terminal", 0usize)).bounds().right() <= w.find("remote-pane").bounds().left()
        );
        assert!(w.find(("terminal", 1usize)).visible());
        view.update(cx, |v, cx| {
            v.current_mut().unwrap().files.layout = Layout::Files;
            cx.notify();
        });
        w.render_frame(cx);
        assert!(!view.read(cx).pane_visible(1));
        assert!(w.find_all(("terminal", 0usize)).is_empty());
        w.click("terminal-only", cx);
        w.render_frame(cx);
        assert!(view.read(cx).pane_visible(1));
        assert!(w.find(("terminal", 1usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn tab_strip_tracks_shortcuts_and_only_mounts_the_visible_range(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for _ in 0..100 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.screen.feed(b"background log");
            }
        });
        w.render_frame(cx);
        assert!(w.find(("tab", 99usize)).visible());
        assert!(w.find_all(("tab", 51usize)).is_empty());
        let mounted = (0..100usize)
            .filter(|i| !w.find_all(("tab", *i)).is_empty())
            .count();
        assert!(mounted < 12, "mounted {mounted} tab buttons");
        let tabs = &view.read(cx).tabs;
        assert!(tabs[..99].iter().all(|tab| tab.terminal.rows.is_empty()));
        assert!(tabs[99].terminal.retained > 0);
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(0));
        assert!(w.find(("tab", 0usize)).visible());
        assert!(w.find_all(("tab", 99usize)).is_empty());
        w.press("ctrl-shift-tab", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(99));
        assert!(w.find(("close", 99usize)).visible());
    })
    .unwrap();
    cx.simulate_window_resize(handle, size(px(580.), px(530.)));
    cx.simulate_window_scale_factor_change(handle, 1.25);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let close = w.find(("close", 99usize));
        assert!(close.visible() && close.bounds().right() <= w.find("new").bounds().left());
        assert_eq!(view.read(cx).tabs[99].terminal.metrics.scale, 1.25);
        view.update(cx, |v, _| {
            v.tabs[99].state = rusterm_session::SessionState::Disconnecting;
        });
        w.click(("close", 99usize), cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(98));
        assert!(w.find(("tab", 98usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn shortcut_changes_wait_for_a_successful_save(cx: &mut TestAppContext) {
    use crate::workspace::Binding;
    let temp = tempfile::tempdir().unwrap();
    let (_runtime, view, handle) =
        workspace_size(cx, 1140., 744., Profiles::open(temp.path()).unwrap());
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            v.current_mut().unwrap().state = rusterm_session::SessionState::Ready;
        });
        w.render_frame(cx);
        w.press("ctrl-shift-k", cx);
        w.render_frame(cx);
        assert!(w.find("save-keys").bounds().right() <= px(580.));
        w.click(("shortcut", Binding::Commands as usize), cx);
        for rejected in ["ctrl-shift-t", "ctrl-shift-v", "ctrl-c", "g"] {
            w.press(rejected, cx);
            w.render_frame(cx);
            assert_eq!(w.find("save-keys").disabled(), Some(true));
        }
        w.press("ctrl-shift-g", cx);
        w.click(("shortcut", Binding::Find as usize), cx);
        w.press("ctrl-shift-p", cx);
        assert_eq!(Binding::Commands.hint(cx), "Ctrl+Shift+P");
        w.click("save-keys", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        assert!(view.read(cx).shortcuts.is_none());
        assert_eq!(Binding::Commands.hint(cx), "Ctrl+Shift+G");
        assert_eq!(
            Profiles::open(temp.path())
                .unwrap()
                .settings
                .unwrap()
                .unwrap()
                .shortcuts
                .label(Binding::Find),
            "Ctrl+Shift+P"
        );
        assert_eq!(Binding::Find.hint(cx), "Ctrl+Shift+P");
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        assert!(w.find("terminal-query").visible());
        w.press("escape", cx);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        assert!(w.find("command-query").visible());
        w.press("ctrl-k", cx);
        assert!(view.read(cx).commands.is_none());
        w.press("ctrl-shift-g", cx);
        w.input("hotkeys", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.click("reset-keys", cx);
        w.press("escape", cx);
        assert_eq!(Binding::Commands.hint(cx), "Ctrl+Shift+G");
        assert!(view.read(cx).focus.is_focused(w));
        assert!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .write(vec![0; 2 * 1024 * 1024])
                .is_ok()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn failed_shortcut_save_keeps_existing_bindings(cx: &mut TestAppContext) {
    use crate::workspace::Binding;
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        w.press("ctrl-shift-k", cx);
        w.click(("shortcut", Binding::Commands as usize), cx);
        w.press("ctrl-shift-g", cx);
        w.click("save-keys", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).shortcuts.is_some());
        assert_eq!(Binding::Commands.hint(cx), "Ctrl+Shift+P");
        w.press("escape", cx);
        assert!(view.read(cx).shortcuts.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn palette_keeps_input_local_and_switches_by_tab_id(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for id in 1..=2 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.profile = Some(rusterm_session::Profile {
                    host: format!("node-{id}"),
                    user: "ops".into(),
                    port: 22,
                    key: None,
                });
            }
        });
        w.render_frame(cx);
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        w.input("missing", cx);
        w.press("enter", cx);
        assert!(view.read(cx).commands.is_some());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(view.read(cx).focus.is_focused(w));
        w.click("quick-open", cx);
        w.render_frame(cx);
        w.input("node-1", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).current().unwrap().label(), "ops@node-1");
        w.press("ctrl-shift-p", cx);
        w.render_frame(cx);
        w.input("node-2", cx);
        w.render_frame(cx);
        let id = view.read(cx).tabs[1].id;
        w.click(("command-tab", id), cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(id));
        w.press("ctrl-shift-p", cx);
        w.input("search", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.find("terminal-query").visible());
        w.press("escape", cx);
        for tab in &view.read(cx).tabs {
            assert!(tab.session.write(vec![0; 2 * 1024 * 1024]).is_ok());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn find_stays_local_and_does_not_resize_the_shell(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for _ in 0..2 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.screen.feed("error: 1\r\nok\r\nerror: 2".as_bytes());
            }
        });
        w.render_frame(cx);
        let initial_size = view.read(cx).current().unwrap().screen.size();
        let matched_row = |cx: &gpui_kit::App| {
            let screen = &view.read(cx).current().unwrap().screen;
            screen
                .runs(false)
                .iter()
                .find(|r| r.style.bg == screen.colors().selection)
                .map(|r| r.row)
        };
        w.press("ctrl-shift-f", cx);
        w.render_frame(cx);
        assert!(w.find("terminal-query").visible());
        w.input("error", cx);
        w.press("enter", cx);
        assert_eq!(matched_row(cx), Some(0));
        w.press("shift-enter", cx);
        assert_eq!(matched_row(cx), Some(2));
        w.click("next-match", cx);
        assert_eq!(matched_row(cx), Some(0));
        w.click("previous-match", cx);
        assert_eq!(matched_row(cx), Some(2));
        assert_eq!(view.read(cx).current().unwrap().screen.size(), initial_size);
        w.press("ctrl-shift-f", cx);
        w.input("ERROR", cx);
        w.press("enter", cx);
        assert_eq!(matched_row(cx), None);
        w.click("match-case", cx);
        assert_eq!(matched_row(cx), Some(0));
        w.press("shift-enter", cx);
        assert_eq!(matched_row(cx), Some(2));
        w.click("match-case", cx);
        assert_eq!(matched_row(cx), None);
        w.press("ctrl-shift-f", cx);
        w.input("missing", cx);
        w.press("enter", cx);
        assert_eq!(matched_row(cx), None);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(view.read(cx).focus.is_focused(w));
        assert!(view.read(cx).find.is_none());
        // With the runtime parked, even one stray byte would overflow this write.
        assert!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .write(vec![0; 2 * 1024 * 1024])
                .is_ok()
        );
        w.click("terminal-find", cx);
        w.input("separate", cx);
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(0));
        assert!(view.read(cx).find.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn terminal_clicks_and_menu_share_the_keyboard_clipboard_rules(cx: &mut TestAppContext) {
    use gpui_kit::{
        ClipboardItem, InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, point,
    };
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = rusterm_session::SessionState::Ready;
            tab.screen.feed("  привет мир\r\nsecond".as_bytes());
        });
        w.render_frame(cx);
    })
    .unwrap();
    let click = |cx: &mut TestAppContext, button, click_count, shift| {
        cx.update_window(handle, |_, w, cx| {
            let position = view.read(cx).current().unwrap().origin + point(px(28.), px(5.));
            let modifiers = Modifiers {
                shift,
                ..Default::default()
            };
            w.dispatch_event(
                MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            w.render_frame(cx);
            w.dispatch_event(
                MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                }
                .to_platform_input(),
                cx,
            );
            w.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let press = |cx: &mut TestAppContext, keys: &str| {
        for key in keys.split_whitespace() {
            cx.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                w.press(key, cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    let selection = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).current().unwrap().screen.selected())
    };
    let clipboard = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };
    let pending = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .pending_bytes
        })
    };
    click(cx, MouseButton::Left, 2, false);
    assert_eq!(selection(cx).as_deref(), Some("привет"));
    press(cx, "ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some("привет"));
    assert_eq!(pending(cx), 0);
    click(cx, MouseButton::Left, 1, false);
    press(cx, "ctrl-shift-c");
    assert_eq!(pending(cx), 0);
    press(cx, "ctrl-c");
    assert_eq!(pending(cx), 1);
    assert_eq!(clipboard(cx).as_deref(), Some("привет"));
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    click(cx, MouseButton::Left, 2, false);
    click(cx, MouseButton::Right, 1, false);
    press(cx, "down enter");
    assert_eq!(clipboard(cx).as_deref(), Some("привет"));
    click(cx, MouseButton::Left, 3, false);
    press(cx, "ctrl-shift-c");
    assert_eq!(clipboard(cx).as_deref(), Some("  привет мир\n"));
    press(cx, "shift-f10 up enter");
    assert!(selection(cx).unwrap().contains("second"));
    click(cx, MouseButton::Right, 1, false);
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo".into())));
    press(cx, "down down enter");
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("paste-confirm").visible());
    })
    .unwrap();
    press(cx, "escape");
    view.update(cx, |v, _| {
        let tab = v.current_mut().unwrap();
        tab.screen.with(rusterm_terminal::Screen::bottom);
        tab.screen.feed(b"\x1b[?1002h");
    });
    click(cx, MouseButton::Left, 2, false);
    assert_eq!(selection(cx), None);
    click(cx, MouseButton::Left, 2, true);
    assert_eq!(selection(cx).as_deref(), Some("привет"));
}

#[gpui_kit::test]
fn paste_preview_requires_the_original_active_session(cx: &mut TestAppContext) {
    use gpui_kit::ClipboardItem;
    let (_runtime, view, handle) = workspace(cx);
    cx.simulate_window_resize(handle, size(px(580.), px(430.)));
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for _ in 0..2 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.screen.feed(b"original");
            }
        });
        w.render_frame(cx);
        view.update(cx, |v, _| {
            let tab = v.current_mut().unwrap();
            tab.screen.with(|screen| {
                screen.select(0, 0, false, true, false);
                screen.select(7, 0, true, false, false);
            });
        });
        cx.write_to_clipboard(ClipboardItem::new_string("one\r\ntwo\t2\n".into()));
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        assert!(w.find("input-state").visible());
        assert_eq!(w.find("input-state").value(), Some("one\ntwo\t2\n"));
        assert!(w.find("paste-confirm").bounds().bottom() <= px(430.));
        w.press("ctrl-a", cx);
        w.input("changed", cx);
        w.press("enter", cx);
        w.input("line", cx);
        w.render_frame(cx);
        assert_eq!(w.find("input-state").value(), Some("changed\nline"));
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .pending_bytes,
            0
        );
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .screen
                .selected()
                .as_deref(),
            Some("original")
        );
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
        assert!(view.read(cx).current().unwrap().screen.selected().is_some());
        w.press("shift-insert", cx);
        w.render_frame(cx);
        view.update(cx, |v, _| v.current_mut().unwrap().session.id.0 += 1000);
        w.click("paste-confirm", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
        assert!(view.read(cx).current().unwrap().screen.selected().is_some());
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        assert_eq!(view.read(cx).active, Some(0));
        assert!(view.read(cx).paste.is_none());
        w.press("ctrl-tab", cx);
        w.render_frame(cx);
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("different\n".into()));
        w.click("paste-confirm", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
        assert!(view.read(cx).current().unwrap().screen.selected().is_none());
        assert_eq!(
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .pending_bytes,
            b"one\rtwo\t2".len()
        );
        cx.write_to_clipboard(ClipboardItem::new_string("single line".into()));
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
        cx.write_to_clipboard(ClipboardItem::new_string("row\n".repeat(10_000)));
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        assert!(w.find("paste-cancel").visible());
        w.click("paste-cancel", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn paste_editor_sends_only_reviewed_input_and_checks_the_terminal_mode(cx: &mut TestAppContext) {
    use gpui_kit::ClipboardItem;
    let (_runtime, view, handle) = workspace_size(cx, 520., 400., Profiles::default());
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = rusterm_session::SessionState::Ready;
            tab.screen.feed(b"\x1b[?2004h");
        });
        let pending = |cx: &gpui_kit::App| {
            view.read(cx)
                .current()
                .unwrap()
                .session
                .input_stats()
                .pending_bytes
        };
        w.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("not sent".into()));
        w.press("ctrl-alt-v", cx);
        w.render_frame(cx);
        assert!(w.find("paste-plain").visible());
        assert!(w.find("paste-confirm").bounds().bottom() <= px(400.));
        assert!(w.find("paste-confirm").bounds().right() <= px(520.));
        w.press("ctrl-a", cx);
        w.input("echo \u{202e}unsafe", cx);
        w.press("ctrl-enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_some());
        assert_eq!(pending(cx), 0);
        w.press("ctrl-a", cx);
        w.input("echo 'a\nb'\n", cx);
        w.click("paste-plain", cx);
        w.render_frame(cx);
        w.press("ctrl-enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_none());
        let first = b"echo 'a\rb'".len();
        assert_eq!(pending(cx), first);
        cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\r\n".into()));
        w.press(
            if cfg!(windows) {
                "ctrl-v"
            } else {
                "ctrl-shift-v"
            },
            cx,
        );
        w.render_frame(cx);
        assert_eq!(pending(cx), first);
        w.press("ctrl-enter", cx);
        w.render_frame(cx);
        let total = first + b"\x1b[200~a\nb\x1b[201~".len();
        assert_eq!(pending(cx), total);
        cx.write_to_clipboard(ClipboardItem::new_string("x".repeat(256)));
        w.press("shift-insert", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_some());
        view.read(cx).current().unwrap().screen.feed(b"\x1b[?2004l");
        w.press("ctrl-enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).paste.is_some());
        assert_eq!(pending(cx), total);
        w.press("escape", cx);
        w.render_frame(cx);
        view.read(cx).current().unwrap().screen.feed(b"\x1b[?1049h");
        w.press("ctrl-v", cx);
        assert_eq!(pending(cx), total + 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn paste_keeps_the_draft_and_session_when_the_queue_is_full(cx: &mut TestAppContext) {
    use gpui_kit::ClipboardItem;
    use rusterm_session::appearance::Palette;
    let (_runtime, view, handle) = workspace_size(cx, 390., 460., Profiles::default());
    cx.update_window(handle, |_, w, cx| {
        appearance::apply(
            Palette::from_values([0xf1f3f5, 0xffffff, 0x1c2936, 0x245d9c, 0xf9fafc, 0x182b3e]),
            cx,
        );
        let capacity = 2 * 1024 * 1024;
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = rusterm_session::SessionState::Ready;
            tab.profile = Some(rusterm_session::Profile {
                host: "long-host".repeat(25),
                user: "ops".into(),
                port: 22,
                key: None,
            });
            tab.screen.feed(b"\x1b[?2004h");
            tab.session.write(vec![b'x'; capacity]).unwrap();
        });
        w.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("echo x".into()));
        w.press("ctrl-shift-v", cx);
        w.render_frame(cx);
        assert_eq!(w.find("input-state").value(), Some("echo x"));
        w.press("ctrl-a", cx);
        w.input("changed\ntext", cx);
        w.press("ctrl-enter", cx);
        w.render_frame(cx);
        assert_eq!(w.find("input-state").value(), Some("changed\ntext"));
        let confirm = w.find("paste-confirm").bounds();
        assert!(confirm.right() <= px(390.) && confirm.bottom() <= px(460.));
        assert!(w.find("input-state").bounds().bottom() <= confirm.top());
        let stats = view.read(cx).current().unwrap().session.input_stats();
        assert_eq!(stats.pending_bytes, capacity);
        assert_eq!(stats.discarded_bytes, 0);
        w.press("escape", cx);
        w.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        w.press("ctrl-alt-v", cx);
        w.render_frame(cx);
        assert_eq!(w.find("input-state").value(), Some(""));
        w.press("ctrl-enter", cx);
        assert!(view.read(cx).paste.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn fractional_dpi_keeps_selection_and_size_reports_on_the_same_grid(cx: &mut TestAppContext) {
    use gpui_kit::{InputEvent, Modifiers, MouseButton, MouseDownEvent, point};
    use rusterm_session::appearance::{Appearance, Typography};

    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        appearance::apply(
            Appearance {
                palette: appearance::default_palette(),
                typography: Typography {
                    size: 23,
                    gap: 5,
                    ..Default::default()
                },
            },
            cx,
        );
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = rusterm_session::SessionState::Ready;
        });
    })
    .unwrap();
    for scale in [1.0, 1.25, 1.5, 2.] {
        cx.simulate_window_scale_factor_change(handle, scale);
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            let origin = view.read(cx).current().unwrap().origin;
            let position = view.update(cx, |v, _| {
                let tab = v.current_mut().unwrap();
                let metrics = &tab.terminal.metrics;
                assert_eq!(metrics.scale, scale);
                assert_eq!(metrics.size, 23.);
                let cell = metrics.cell * scale;
                let line = metrics.line * scale;
                assert!((cell - cell.round()).abs() < 0.001);
                assert!((line - line.round()).abs() < 0.001);
                let grid = tab.screen.size();
                let width = grid.cols * cell.round() as u16;
                let height = grid.rows * line.round() as u16;
                assert_eq!(
                    tab.screen.feed(b"\x1b[14t"),
                    format!("\x1b[4;{height};{width}t").as_bytes()
                );
                tab.screen.feed(b"\x1b[2J\x1b[6;21Htarget");
                origin + point(px(21.3 * metrics.cell), px(5.5 * metrics.line))
            });
            w.render_frame(cx);
            w.dispatch_event(
                MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    modifiers: Modifiers::default(),
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            w.render_frame(cx);
            assert_eq!(
                view.read(cx)
                    .current()
                    .unwrap()
                    .screen
                    .selected()
                    .as_deref(),
                Some("target")
            );
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn colored_output_limits_cached_layouts_without_dropping_text(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            let tab = v.current_mut().unwrap();
            tab.state = rusterm_session::SessionState::Ready;
        });
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            let screen = &mut v.current_mut().unwrap().screen;
            let row = "\x1b[31ma\x1b[32mb".repeat(50);
            for line in 1..=20 {
                screen.feed(format!("\x1b[{line};1H{row}").as_bytes());
            }
            cx.notify();
        });
        w.render_frame(cx);
        let cache = &view.read(cx).current().unwrap().terminal;
        assert_eq!(cache.retained, super::MAX_LINES);
        assert_eq!(
            cache
                .rows
                .iter()
                .flatten()
                .filter(|s| !matches!(s.text, super::Glyphs::Blank))
                .count(),
            2000
        );
        view.update(cx, |v, cx| {
            v.current_mut().unwrap().screen.feed(b"\x1b[2J\x1b[H");
            cx.notify();
        });
        w.render_frame(cx);
        assert_eq!(view.read(cx).current().unwrap().terminal.retained, 0);
    })
    .unwrap();
}

#[gpui_kit::test]
fn unchanged_colored_prefix_reuses_its_layout_when_the_counter_changes(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            v.current_mut().unwrap().state = rusterm_session::SessionState::Ready;
        });
        w.render_frame(cx);
        for (prefix, expected) in [(31, 2), (31, 1), (32, 2)] {
            view.update(cx, |v, cx| {
                let tab = v.current_mut().unwrap();
                tab.terminal.shaped = 0;
                let data = format!("\r\x1b[{prefix}mcount\x1b[0m {expected}");
                tab.screen.feed(data.as_bytes());
                cx.notify();
            });
            w.render_frame(cx);
            let cache = &view.read(cx).current().unwrap().terminal;
            assert_eq!(cache.shaped, expected);
            assert_eq!(cache.retained, 2);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn painting_consumes_only_the_latest_worker_rows(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.start(Target::Local, w, cx);
            v.current_mut().unwrap().state = rusterm_session::SessionState::Ready;
        });
        w.render_frame(cx);
        let parser = view.read(cx).current().unwrap().screen.clone();
        let parse = |bytes: &'static [u8]| {
            let parser = parser.clone();
            std::thread::spawn(move || parser.parse(vec![bytes.into()], true))
                .join()
                .unwrap()
        };
        parse(b"original\r\nsecond");
        parse(b"\x1b[H\x1b[2Knew");
        view.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        let cache = &view.read(cx).current().unwrap().terminal;
        for (row, expected) in cache.rows.iter().zip(["new", "second"]) {
            let super::Glyphs::Cached(line) = &row[0].text else {
                panic!("missing layout for {expected}");
            };
            assert_eq!(line.text.trim_end(), expected);
        }
        parse(b"\x1b[2J\x1b[H");
        view.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        assert_eq!(view.read(cx).current().unwrap().terminal.retained, 0);
    })
    .unwrap();
}

#[gpui_kit::test]
#[ignore = "measures GPUI test frames with 30 populated terminal tabs"]
fn measure_terminal_frames(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        for i in 0..30 {
            view.update(cx, |v, cx| {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
            });
            w.render_frame(cx);
            view.update(cx, |v, cx| {
                let tab = v.current_mut().unwrap();
                let rows = tab.screen.size().rows;
                for line in 1..=rows {
                    let prefix = format!("\x1b[{line};1H\x1b[32mOK\x1b[0m");
                    let text = format!(
                        "{prefix}  node {i:02}  worker {line:02}  08:14:03  local queue empty"
                    );
                    tab.screen.feed(text.as_bytes());
                }
                cx.notify();
            });
            w.render_frame(cx);
        }

        let size = view.read(cx).current().unwrap().screen.size();
        eprintln!(
            "{}x{} cells, scale {}",
            size.cols,
            size.rows,
            w.scale_factor()
        );
        for case in ["cold rows", "unchanged", "cursor row", "switch", "scroll"] {
            let mut timings = Vec::new();
            let mut prepare = Vec::new();
            let mut paint = Vec::new();
            for frame in 0..120 {
                let start = Instant::now();
                view.update(cx, |v, cx| {
                    match case {
                        "cold rows" => v.current_mut().unwrap().terminal.rows.clear(),
                        "unchanged" => {}
                        "cursor row" => {
                            let text = format!("\rprogress {frame:03}");
                            v.current_mut().unwrap().screen.feed(text.as_bytes());
                        }
                        "switch" => {
                            let id = v.tabs[frame % v.tabs.len()].id;
                            v.switch(Some(id), w, cx);
                        }
                        _ => {
                            let line = b"\r\n\x1b[32mOK\x1b[0m  next event";
                            v.current_mut().unwrap().screen.feed(line);
                        }
                    }
                    v.current_mut().unwrap().terminal.sample = None;
                    cx.notify();
                });
                w.render_frame(cx);
                timings.push(start.elapsed().as_micros());
                let (prepared, painted) = view
                    .read(cx)
                    .current()
                    .unwrap()
                    .terminal
                    .sample
                    .expect("frame did not draw the current terminal");
                prepare.push(prepared.as_nanos());
                paint.push(painted.as_nanos());
            }
            timings.sort_unstable();
            prepare.sort_unstable();
            paint.sort_unstable();
            eprintln!(
                "{case} p95 {} us prepare_ns={} paint_ns={}",
                timings[113], prepare[113], paint[113]
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn command_palette_and_tab_order_preserve_active_sessions(cx: &mut TestAppContext) {
    let (_runtime, view, handle) = workspace(cx);
    cx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| {
            for n in 0..3 {
                v.start(Target::Local, w, cx);
                let tab = v.current_mut().unwrap();
                tab.state = rusterm_session::SessionState::Ready;
                tab.profile = Some(rusterm_session::Profile {
                    host: format!("server-{n}"),
                    user: "ops".into(),
                    port: 22,
                    key: None,
                });
            }
            v.pin_tab(1, cx);
            v.move_tab(0, 2, cx);
            assert_eq!(v.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 0]);
            assert_eq!(v.active, Some(2));
        });
        w.render_frame(cx);
        w.click(("unpin", 1usize), cx);
        assert_eq!(view.read(cx).strip.pinned, 0);
        w.press("ctrl-k", cx);
        w.render_frame(cx);
        assert!(w.find("command-query").visible());
        w.input("SERVER-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find(("command-tab", 0usize)).visible());
        assert!(w.try_find(("command-tab", 1usize)).is_none());
        w.press("enter", cx);
        assert_eq!(view.read(cx).active, Some(0));
        w.click("quick-open", cx);
        w.render_frame(cx);
        assert!(w.find("command-query").visible());
        w.press("escape", cx);
        assert!(view.read(cx).commands.is_none());
        assert_eq!(view.read(cx).tabs.len(), 3);
    })
    .unwrap();
}

#[gpui_kit::test]
fn split_follows_tab_ids_and_focus_without_opening_a_new_session(cx: &mut TestAppContext) {
    for (width, height) in [(1140., 744.), (580., 430.)] {
        let (_runtime, view, handle) = workspace_size(cx, width, height, Profiles::default());
        cx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| {
                for _ in 0..3 {
                    v.start(Target::Local, w, cx);
                    v.current_mut().unwrap().state = rusterm_session::SessionState::Ready;
                }
            });
            w.render_frame(cx);
            let wide = view.read(cx).current().unwrap().screen.size();
            w.click("split-terminal", cx);
            w.render_frame(cx);
            let v = view.read(cx);
            assert_eq!(v.pair, Some([2, 0]));
            assert!(v.pane_visible(0));
            assert!(!v.pane_visible(1));
            assert!(w.try_find("split-right").is_none());
            assert_eq!(v.tabs.len(), 3);
            let before = v.current().unwrap().screen.size();
            let origin = v.current().unwrap().origin;
            let other = v.tabs[0].origin;
            if width > 800. {
                assert!(origin.x < other.x && before.cols < wide.cols);
                let from = w.find("shell-divider").bounds().center();
                w.drag(from, gpui_kit::point(from.x - px(70.), from.y), cx);
                w.render_frame(cx);
                assert!(view.read(cx).current().unwrap().screen.size().cols < before.cols);
            } else {
                assert!(origin.y < other.y && before.rows < wide.rows);
            }
            let pending = |cx: &gpui_kit::App| {
                view.read(cx)
                    .tabs
                    .iter()
                    .map(|t| t.session.input_stats().pending_bytes)
                    .collect::<Vec<_>>()
            };
            w.press("enter", cx);
            assert_eq!(pending(cx), [0, 0, 1]);
            w.press("f6", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).active, Some(0));
            w.press("enter", cx);
            assert_eq!(pending(cx), [1, 0, 1]);
            w.click(("focus-pane", 2usize), cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).active, Some(2));
            w.press("enter", cx);
            assert_eq!(pending(cx), [1, 0, 2]);
            w.press("ctrl-shift-e", cx);
            w.render_frame(cx);
            assert!(view.read(cx).pair.is_none());
            assert_eq!(view.read(cx).current().unwrap().screen.size(), wide);
            view.update(cx, |v, cx| {
                v.pair_with(1, w, cx);
                v.switch(Some(0), w, cx);
                assert!(v.pair.is_none());
                v.switch(Some(2), w, cx);
                v.pair_with(1, w, cx);
                v.pin_tab(1, cx);
                assert_eq!(v.beside(), Some(1));
                v.remove(2, w, cx);
                assert!(v.pair.is_none());
                assert_eq!(v.active, Some(1));
            });
        })
        .unwrap();
    }
}

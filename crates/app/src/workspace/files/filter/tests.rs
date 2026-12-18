use super::{
    Arc, Entry, Layout, Listing, Options, Profile, Profiles, SessionState, Side, Target, Workspace,
    appearance, history,
};
use gpui_kit::{
    AppContext, SharedString, TestAppContext, base::Root, point, px, size, test::TestWindowExt,
};

fn entry(name: &str, size: u64, directory: bool) -> Entry {
    Entry {
        name: name.into(),
        size,
        directory,
        hidden: name.starts_with('.'),
        stamp: None,
    }
}

#[test]
fn folders_stay_first_and_equal_sizes_use_names() {
    let entries = [
        entry("logs", 123, true),
        entry("tmp", 12, true),
        entry(".env", 4, false),
        entry("a", 12, false),
        entry("b", 12, false),
        entry("c", 44, false),
        entry("копия", 3, false),
    ];
    let mut options = Options::default();
    assert_eq!(options.rows(&entries, "КОП"), [6]);
    options.reverse = true;
    assert_eq!(options.rows(&entries, ""), [1, 0, 6, 5, 4, 3, 2]);
    options.hide = true;
    options.by_size = true;
    assert_eq!(options.rows(&entries, ""), [0, 1, 5, 3, 4, 6]);
    options.reverse = false;
    assert_eq!(options.rows(&entries, ""), [0, 1, 6, 3, 4, 5]);
}

#[gpui_kit::test]
fn both_panes_filter_large_folders_without_retargeting_selected_files(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        appearance::apply(appearance::default_palette(), cx);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut view = None;
    let handle = cx.open_window(size(px(1100.), px(670.)), |w, cx| {
        let v = cx.new(|cx| {
            Workspace::with_profiles(
                runtime.handle().clone(),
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
    let id = cx
        .update_window(handle.into(), |_, w, cx| {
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
                let entries = || {
                    (0..100_000)
                        .map(|i| Entry {
                            name: format!("копия-{i:06}"),
                            directory: false,
                            size: i,
                            hidden: i % 3 == 0,
                            stamp: None,
                        })
                        .collect::<Vec<_>>()
                };
                tab.files.loaded(Listing {
                    path: "/logs".into(),
                    entries: entries(),
                    skipped: 0,
                });
                tab.files.local.path = Some("D:\\Logs".into());
                tab.files.local.entries = Arc::new(entries());
                tab.session.id.0
            });
            w.render_frame(cx);
            w.click(SharedString::from(format!("{id}-remote-копия-000000")), cx);
            assert_eq!(
                view.read(cx).current().unwrap().files.selected_remote.len(),
                1
            );
            w.click("filter-remote", cx);
            w.render_frame(cx);
            w.input("КОПИЯ-0", cx);
            w.press("ctrl-a", cx);
            w.input("КОПИЯ-09", cx);
            w.click("remote-hidden", cx);
            w.click("remote-sort", cx);
            w.click("filter-local", cx);
            w.render_frame(cx);
            w.input("копия-000", cx);
            id
        })
        .unwrap();
    cx.run_until_parked();
    let remote = |i| SharedString::from(format!("{id}-remote-копия-{i:06}"));
    let local = |i| SharedString::from(format!("{id}-local-копия-{i:06}"));
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        assert!(!files.busy());
        assert_eq!(files.count(Side::Remote, 100_000), 6666);
        assert_eq!(files.count(Side::Local, 100_000), 1000);
        for (side, count) in [(Side::Remote, 6666), (Side::Local, 1000)] {
            assert_eq!(
                files.selection_label(side),
                (rusterm_i18n::folder_items(count), false)
            );
        }
        assert!(files.selected_remote.is_empty());
        assert_eq!(files.row_index(Side::Remote, 0), Some(99998));
        assert!(!files.contains_visible(Side::Remote, "копия-099999", false));
        assert!(files.contains_visible(Side::Remote, "копия-099998", false));
        assert!(w.find(remote(99998)).visible());
        assert!(w.find_all(remote(99999)).is_empty());
        assert!(w.find_all(remote(90001)).is_empty());
        assert!(w.find(local(1)).visible());
        w.scroll(
            "remote-pane",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000. * history::ROW_HEIGHT))),
            cx,
        );
        assert!(w.find_all(remote(99998)).is_empty());
        w.click("remote-order", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_window_resize(handle.into(), size(px(580.), px(560.)));
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        assert_eq!(files.row_index(Side::Remote, 0), Some(90001));
        assert!(w.find(remote(90001)).visible());
        assert!(w.find("local-query").bounds().size.width >= px(48.));
        assert!(w.find("remote-hidden").bounds().right() <= px(580.));
        assert!(w.find("remote-query").bounds().right() <= w.find("remote-sort").bounds().left());
        w.click("remote-query", cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find_all("remote-query").is_empty());
        assert!(w.find("local-query").visible());
        assert_eq!(view.read(cx).current().unwrap().files.layout, Layout::Files);
        assert!(w.find(remote(0)).visible());
    })
    .unwrap();
}

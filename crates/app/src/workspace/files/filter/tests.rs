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
    let names = super::Names::default();
    let mut options = Options::default();
    assert_eq!(names.search(&entries, options, "КОП", None).rows, [6]);
    options.reverse = true;
    assert_eq!(
        names.search(&entries, options, "", None).rows,
        [1, 0, 6, 5, 4, 3, 2]
    );
    options.hide = true;
    options.by_size = true;
    assert_eq!(
        names.search(&entries, options, "", None).rows,
        [0, 1, 5, 3, 4, 6]
    );
    options.reverse = false;
    assert_eq!(
        names.search(&entries, options, "", None).rows,
        [0, 1, 6, 3, 4, 5]
    );
}

#[test]
fn refining_and_broadening_queries_respect_sort_and_hidden_entries() {
    let entries = [
        entry("logs", 0, true),
        entry(".LOG", 9, false),
        entry("LOG-A", 2, false),
        entry("log-b", 3, false),
        entry("ЛОГ", 4, false),
        entry("İstanbul", 5, false),
    ];
    let names = super::Names::default();
    let mut options = Options {
        by_size: true,
        reverse: true,
        hide: true,
    };
    let first = names.search(&entries, options, "LO", None);
    assert_eq!(first.rows, [0, 3, 2]);
    let second = names.search(&entries, options, "log-a", Some(&first));
    assert_eq!(second.rows, [2]);
    let third = names.search(&entries, options, " LOG ", Some(&second));
    assert_eq!(third.rows, first.rows);
    options.hide = false;
    let shown = names.search(&entries, options, "LOG", Some(&third));
    assert_eq!(shown.rows, [0, 1, 3, 2]);
    assert_eq!(
        names.search(&entries, options, "лог", Some(&shown)).rows,
        [4]
    );
    assert_eq!(names.search(&entries, options, "i\u{307}", None).rows, [5]);
}

#[test]
fn very_large_listings_keep_unicode_matching_without_a_name_index() {
    let entries = [
        entry(&"a".repeat(super::INDEX_BYTES), 0, false),
        entry("ЛОГ", 0, false),
        entry("Log-1", 0, false),
    ];
    let names = super::Names::default();
    let found = names.search(&entries, Options::default(), "лог", None);
    assert_eq!(found.rows, [1]);
    assert!(matches!(names.0.get(), Some(None)));
    assert_eq!(
        names
            .search(&entries, Options::default(), "log", Some(&found))
            .rows,
        [2]
    );
}

#[test]
#[ignore = "measures repeated searches across 100,000 names"]
fn measure_folder_search() {
    use std::{hint::black_box, time::Instant};
    for prefix in ["File", "Копия"] {
        let entries: Vec<_> = (0..100_000)
            .map(|i| entry(&format!("{prefix}-{i:06}"), i, false))
            .collect();
        let queries = ["0", "09", "099", "0999", "09999", "099999"];
        let start = Instant::now();
        let expected: Vec<Vec<_>> = queries
            .iter()
            .map(|q| {
                entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| e.name.to_lowercase().contains(q).then_some(i))
                    .collect()
            })
            .collect();
        let baseline = start.elapsed();
        let start = Instant::now();
        let names = super::Names::default();
        let mut previous = None;
        for (q, expected) in queries.into_iter().zip(&expected) {
            let next = names.search(
                &entries,
                Options::default(),
                black_box(q),
                previous.as_ref(),
            );
            assert_eq!(&next.rows, expected);
            previous = Some(next);
        }
        eprintln!(
            "{prefix} full scans {baseline:?}, indexed {:?}",
            start.elapsed()
        );
    }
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
        view.update(cx, |v, cx| {
            let tab = v.current_mut().unwrap();
            tab.files.local.entries = Arc::new(vec![
                entry("other", 0, false),
                entry("Копия-000-new", 2, false),
            ]);
            tab.update_filter(Side::Local, true, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let files = &view.read(cx).current().unwrap().files;
        assert_eq!(files.count(Side::Local, 2), 1);
        assert_eq!(files.row_index(Side::Local, 0), Some(1));
        assert!(files.contains_visible(Side::Local, "Копия-000-new", false));
        assert!(!files.contains_visible(Side::Local, "other", false));
    })
    .unwrap();
}
